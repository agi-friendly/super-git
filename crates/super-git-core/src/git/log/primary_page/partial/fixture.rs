//! Finish setup and both independent Git oracles before disconnecting any
//! endpoint. Whole-tree inspection is reserved for the test harness.
use super::super::{
    absent, bounded_output, check, child, directory, invalid, oid, stamp, UNAVAILABLE,
};
use crate::git::command::INDEX_OVERRIDES;
use crate::Result;
use rustix::fs::{getpath, mkdirat, renameat_with, Mode, RenameFlags};
use rustix::process::geteuid;
#[cfg(test)]
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub(super) struct Fixture {
    _sandbox: tempfile::TempDir,
    root: PathBuf,
    pub(super) main: PathBuf,
    pub(super) linked: PathBuf,
    #[cfg(test)]
    pub(super) missing: PathBuf,
    #[cfg(test)]
    pub(super) offline: PathBuf,
    #[cfg(test)]
    pub(super) moved: PathBuf,
    #[cfg(test)]
    pub(super) parked: PathBuf,
    #[cfg(test)]
    pub(super) empty: PathBuf,
    #[cfg(test)]
    pub(super) outside: PathBuf,
    pub(super) main_history: Vec<Vec<String>>,
    pub(super) linked_history: Vec<Vec<String>>,
}

fn text(path: &Path) -> io::Result<&str> {
    path.to_str().ok_or_else(|| invalid(UNAVAILABLE))
}

fn require(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or_else(|| invalid(UNAVAILABLE))
}

// Keep setup out of ancestor projects even when an expected directory
// disappears. The native launcher separately validates and owns TMPDIR.
fn sandbox() -> Result<tempfile::TempDir> {
    let tmp = std::env::temp_dir();
    #[cfg(test)]
    let tmp = tmp.canonicalize()?;
    let parent = directory(&tmp)?;
    let info = parent.metadata()?;
    require(
        getpath(&parent).map_err(io::Error::from)?.to_bytes() == tmp.as_os_str().as_encoded_bytes(),
    )?;
    #[cfg(not(test))]
    require(info.uid() == geteuid().as_raw() && info.mode() & 0o077 == 0)?;
    for ancestor in tmp.ancestors() {
        require(
            !ancestor
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(".git")),
        )?;
        absent(&directory(ancestor)?, ".git")?;
    }
    let temp = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(&tmp)?;
    let root = temp.path();
    require(root.to_str().is_some_and(|s| {
        s.is_ascii()
            && !s.contains([':', '\\'])
            && !s.chars().any(char::is_control)
            && s.len() < 900
    }))?;
    let actual = checked(root, info.dev())?;
    require(actual.metadata()?.mode() & 0o7777 == 0o700)?;
    Ok(temp)
}

fn checked(path: &Path, device: u64) -> io::Result<File> {
    let fd = directory(path)?;
    let metadata = fd.metadata()?;
    require(
        metadata.dev() == device
            && metadata.uid() == geteuid().as_raw()
            && metadata.mode() & 0o022 == 0
            && getpath(&fd)?.to_bytes() == path.as_os_str().as_encoded_bytes(),
    )?;
    Ok(fd)
}

fn private(parent: &Path, name: &str, device: u64) -> io::Result<PathBuf> {
    let dir = checked(parent, device)?;
    mkdirat(&dir, name, Mode::RWXU)?;
    let path = parent.join(name);
    require(checked(&path, device)?.metadata()?.mode() & 0o7777 == 0o700)?;
    Ok(path)
}

fn marker(dir: &File, name: &str, device: u64, expected: &[u8]) -> io::Result<()> {
    let file = child(dir, name, device, false)?;
    let original = stamp(&file)?;
    require(
        original.size == expected.len() as u64 && file.metadata()?.uid() == geteuid().as_raw(),
    )?;
    let mut data = Vec::new();
    (&file).take(original.size + 1).read_to_end(&mut data)?;
    require(data == expected && stamp(&file)? == original)
}

// The fixed builder has no command or path parameters from the renderer.
// The ceiling and explicit locations prevent Git from finding another
// checkout. Setup and both oracles run inside the launcher's worker budget.
struct Setup<'a> {
    root: &'a Path,
    main: &'a Path,
    device: u64,
    deadline: Instant,
}

impl Setup<'_> {
    fn git(&self, args: &[&str], input: Option<Vec<u8>>) -> Result<String> {
        self.run(self.main, &self.main.join(".git"), args, input)
    }

    fn run(
        &self,
        tree: &Path,
        admin: &Path,
        args: &[&str],
        input: Option<Vec<u8>>,
    ) -> Result<String> {
        check(self.deadline)?;
        let dir = checked(tree, self.device)?;
        if args.first() == Some(&"init") {
            absent(&dir, ".git")?;
        } else {
            checked(admin, self.device)?;
        }
        let mut command = Command::new("/usr/bin/git");
        command
            .current_dir(tree)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("HOME", self.root)
            .env("TMPDIR", self.root)
            .env("XDG_CONFIG_HOME", self.root)
            .env("GIT_CEILING_DIRECTORIES", self.root)
            .env("GIT_DISCOVERY_ACROSS_FILESYSTEM", "0")
            .env("GIT_DIR", admin)
            .env("GIT_WORK_TREE", tree)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TRACE2", "0")
            .env("GIT_TRACE2_EVENT", "0")
            .env("GIT_TRACE2_PERF", "0")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_DATE", "1700100000 +0000")
            .args([
                "--no-pager",
                "--no-lazy-fetch",
                "--no-replace-objects",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "maintenance.auto=false",
                "-c",
                "gc.auto=0",
            ])
            .args(INDEX_OVERRIDES)
            .args(args);
        let out = bounded_output(command, input, 64 * 1024)?;
        check(self.deadline)?;
        require(
            getpath(&dir).map_err(io::Error::from)?.to_bytes()
                == tree.as_os_str().as_encoded_bytes(),
        )?;
        String::from_utf8(out).map_err(|_| invalid(UNAVAILABLE).into())
    }

    fn history(&self, tree: &Path, admin: &Path, count: usize) -> Result<Vec<Vec<String>>> {
        let rows: Vec<Vec<String>> = self
            .run(
                tree,
                admin,
                &["rev-list", "--topo-order", "--parents", "HEAD", "--"],
                None,
            )?
            .lines()
            .map(|line| line.split_ascii_whitespace().map(str::to_owned).collect())
            .collect();
        require(
            rows.len() == count
                && rows.get(100).is_some_and(|r| r.len() == 3)
                && rows.last().is_some_and(|r| r.len() == 1)
                && rows
                    .iter()
                    .all(|r| (1..=3).contains(&r.len()) && r.iter().all(|s| oid(s))),
        )?;
        Ok(rows)
    }

    fn seed(&self) -> Result<()> {
        self.git(
            &[
                "init",
                "-q",
                "--template=",
                "-b",
                "main",
                "--object-format=sha1",
            ],
            None,
        )?;
        // Each four-commit diamond closes with a merge. Fork topic at the
        // penultimate merge so both walks cross a merge at row 101, but the
        // tips and final page lengths cannot be swapped between readers.
        let mut input = Vec::new();
        for n in 1..=216usize {
            let branch = if n > 208 {
                "topic"
            } else if n % 4 == 3 {
                "side"
            } else {
                "main"
            };
            let subject = format!("{branch} {n}");
            let time = 1_700_000_000 + n;
            writeln!(input, "commit refs/heads/{branch}\nmark :{n}")?;
            writeln!(input, "author A <a@example.invalid> {time} -0800")?;
            writeln!(
                input,
                "committer C <c@example.invalid> {} +0900",
                time + 86_400
            )?;
            writeln!(input, "data {}\n{subject}", subject.len())?;
            if n == 1 {
                writeln!(input, "M 100644 inline sample.txt\ndata 4\nseed")?;
            } else if n == 209 {
                writeln!(input, "from :204")?;
            } else if branch == "side" {
                writeln!(input, "from :{}", n - 2)?;
            } else if branch == "main" && n.is_multiple_of(4) {
                writeln!(input, "merge :{}", n - 1)?;
            }
            writeln!(input)?;
        }
        writeln!(input, "done")?;

        self.git(&["fast-import", "--quiet", "--done"], Some(input))?;
        self.git(&["read-tree", "HEAD"], None)?;
        self.git(&["checkout-index", "--all"], None)?;
        Ok(())
    }
}

#[cfg(test)]
type Stamp = (u32, u64, i64, i64, Option<[u8; 32]>);

impl Fixture {
    #[cfg(test)]
    pub(super) fn new() -> Self {
        let fixture = Self::create().unwrap();
        for absent in [&fixture.missing, &fixture.offline, &fixture.moved] {
            assert!(!absent.try_exists().unwrap());
        }
        assert!(!fixture.empty.join(".git").try_exists().unwrap());
        for present in [&fixture.linked, &fixture.parked, &fixture.outside] {
            assert!(present.join(".git").is_file());
        }

        fixture
    }

    pub(super) fn create() -> Result<Self> {
        let sandbox = sandbox()?;
        let root = sandbox.path().to_owned();
        let device = directory(&root)?.metadata()?.dev();
        let primary = private(&root, "main-parent", device)?;
        let main = private(&primary, "main", device)?;
        let selected = private(&root, "selected", device)?;
        let other = private(&root, "other", device)?;
        let disconnected = private(&root, "disconnected", device)?;
        let linked = selected.join("linked");
        let missing = selected.join("missing");
        let empty = selected.join("empty");
        let offline = other.join("offline");
        let moved = other.join("moved");
        let outside = other.join("outside");

        let builder = Setup {
            root: &root,
            main: &main,
            device,
            deadline: Instant::now() + Duration::from_secs(20),
        };
        builder.seed()?;

        builder.git(&["worktree", "add", "-q", text(&linked)?, "topic"], None)?;
        builder.git(
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "relocated",
                text(&moved)?,
                "main",
            ],
            None,
        )?;
        for path in [&missing, &offline, &empty, &outside] {
            builder.git(
                &["worktree", "add", "-q", "--detach", text(path)?, "main"],
                None,
            )?;
        }
        builder.git(&["worktree", "lock", text(&offline)?], None)?;
        builder.git(&["pack-refs", "--all", "--prune"], None)?;
        builder.git(&["repack", "-adq"], None)?;
        let common = main.join(".git");
        let slots = common.join("worktrees");
        for checkout in [&linked, &missing, &offline, &moved, &empty, &outside] {
            let slot = slots.join(checkout.file_name().ok_or_else(|| invalid(UNAVAILABLE))?);
            let admin = checked(&slot, device)?;
            marker(
                &admin,
                "gitdir",
                device,
                format!("{}/.git\n", text(checkout)?).as_bytes(),
            )?;
            marker(&admin, "commondir", device, b"../..\n")?;
            marker(
                &checked(checkout, device)?,
                ".git",
                device,
                format!("gitdir: {}\n", text(&slot)?).as_bytes(),
            )?;
            if checkout == offline.as_path() {
                child(&admin, "locked", device, false)?;
            } else {
                absent(&admin, "locked")?;
            }
        }
        let heads = checked(&common.join("refs/heads"), device)?;
        for branch in ["main", "topic"] {
            absent(&heads, branch)?;
        }
        let linked_admin = slots.join("linked");
        marker(
            &checked(&linked_admin, device)?,
            "HEAD",
            device,
            b"ref: refs/heads/topic\n",
        )?;
        let main_history = builder.history(&main, &common, 208)?;
        let linked_history = builder.history(&linked, &linked_admin, 212)?;
        require(main_history[0] != linked_history[0] && main_history[4..] == linked_history[8..])?;

        // All input paths are private setup constants. Never inspect the
        // resulting destinations or run Git on this live family afterwards.
        let selected_dir = checked(&selected, device)?;
        let other_dir = checked(&other, device)?;
        let empty_dir = checked(&empty, device)?;
        let away = checked(&disconnected, device)?;
        renameat_with(
            &selected_dir,
            "missing",
            &away,
            "missing",
            RenameFlags::NOREPLACE,
        )
        .map_err(io::Error::from)?;
        renameat_with(
            &other_dir,
            "offline",
            &away,
            "offline",
            RenameFlags::NOREPLACE,
        )
        .map_err(io::Error::from)?;
        renameat_with(
            &other_dir,
            "moved",
            &other_dir,
            "parked",
            RenameFlags::NOREPLACE,
        )
        .map_err(io::Error::from)?;
        renameat_with(
            &empty_dir,
            ".git",
            &away,
            "empty-marker",
            RenameFlags::NOREPLACE,
        )
        .map_err(io::Error::from)?;

        Ok(Self {
            _sandbox: sandbox,
            root,
            main,
            linked,
            #[cfg(test)]
            missing,
            #[cfg(test)]
            offline,
            #[cfg(test)]
            moved,
            #[cfg(test)]
            parked: other.join("parked"),
            #[cfg(test)]
            empty,
            #[cfg(test)]
            outside,
            main_history,
            linked_history,
        })
    }

    pub(super) fn root(&self) -> PathBuf {
        self.root.clone()
    }

    #[cfg(test)]
    pub(super) fn fingerprint(&self) -> BTreeMap<PathBuf, Stamp> {
        fn visit(path: &Path, records: &mut BTreeMap<PathBuf, Stamp>) {
            let m = fs::symlink_metadata(path).unwrap();
            let content = if m.is_file() {
                Some(Sha256::digest(fs::read(path).unwrap()).into())
            } else if m.is_symlink() {
                let target = fs::read_link(path).unwrap();
                Some(Sha256::digest(target.as_os_str().as_encoded_bytes()).into())
            } else {
                assert!(m.is_dir());
                None
            };
            records.insert(
                path.to_owned(),
                (m.mode(), m.ino(), m.mtime(), m.mtime_nsec(), content),
            );
            if m.is_dir() {
                for child in fs::read_dir(path).unwrap() {
                    visit(&child.unwrap().path(), records);
                }
            }
        }
        let mut records = BTreeMap::new();
        visit(&self.root, &mut records);
        records
    }
}
