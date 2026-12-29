//! All Git setup and independent oracles finish while every endpoint is healthy.
//! Only this test fixture may enumerate the disposable tree for comparisons.
use super::super::{bounded_output, git_program};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) struct Fixture {
    _sandbox: tempfile::TempDir,
    root: PathBuf,
    pub(super) main: PathBuf,
    pub(super) linked: PathBuf,
    pub(super) missing: PathBuf,
    pub(super) offline: PathBuf,
    pub(super) moved: PathBuf,
    pub(super) parked: PathBuf,
    pub(super) empty: PathBuf,
    pub(super) outside: PathBuf,
    pub(super) main_history: Vec<Vec<String>>,
    pub(super) linked_history: Vec<Vec<String>>,
}

fn private(path: PathBuf) -> PathBuf {
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    path
}

// The complete Git oracle exceeds fixture_git's 16 KiB. Keep it in one walk
// so the expected seam does not depend on a page offset or a second query.
fn git(root: &Path, args: &[&str], input: Option<Vec<u8>>) -> String {
    let mut command = Command::new(git_program());
    command
        .current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_DATE", "1700100000 +0000")
        .args(args);
    String::from_utf8(bounded_output(command, input, 64 * 1024).unwrap()).unwrap()
}

fn history(root: &Path, count: usize) -> Vec<Vec<String>> {
    let rows: Vec<Vec<String>> = git(
        root,
        &["rev-list", "--topo-order", "--parents", "HEAD", "--"],
        None,
    )
    .lines()
    .map(|line| line.split_ascii_whitespace().map(str::to_owned).collect())
    .collect();
    assert_eq!(rows.len(), count);
    assert_eq!(rows[100].len(), 3);
    assert_eq!(rows.last().unwrap().len(), 1);
    rows
}

fn seed(main: &Path) {
    git(
        main,
        &[
            "init",
            "-q",
            "--template=",
            "-b",
            "main",
            "--object-format=sha1",
        ],
        None,
    );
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
        writeln!(input, "commit refs/heads/{branch}\nmark :{n}").unwrap();
        writeln!(input, "author A <a@example.invalid> {time} -0800").unwrap();
        writeln!(
            input,
            "committer C <c@example.invalid> {} +0900",
            time + 86_400
        )
        .unwrap();
        writeln!(input, "data {}\n{subject}", subject.len()).unwrap();
        if n == 1 {
            writeln!(input, "M 100644 inline sample.txt\ndata 4\nseed").unwrap();
        } else if n == 209 {
            writeln!(input, "from :204").unwrap();
        } else if branch == "side" {
            writeln!(input, "from :{}", n - 2).unwrap();
        } else if branch == "main" && n.is_multiple_of(4) {
            writeln!(input, "merge :{}", n - 1).unwrap();
        }
        writeln!(input).unwrap();
    }
    writeln!(input, "done").unwrap();
    git(main, &["fast-import", "--quiet", "--done"], Some(input));
    git(main, &["read-tree", "HEAD"], None);
    git(main, &["checkout-index", "--all"], None);
}

type Stamp = (u32, u64, i64, i64, Option<[u8; 32]>);

impl Fixture {
    pub(super) fn new() -> Self {
        let sandbox = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let root = sandbox.path().canonicalize().unwrap();
        let primary = private(root.join("main-parent"));
        let main = private(primary.join("main"));
        let selected = private(root.join("selected"));
        let other = private(root.join("other"));
        let disconnected = private(root.join("disconnected"));
        let linked = selected.join("linked");
        let missing = selected.join("missing");
        let empty = selected.join("empty");
        let offline = other.join("offline");
        let moved = other.join("moved");
        let parked = other.join("parked");
        let outside = other.join("outside");
        seed(&main);
        git(
            &main,
            &["worktree", "add", "-q", linked.to_str().unwrap(), "topic"],
            None,
        );
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "relocated",
                moved.to_str().unwrap(),
                "main",
            ],
            None,
        );
        for path in [&missing, &offline, &empty, &outside] {
            git(
                &main,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "--detach",
                    path.to_str().unwrap(),
                    "main",
                ],
                None,
            );
        }
        git(
            &main,
            &["worktree", "lock", offline.to_str().unwrap()],
            None,
        );
        git(&main, &["pack-refs", "--all", "--prune"], None);
        git(&main, &["repack", "-adq"], None);
        let main_history = history(&main, 208);
        let linked_history = history(&linked, 212);
        assert_ne!(main_history[0], linked_history[0]);
        assert_eq!(main_history[4..], linked_history[8..]);

        // Leave the generated admin records untouched. No repair, prune or
        // Git operation on these paths is allowed after this point.
        for name in ["linked", "missing", "offline", "moved", "empty", "outside"] {
            let slot = main.join(".git/worktrees").join(name);
            assert!(slot.join("gitdir").is_file());
            assert_eq!(slot.join("locked").exists(), name == "offline");
        }
        for branch in ["main", "topic"] {
            assert!(!main.join(".git/refs/heads").join(branch).exists());
        }
        assert_eq!(
            fs::read(main.join(".git/worktrees/linked/HEAD")).unwrap(),
            b"ref: refs/heads/topic\n"
        );
        fs::rename(&missing, disconnected.join("missing")).unwrap();
        fs::rename(&offline, disconnected.join("offline")).unwrap();
        fs::rename(&moved, &parked).unwrap();
        fs::rename(empty.join(".git"), disconnected.join("empty-marker")).unwrap();

        let fixture = Self {
            _sandbox: sandbox,
            root,
            main,
            linked,
            missing,
            offline,
            moved,
            parked,
            empty,
            outside,
            main_history,
            linked_history,
        };
        for absent in [&fixture.missing, &fixture.offline, &fixture.moved] {
            assert!(!absent.try_exists().unwrap());
        }
        assert!(!fixture.empty.join(".git").try_exists().unwrap());
        for present in [&fixture.linked, &fixture.parked, &fixture.outside] {
            assert!(present.join(".git").is_file());
        }
        fixture
    }

    pub(super) fn root(&self) -> PathBuf {
        self.root.clone()
    }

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
