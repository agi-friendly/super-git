//! Offline working-file comparisons must not dispatch conversion programs.
//! Verifying attributes alone leaves an interval in which a newly configured
//! clean or process driver could run. Give the converting Git process its own
//! administrative directory and only the settings needed for file semantics.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{bounded_read, full_id, invalid};
use crate::git::command::Git;
use crate::git::desktop_index::Snapshot as Index;
use crate::Result;

mod attributes;
mod settings;

const UNKNOWN: &str = "Cannot verify Git filter settings or attributes. Status unknown.";
const FILTER: &str = "Git filter attributes require separate inspection. Status unknown.";
const CHANGED: &str =
    "Git settings, paths or checkout changed during the filter check. Reload the worktree.";

pub(crate) struct WorktreeGit<'a> {
    root: &'a Path,
    admin: &'a Path,
    head: Option<&'a str>,
    private: tempfile::TempDir,
    index: Index,
    snapshot: Snapshot,
}

#[derive(PartialEq)]
struct Snapshot {
    common: PathBuf,
    settings: settings::Settings,
    exclude: Option<Vec<u8>>,
    attributes: Option<Vec<u8>>,
    paths: Vec<u8>,
}

impl Snapshot {
    fn read(
        root: &Path,
        admin: &Path,
        head: Option<&str>,
        index: &Index,
        copy: &Path,
    ) -> Result<Self> {
        let git = Git::default();
        let mut args = vec![
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
        ];
        if head.is_some() {
            args.push("HEAD");
        }
        let result = bounded_read(&git, root, &args)?;
        let mut fields = std::str::from_utf8(&result)
            .map_err(|_| invalid(UNKNOWN))?
            .strip_suffix('\n')
            .ok_or_else(|| invalid(UNKNOWN))?
            .split('\n');
        let top = fields.next().ok_or_else(|| invalid(UNKNOWN))?;
        let actual = fields.next().ok_or_else(|| invalid(UNKNOWN))?;
        let common = PathBuf::from(fields.next().ok_or_else(|| invalid(UNKNOWN))?);
        if top.as_bytes() != root.as_os_str().as_encoded_bytes()
            || actual.as_bytes() != admin.as_os_str().as_encoded_bytes()
            || !common.is_absolute()
            || fields.next() != head
            || fields.next().is_some()
            || head.is_some_and(|id| !full_id(id))
        {
            return Err(invalid(CHANGED).into());
        }
        let width = if let Some(sha) = head {
            sha.len() / 2
        } else {
            // Only an unborn worktree is allowed to use the synthetic unborn HEAD.
            let trees = bounded_read(&git, root, &["worktree", "list", "--porcelain", "-z"])?;
            crate::git::worktree::parse_worktree_list(&trees)
                .into_iter()
                .find(|entry| {
                    entry.path == root
                        && entry.branch.is_some()
                        && entry
                            .head
                            .as_ref()
                            .is_some_and(|id| full_id(id) && id.bytes().all(|b| b == b'0'))
                })
                .and_then(|entry| entry.head)
                .ok_or_else(|| invalid(CHANGED))?
                .len()
                / 2
        };
        index.verify(width, head.is_none())?;
        let settings = settings::read(&git, root)?;
        let exclude = private_file(&common, "exclude")?;
        let attributes = private_file(&common, "attributes")?;
        let paths = attributes::verify(&git, root, head, copy)?;
        Ok(Self {
            common,
            settings,
            exclude,
            attributes,
            paths,
        })
    }
}

// Resolve the leaf relative to an open directory. A redirection during
// verification must not cause a private file or a FIFO to be copied.
#[cfg(unix)]
fn private_file(common: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    use rustix::fs::{open, openat, Mode, OFlags};
    use rustix::io::Errno;
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let info = match open(
        common.join("info"),
        flags | OFlags::DIRECTORY,
        Mode::empty(),
    ) {
        Ok(dir) => dir,
        Err(Errno::NOENT) => return Ok(None),
        Err(_) => return Err(invalid(UNKNOWN).into()),
    };
    let file = match openat(info, name, flags, Mode::empty()) {
        Ok(file) => fs::File::from(file),
        Err(Errno::NOENT) => return Ok(None),
        Err(_) => return Err(invalid(UNKNOWN).into()),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(invalid(UNKNOWN).into());
    }
    let mut data = Vec::new();
    file.take(1024 * 1024 + 1).read_to_end(&mut data)?;
    if data.len() > 1024 * 1024 {
        return Err(invalid(UNKNOWN).into());
    }
    Ok(Some(data))
}

#[cfg(not(unix))]
fn private_file(_common: &Path, _name: &str) -> Result<Option<Vec<u8>>> {
    Err(invalid(UNKNOWN).into())
}

impl<'a> WorktreeGit<'a> {
    pub(crate) fn new(root: &'a Path, admin: &'a Path, head: Option<&'a str>) -> Result<Self> {
        let index = Index::capture(admin)?;
        let tmp = fs::canonicalize(std::env::temp_dir())?;
        if tmp.starts_with(root) {
            return Err(invalid("Use a temporary directory outside the worktree.").into());
        }
        let builder = tempfile::Builder::new();
        #[cfg(unix)]
        let mut builder = builder;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let private = builder.tempdir_in(tmp)?;
        let dir = private.path();
        let copy = dir.join("index");
        index.copy_to(&copy)?;
        let snapshot = Snapshot::read(root, admin, head, &index, &copy)?;
        fs::create_dir(dir.join("refs"))?;
        fs::create_dir(dir.join("objects"))?;
        fs::write(
            dir.join("HEAD"),
            format!("{}\n", head.unwrap_or("ref: refs/heads/unborn")),
        )?;
        fs::write(dir.join("config"), &snapshot.settings.config)?;
        // Mirror private attributes as well as ignore rules. A diff-only
        // attribute must not hide an edit or let a lower-priority rule win.
        fs::create_dir(dir.join("info"))?;
        if let Some(bytes) = &snapshot.exclude {
            fs::write(dir.join("info/exclude"), bytes)?;
        }
        if let Some(bytes) = &snapshot.attributes {
            fs::write(dir.join("info/attributes"), bytes)?;
        }
        Ok(Self {
            root,
            admin,
            head,
            private,
            index,
            snapshot,
        })
    }

    // A list captured earlier cannot authorize a comparison of a different
    // index, even if every displayed name and status still matches.
    pub(super) fn matches_index(&self, expected: &[u8; 32]) -> bool {
        use sha2::{Digest, Sha256};
        Sha256::digest(self.index.bytes())[..] == expected[..]
    }

    // A cached-only diff still needs Git's binary classification. Keep
    // that configuration and redirect only the verified index. Callers
    // must disable textconv and external diffs on those requests.
    pub(crate) fn cached_index(&self, command: &mut Command) {
        command.env("GIT_INDEX_FILE", self.private.path().join("index"));
    }

    pub(crate) fn isolate(&self, command: &mut Command) {
        // Neither the original common directory nor an include can inject
        // an executable driver after the check. Never reopen a live index
        // that could have switched to a shared base since preflight.
        // Staging replaces both index and object paths with its private copies.
        command
            .env("GIT_DIR", self.private.path())
            .env("GIT_WORK_TREE", self.root)
            .env("GIT_INDEX_FILE", self.private.path().join("index"))
            .env("GIT_OBJECT_DIRECTORY", self.snapshot.common.join("objects"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env_remove("GIT_ATTR_SOURCE")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0");
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        if Snapshot::read(
            self.root,
            self.admin,
            self.head,
            &self.index,
            &self.private.path().join("index"),
        )? != self.snapshot
            || Index::capture(self.admin)? != self.index
        {
            return Err(invalid(CHANGED).into());
        }
        Ok(())
    }
}
