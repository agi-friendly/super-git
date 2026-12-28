//! Export bytes for one exact displayed commit. No checkout, index update,
//! approval, file destination or renderer-supplied revision expression.
//!
//! The native worker must grant the checkout before constructing Request.
//! Git's formatting process reads committed objects through a private admin
//! directory and empty worktree. A patch is not permission to apply it.
use serde::{Deserialize, Serialize};

use super::refs::RefRequest;
use crate::Result;

const STALE: &str = "The selected checkout, commit or parent changed. Reopen the log.";
const UNSUPPORTED: &str = "This committed patch is unavailable for the selected history.";
const LIMIT: &str = "The patch exceeds the bounded local export limits.";
const EMPTY: &str = "This parent comparison has no changes to export.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Raw,
    Email,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub query: RefRequest,
    pub member_id: String,
    // Omit for a root or an ordinary single-parent commit. A merge requires
    // its explicit real parent. This is an exact object ID, never a ref.
    pub parent: Option<String>,
    pub format: Format,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub commit: String,
    pub parent: Option<String>,
    pub format: Format,
    // Deliberately binary-safe. Never reconstruct these bytes from display
    // text, clipboard data, a translated patch or JSON escape sequences.
    pub bytes: Vec<u8>,
    pub sha256: String,
}

/// Native single-row grant for read-only, committed line statistics.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StatisticsRequest {
    pub query: RefRequest,
    pub member_id: String,
    pub parent: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Statistics {
    pub commit: String,
    pub parent: Option<String>,
    pub parent_count: usize,
    pub rows: Vec<Statistic>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Statistic {
    pub status: String,
    // Hex-encoded raw path, not a display name or filesystem path.
    pub token: String,
    pub label: String,
    pub original_token: Option<String>,
    pub original_label: Option<String>,
    pub added: Option<u64>,
    pub removed: Option<u64>,
}

/// Only a native, verified single-commit row may call this operation.
/// The enclosing desktop worker must enforce a hard process-tree deadline.
/// Binary and gitlink changes have unknown (null), never inferred zero.
pub fn statistics(request: StatisticsRequest, cancelled: impl Fn() -> bool) -> Result<Statistics> {
    #[cfg(unix)]
    {
        unix::statistics::read(request, cancelled)
    }
    #[cfg(not(unix))]
    {
        let _ = (request, cancelled);
        Err(super::invalid(UNSUPPORTED).into())
    }
}

pub const MAX_PATCH_BYTES: usize = 1024 * 1024;

pub fn create(request: Request) -> Result<Artifact> {
    #[cfg(unix)]
    {
        unix::create(request)
    }
    #[cfg(not(unix))]
    {
        let _ = request;
        Err(super::invalid(UNSUPPORTED).into())
    }
}

// A bridge must not echo Git diagnostics (they can contain private paths).
pub fn display_error(error: crate::SuperGitError) -> &'static str {
    match error {
        crate::SuperGitError::Io(error) => match error.to_string().as_str() {
            STALE => STALE,
            LIMIT => LIMIT,
            EMPTY => EMPTY,
            _ => UNSUPPORTED,
        },
        _ => UNSUPPORTED,
    }
}

#[cfg(unix)]
mod unix {
    use super::{Artifact, Format, Request, EMPTY, LIMIT, MAX_PATCH_BYTES, STALE, UNSUPPORTED};
    use crate::config::store::repository_id;
    use crate::git::command::trace::TraceCommand;
    use crate::git::log::{full_id, invalid, read_member_generation, refs, repository_instance};
    use crate::Result;
    use sha2::{Digest, Sha256};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::io::{self, Read, Write};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Component, Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    pub(super) mod statistics;

    const MAX_ROWS: usize = 4096;
    const MAX_OBJECT_ENTRIES: usize = 65_536;
    const MAX_RAW: usize = 2 * 1024 * 1024;
    const MAX_BLOB: u64 = 8 * 1024 * 1024;
    const MAX_EXPANDED: u64 = 64 * 1024 * 1024;
    const MAX_METADATA: usize = 1024 * 1024;
    const TIME: Duration = Duration::from_secs(20);

    fn oid(id: &str, width: usize) -> bool {
        full_id(id)
            && id.len() == width
            && !id.bytes().any(|b| b.is_ascii_uppercase())
            && !id.bytes().all(|b| b == b'0')
    }

    fn check_time(deadline: Instant) -> Result<()> {
        if Instant::now() >= deadline {
            return Err(invalid(LIMIT).into());
        }
        Ok(())
    }

    // This cooperative per-export budget covers the actual formatting
    // subprocesses. The desktop additionally owns the whole one-shot
    // worker/process group and must enforce its independent cancellation.
    fn run(
        mut command: Command,
        input: Option<Vec<u8>>,
        limit: usize,
        deadline: Instant,
    ) -> Result<Vec<u8>> {
        check_time(deadline)?;
        let (mut child, execution) = command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .measured_spawn()?;
        let mut err = child.stderr.take().ok_or_else(|| invalid(UNSUPPORTED))?;
        let stdout = child.stdout.take().ok_or_else(|| invalid(UNSUPPORTED))?;
        let warnings = thread::spawn(move || io::copy(&mut err, &mut io::sink()));
        let reader = thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(limit as u64 + 1).read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(bytes)
        });
        let writer = input.map(|bytes| {
            let mut stdin = child.stdin.take().expect("requested stdin");
            thread::spawn(move || stdin.write_all(&bytes))
        });
        let result = loop {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(invalid(LIMIT).into());
            }
            if let Some(status) = child.try_wait()? {
                break status;
            }
            thread::sleep(Duration::from_millis(5));
        };
        drop(execution);
        // All commands are fixed builtins with external helpers disabled.
        // Still do not wait indefinitely for inherited pipes on an unexpected
        // subprocess. The native host tears down the whole worker group.
        while !reader.is_finished()
            || !warnings.is_finished()
            || writer.as_ref().is_some_and(|job| !job.is_finished())
        {
            check_time(deadline)?;
            thread::sleep(Duration::from_millis(5));
        }
        let bytes = reader.join().map_err(|_| invalid(UNSUPPORTED))??;
        let warned = warnings.join().map_err(|_| invalid(UNSUPPORTED))?? != 0;
        if let Some(job) = writer {
            job.join().map_err(|_| invalid(UNSUPPORTED))??;
        }
        if bytes.len() > limit {
            return Err(invalid(LIMIT).into());
        }
        if !result.success() || warned {
            return Err(invalid(UNSUPPORTED).into());
        }
        Ok(bytes)
    }

    #[derive(Debug, Eq, PartialEq)]
    struct Selection {
        commit: String,
        parents: Vec<String>,
    }

    fn verify_row(request: &Request) -> Result<Selection> {
        let query = &request.query;
        let selection = query
            .selection
            .as_deref()
            .filter(|id| oid(id, id.len()))
            .ok_or_else(|| invalid(STALE))?;
        if query.offset >= 200_000
            || query.scope.snapshot.as_deref().is_none_or(|s| {
                s.len() != 64
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            || request.member_id.is_empty()
            || read_member_generation(&query.path, &query.git_dir)? != request.member_id
        {
            return Err(invalid(STALE).into());
        }
        let mut page_query = query.clone();
        // This authorizes only a row in the displayed page, not arbitrary
        // reachability or an object ID that the renderer happened to know.
        page_query.selection = None;
        let page = refs::read(page_query)?;
        if page.shallow || read_member_generation(&query.path, &query.git_dir)? != request.member_id
        {
            return Err(invalid(UNSUPPORTED).into());
        }
        let row = page
            .commits
            .into_iter()
            .find(|row| row.sha == selection)
            .ok_or_else(|| invalid(STALE))?;
        if row.parents.len() > 64 || row.parents.iter().any(|id| !oid(id, selection.len())) {
            return Err(invalid(UNSUPPORTED).into());
        }
        Ok(Selection {
            commit: selection.to_owned(),
            parents: row.parents,
        })
    }

    fn parent(
        selection: &Selection,
        requested: Option<&str>,
        format: Format,
    ) -> Result<Option<String>> {
        match selection.parents.as_slice() {
            [] if requested.is_none() => Ok(None),
            [actual] if requested.is_none() || requested == Some(actual.as_str()) => {
                Ok(Some(actual.clone()))
            }
            many if many.len() > 1 && format == Format::Raw => {
                let found = requested
                    .and_then(|id| many.iter().find(|parent| parent.as_str() == id))
                    .ok_or_else(|| invalid(STALE))?;
                Ok(Some(found.clone()))
            }
            _ => Err(invalid(UNSUPPORTED).into()),
        }
    }

    // Require original canonical local directory spellings. The native
    // family grant also proves reciprocal linked-worktree records. Do not use
    // a caller-provided object path or resolve a symlink through the grant.
    fn exact_directory(path: &Path) -> Result<fs::Metadata> {
        if !path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
            || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        {
            return Err(invalid(UNSUPPORTED).into());
        }
        let mut current = PathBuf::new();
        for component in path.components() {
            current.push(component);
            if !fs::symlink_metadata(&current)?.is_dir() {
                return Err(invalid(UNSUPPORTED).into());
            }
        }
        if path.canonicalize()?.as_os_str() != path.as_os_str() {
            return Err(invalid(UNSUPPORTED).into());
        }
        #[cfg(target_os = "macos")]
        {
            use rustix::fs::{fstatfs, open, Mode, OFlags};
            let fd = open(
                path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| invalid(UNSUPPORTED))?;
            if fstatfs(&fd).map_err(|_| invalid(UNSUPPORTED))?.f_flags & 0x1000 == 0 {
                return Err(invalid(UNSUPPORTED).into());
            }
        }
        Ok(fs::symlink_metadata(path)?)
    }

    fn common_directory(request: &Request) -> Result<PathBuf> {
        let q = &request.query;
        exact_directory(&q.path)?;
        exact_directory(&q.git_dir)?;
        let common = if q.git_dir == q.path.join(".git") {
            q.git_dir.clone()
        } else {
            let slots = q
                .git_dir
                .parent()
                .filter(|p| p.ends_with(".git/worktrees"))
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            slots
                .parent()
                .ok_or_else(|| invalid(UNSUPPORTED))?
                .to_owned()
        };
        exact_directory(&common)?;
        if repository_id(&common) != q.family || repository_instance(&common)? != q.instance {
            return Err(invalid(STALE).into());
        }
        Ok(common)
    }

    #[derive(Debug, Eq, PartialEq)]
    struct Stamp {
        dev: u64,
        ino: u64,
        mode: u32,
        links: u64,
        size: u64,
        mtime: i64,
        mtime_ns: i64,
        ctime: i64,
        ctime_ns: i64,
    }

    fn stamp(meta: &fs::Metadata) -> Stamp {
        Stamp {
            dev: meta.dev(),
            ino: meta.ino(),
            mode: meta.mode(),
            links: meta.nlink(),
            size: meta.len(),
            mtime: meta.mtime(),
            mtime_ns: meta.mtime_nsec(),
            ctime: meta.ctime(),
            ctime_ns: meta.ctime_nsec(),
        }
    }

    fn hex(value: &str, width: usize) -> bool {
        value.len() == width
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }

    // Live object files are only a read source, never a Git administrative
    // directory. Refuse alternates, partial-clone markers, redirected or
    // malformed entries. This is an observation/metadata fence, not a
    // sandbox against adversarial same-user replacement-and-restore races.
    fn stores(common: &Path, width: usize, deadline: Instant) -> Result<BTreeMap<PathBuf, Stamp>> {
        let root = common.join("objects");
        let device = exact_directory(&root)?.dev();
        let mut entries = BTreeMap::new();
        let mut todo = vec![root.clone()];
        let mut pack_pairs = BTreeMap::<String, (bool, bool)>::new();
        while let Some(dir) = todo.pop() {
            check_time(deadline)?;
            let current = fs::symlink_metadata(&dir)?;
            if !current.is_dir() || current.dev() != device {
                return Err(invalid(UNSUPPORTED).into());
            }
            for item in fs::read_dir(&dir)? {
                check_time(deadline)?;
                if entries.len() == MAX_OBJECT_ENTRIES {
                    return Err(invalid(LIMIT).into());
                }
                let item = item?;
                let path = item.path();
                let name = item.file_name();
                let name = name.to_str().ok_or_else(|| invalid(UNSUPPORTED))?;
                let meta = fs::symlink_metadata(&path)?;
                if meta.dev() != device || !(meta.is_dir() || (meta.is_file() && meta.nlink() == 1))
                {
                    return Err(invalid(UNSUPPORTED).into());
                }
                let rel = path.strip_prefix(&root).map_err(|_| invalid(UNSUPPORTED))?;
                let scope = dir.strip_prefix(&root).map_err(|_| invalid(UNSUPPORTED))?;
                if scope.as_os_str().is_empty() {
                    if !meta.is_dir() || !(matches!(name, "info" | "pack") || hex(name, 2)) {
                        return Err(invalid(UNSUPPORTED).into());
                    }
                    todo.push(path.clone());
                } else if scope == Path::new("info") {
                    // Sidecar acceleration is supported only for ordinary
                    // files. Multi-pack commit graph directories are omitted.
                    if !meta.is_file() || !matches!(name, "packs" | "commit-graph") {
                        return Err(invalid(UNSUPPORTED).into());
                    }
                } else if scope == Path::new("pack") {
                    let (base, suffix) =
                        name.rsplit_once('.').ok_or_else(|| invalid(UNSUPPORTED))?;
                    if !meta.is_file()
                        || !base.strip_prefix("pack-").is_some_and(|id| hex(id, width))
                        || !matches!(
                            suffix,
                            "pack" | "idx" | "rev" | "bitmap" | "keep" | "mtimes"
                        )
                    {
                        return Err(invalid(UNSUPPORTED).into());
                    }
                    let pair = pack_pairs.entry(base.to_owned()).or_default();
                    if suffix == "pack" {
                        pair.0 = true;
                    }
                    if suffix == "idx" {
                        pair.1 = true;
                    }
                } else if !meta.is_file() || !hex(name, width - 2) {
                    return Err(invalid(UNSUPPORTED).into());
                }
                entries.insert(rel.to_owned(), stamp(&meta));
            }
        }
        if pack_pairs.values().any(|p| *p != (true, true)) {
            return Err(invalid(UNSUPPORTED).into());
        }
        Ok(entries)
    }

    struct View {
        _scratch: TempDir,
        admin: PathBuf,
        work: PathBuf,
        objects: PathBuf,
    }

    impl View {
        fn create(common: &Path, selection: &Selection, checkout: &Path) -> Result<Self> {
            let temp = std::env::temp_dir().canonicalize()?;
            exact_directory(&temp)?;
            if temp.starts_with(checkout) || temp.starts_with(common) {
                return Err(invalid(UNSUPPORTED).into());
            }
            // Never create an export shadow inside another Git worktree.
            for ancestor in temp.ancestors() {
                match fs::symlink_metadata(ancestor.join(".git")) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    _ => return Err(invalid(UNSUPPORTED).into()),
                }
            }
            let scratch = tempfile::Builder::new()
                .prefix("sg-committed-patch-")
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(temp)?;
            let admin = scratch.path().join("admin");
            let work = scratch.path().join("work");
            fs::create_dir(&admin)?;
            fs::create_dir(&work)?;
            fs::create_dir(admin.join("objects"))?;
            fs::create_dir(admin.join("refs"))?;
            let config = if selection.commit.len() == 40 {
                "[core]\nrepositoryformatversion=0\nbare=false\nattributesfile=/dev/null\n"
            } else {
                "[core]\nrepositoryformatversion=1\nbare=false\nattributesfile=/dev/null\n[extensions]\nobjectformat=sha256\n"
            };
            fs::write(admin.join("config"), config)?;
            fs::write(admin.join("HEAD"), format!("{}\n", selection.commit))?;
            Ok(Self {
                _scratch: scratch,
                admin,
                work,
                objects: common.join("objects"),
            })
        }

        fn command(&self) -> Command {
            // Same trusted toolchain path used for catalog preflight.
            let mut cmd = Command::new(crate::git::space_fetch::git_program());
            cmd.current_dir(&self.work)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &self.work)
                .env("XDG_CONFIG_HOME", &self.work)
                .env("TMPDIR", self._scratch.path())
                .env("GIT_DIR", &self.admin)
                .env("GIT_WORK_TREE", &self.work)
                .env("GIT_OBJECT_DIRECTORY", &self.objects)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_SYSTEM", "/dev/null")
                .env("GIT_ATTR_NOSYSTEM", "1")
                .env("GIT_OPTIONAL_LOCKS", "0")
                .env("GIT_ALLOW_PROTOCOL", "")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_NO_LAZY_FETCH", "1")
                .env("GIT_NO_REPLACE_OBJECTS", "1")
                .env("GIT_TRACE2", "0")
                .env("GIT_TRACE2_EVENT", "0")
                .env("GIT_TRACE2_PERF", "0")
                .env("LC_ALL", "C")
                .args([
                    "--no-lazy-fetch",
                    "--no-replace-objects",
                    "--literal-pathspecs",
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "core.untrackedCache=false",
                    "-c",
                    "core.quotePath=true",
                    "-c",
                    "core.bigFileThreshold=1m",
                    "-c",
                    "diff.algorithm=myers",
                    "-c",
                    "diff.indentHeuristic=false",
                ]);
            cmd
        }

        fn verify_commit(&self, id: &str, width: usize, deadline: Instant) -> Result<Vec<String>> {
            let mut cmd = self.command();
            cmd.args(["cat-file", "commit", id]);
            let data = run(cmd, None, MAX_METADATA, deadline)?;
            // Only immutable headers matter here. Commit messages need not
            // be UTF-8 and are not interpolated into a shell or request.
            let header = data
                .windows(2)
                .position(|b| b == b"\n\n")
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            let mut lines = data[..header].split(|b| *b == b'\n');
            let tree = lines
                .next()
                .and_then(|l| l.strip_prefix(b"tree "))
                .and_then(|l| std::str::from_utf8(l).ok())
                .filter(|id| oid(id, width))
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            let mut tree_cmd = self.command();
            tree_cmd.args(["cat-file", "-t", tree]);
            if run(tree_cmd, None, 32, deadline)? != b"tree\n" {
                return Err(invalid(UNSUPPORTED).into());
            }
            let mut parents = Vec::new();
            for line in lines {
                if let Some(raw) = line.strip_prefix(b"parent ") {
                    let parent = std::str::from_utf8(raw)
                        .ok()
                        .filter(|id| oid(id, width))
                        .ok_or_else(|| invalid(UNSUPPORTED))?;
                    if parents.len() == 64 {
                        return Err(invalid(UNSUPPORTED).into());
                    }
                    parents.push(parent.to_owned());
                }
            }
            Ok(parents)
        }

        fn diff(&self, commit: &str, parent: Option<&str>, patch: bool) -> Command {
            let mut cmd = self.command();
            cmd.args([
                "diff-tree",
                "-r",
                "--no-commit-id",
                "--no-abbrev",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--no-relative",
                "--no-show-signature",
                "--no-notes",
                "--find-renames=100%",
                "--ignore-submodules=none",
                "--submodule=short",
                "--raw",
                "-z",
            ]);
            if patch {
                cmd.args([
                    "--patch",
                    "--binary",
                    "--full-index",
                    "--src-prefix=a/",
                    "--dst-prefix=b/",
                    "--unified=3",
                ]);
            }
            cmd.args([parent.unwrap_or("--root"), commit, "--"]);
            cmd
        }

        fn mail(&self, commit: &str, root: bool) -> Command {
            let mut cmd = self.command();
            cmd.args([
                "format-patch",
                "--stdout",
                "--binary",
                "--full-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--no-notes",
                "--no-signature",
                "--no-cover-letter",
                "--no-numbered",
                "--no-thread",
                "--no-stat",
                "--find-renames=100%",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--unified=3",
                "--no-relative",
                "--no-show-signature",
            ]);
            if root {
                cmd.arg("--root");
            }
            cmd.args(["-1", commit, "--"]);
            cmd
        }
        fn verify_mail(&self, mail: &[u8], body: &[u8], deadline: Instant) -> Result<()> {
            // A commit message can itself contain a patch-looking line.
            // Ask the same trusted Git mail parser which bytes a consumer
            // will see; fail closed instead of exporting an ambiguous mail.
            // Both destinations are fixed files in our owner-private shadow.
            let message = self._scratch.path().join("mail-message");
            let patch = self._scratch.path().join("mail-patch");
            let mut cmd = self.command();
            cmd.arg("mailinfo")
                .arg("--no-scissors")
                .arg(&message)
                .arg(&patch);
            run(cmd, Some(mail.to_vec()), MAX_METADATA, deadline)?;
            let meta = fs::symlink_metadata(&patch)?;
            if !meta.is_file() || meta.nlink() != 1 || meta.len() > MAX_PATCH_BYTES as u64 + 16 {
                return Err(invalid(UNSUPPORTED).into());
            }
            let parsed = fs::read(patch)?;
            if parsed.as_slice() != body && parsed.strip_prefix(b"---\n") != Some(body) {
                return Err(invalid(UNSUPPORTED).into());
            }
            Ok(())
        }
    }

    fn path_ok(path: &[u8]) -> bool {
        !path.is_empty()
            && path.len() <= 4096
            && path.split(|b| *b == b'/').all(|part| {
                !matches!(part, b"" | b"." | b"..") && !part.eq_ignore_ascii_case(b".git")
            })
    }

    fn raw_objects(raw: &[u8], width: usize) -> Result<BTreeSet<String>> {
        if raw.is_empty() {
            return Err(invalid(EMPTY).into());
        }
        let raw = raw.strip_suffix(&[0]).ok_or_else(|| invalid(UNSUPPORTED))?;
        let mut fields = raw.split(|b| *b == 0);
        let mut objects = BTreeSet::new();
        let mut sources = BTreeSet::new();
        let mut destinations = BTreeSet::new();
        let mut count = 0;
        while let Some(header) = fields.next() {
            count += 1;
            if count > MAX_ROWS {
                return Err(invalid(LIMIT).into());
            }
            let text = std::str::from_utf8(header).map_err(|_| invalid(UNSUPPORTED))?;
            let words = text
                .strip_prefix(':')
                .ok_or_else(|| invalid(UNSUPPORTED))?
                .split(' ')
                .collect::<Vec<_>>();
            let [old_mode, new_mode, old, new, code] = words.as_slice() else {
                return Err(invalid(UNSUPPORTED).into());
            };
            let zero = |id: &str| id.len() == width && id.bytes().all(|b| b == b'0');
            let present = |mode: &str, id: &str| {
                matches!(mode, "100644" | "100755" | "120000") && oid(id, width)
            };
            let valid = match *code {
                "A" => *old_mode == "000000" && zero(old) && present(new_mode, new),
                "D" => *new_mode == "000000" && zero(new) && present(old_mode, old),
                "M" | "T" | "R100" => present(old_mode, old) && present(new_mode, new),
                _ => false,
            };
            if !valid || (*code == "R100" && old != new) {
                return Err(invalid(UNSUPPORTED).into());
            }
            let first = fields
                .next()
                .filter(|p| path_ok(p))
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            let last = if *code == "R100" {
                fields
                    .next()
                    .filter(|p| path_ok(p))
                    .ok_or_else(|| invalid(UNSUPPORTED))?
            } else {
                first
            };
            if (*code != "A" && !sources.insert(first))
                || (*code != "D" && !destinations.insert(last))
            {
                return Err(invalid(UNSUPPORTED).into());
            }
            for id in [*old, *new] {
                if !zero(id) {
                    objects.insert(id.to_owned());
                }
            }
        }
        Ok(objects)
    }

    fn blob_sizes(view: &View, objects: &BTreeSet<String>, deadline: Instant) -> Result<()> {
        let mut cmd = view.command();
        cmd.args([
            "cat-file",
            "--batch-check=%(objectname) %(objecttype) %(objectsize)",
        ]);
        let mut input = String::new();
        for id in objects {
            input.push_str(id);
            input.push('\n');
        }
        let bytes = run(cmd, Some(input.into_bytes()), MAX_RAW, deadline)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid(UNSUPPORTED))?;
        let mut records = text
            .strip_suffix('\n')
            .ok_or_else(|| invalid(UNSUPPORTED))?
            .split('\n');
        let mut total = 0u64;
        for expected in objects {
            let mut fields = records
                .next()
                .ok_or_else(|| invalid(UNSUPPORTED))?
                .split(' ');
            if fields.next() != Some(expected.as_str()) || fields.next() != Some("blob") {
                return Err(invalid(UNSUPPORTED).into());
            }
            let size = fields
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            if size > MAX_BLOB || fields.next().is_some() {
                return Err(invalid(LIMIT).into());
            }
            total = total
                .checked_add(size)
                .filter(|n| *n <= MAX_EXPANDED)
                .ok_or_else(|| invalid(LIMIT))?;
        }
        if records.next().is_some() {
            return Err(invalid(UNSUPPORTED).into());
        }
        Ok(())
    }

    pub(super) fn create(request: Request) -> Result<Artifact> {
        let deadline = Instant::now() + TIME;
        let common = common_directory(&request)?;
        let selected = request
            .query
            .selection
            .as_deref()
            .filter(|id| oid(id, id.len()))
            .ok_or_else(|| invalid(STALE))?;
        let width = selected.len();
        let objects = stores(&common, width, deadline)?;
        let selection = verify_row(&request)?;
        let parent = parent(&selection, request.parent.as_deref(), request.format)?;
        let view = View::create(&common, &selection, &request.query.path)?;
        if view.verify_commit(&selection.commit, width, deadline)? != selection.parents {
            return Err(invalid(STALE).into());
        }
        if let Some(parent) = &parent {
            view.verify_commit(parent, width, deadline)?;
        }
        let raw = run(
            view.diff(&selection.commit, parent.as_deref(), false),
            None,
            MAX_RAW,
            deadline,
        )?;
        blob_sizes(&view, &raw_objects(&raw, width)?, deadline)?;
        // The raw proof and the output body come from the same invocation;
        // don't assemble diff bytes by scraping a human-readable preview.
        let combined = run(
            view.diff(&selection.commit, parent.as_deref(), true),
            None,
            MAX_PATCH_BYTES + raw.len() + 1,
            deadline,
        )?;
        let body = combined
            .strip_prefix(raw.as_slice())
            .and_then(|s| s.strip_prefix(&[0]))
            .filter(|s| s.starts_with(b"diff --git "))
            .ok_or_else(|| invalid(STALE))?;
        let bytes = if request.format == Format::Raw {
            body.to_vec()
        } else {
            let mail = run(
                view.mail(&selection.commit, parent.is_none()),
                None,
                MAX_PATCH_BYTES,
                deadline,
            )?;
            let prefix = format!("From {} Mon Sep 17 00:00:00 2001\n", selection.commit);
            if !mail.starts_with(prefix.as_bytes()) {
                return Err(invalid(UNSUPPORTED).into());
            }
            view.verify_mail(&mail, body, deadline)?;
            mail
        };
        if bytes.len() > MAX_PATCH_BYTES {
            return Err(invalid(LIMIT).into());
        }
        if common_directory(&request)? != common
            || stores(&common, width, deadline)? != objects
            || verify_row(&request)? != selection
        {
            return Err(invalid(STALE).into());
        }
        check_time(deadline)?;
        let sha256 = format!("{:x}", Sha256::digest(&bytes));
        Ok(Artifact {
            commit: selection.commit,
            parent,
            format: request.format,
            bytes,
            sha256,
        })
    }
}

#[cfg(all(test, unix))]
mod tests;
