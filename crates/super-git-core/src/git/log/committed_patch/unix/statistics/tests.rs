use super::*;
use crate::git::log::committed_patch::statistics;
use crate::git::log::{
    read_desktop_log,
    refs::{RefRequest, Scope},
    LogRequest,
};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};

fn output(repo: &Path, args: &[&str], input: Option<&[u8]>) -> Vec<u8> {
    let mut child = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=synthetic@example.invalid",
            "-c",
            "diff.indentHeuristic=false",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(data) = input {
        child.stdin.take().unwrap().write_all(data).unwrap();
    }
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}
fn git(repo: &Path, args: &[&str]) -> String {
    String::from_utf8(output(repo, args, None))
        .unwrap()
        .trim_end()
        .into()
}
fn setup(format: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    git(
        temp.path(),
        &[
            "init",
            "-q",
            "--template=",
            "-b",
            "main",
            &format!("--object-format={format}"),
        ],
    );
    temp
}
fn commit(repo: &Path, message: &str) -> String {
    git(repo, &["add", "--all"]);
    git(repo, &["commit", "-qm", message]);
    git(repo, &["rev-parse", "HEAD"])
}
fn request(repo: &Path, sha: &str, parent: Option<&str>) -> StatisticsRequest {
    let page = read_desktop_log(LogRequest {
        path: repo.into(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: false,
        include_changes: false,
    })
    .unwrap();
    StatisticsRequest {
        query: RefRequest {
            path: page.path,
            git_dir: page.git_dir,
            family: page.family,
            instance: page.instance,
            head: page.head,
            branch: page.branch,
            scope: Scope {
                kind: "head".into(),
                name: None,
                snapshot: page.snapshot,
            },
            offset: 0,
            selection: Some(sha.into()),
        },
        member_id: page.member_id,
        parent: parent.map(str::to_owned),
    }
}

type Stamp = (PathBuf, u32, u64, i64, i64, Vec<u8>);
fn fingerprint(repo: &Path) -> Vec<Stamp> {
    fn walk(path: &Path, root: &Path, rows: &mut Vec<Stamp>) {
        let mut entries = fs::read_dir(path)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        entries.sort();
        for entry in entries {
            let m = fs::symlink_metadata(&entry).unwrap();
            let bytes = if m.is_file() {
                fs::read(&entry).unwrap()
            } else if m.is_symlink() {
                fs::read_link(&entry)
                    .unwrap()
                    .as_os_str()
                    .as_encoded_bytes()
                    .to_vec()
            } else {
                vec![]
            };
            rows.push((
                entry.strip_prefix(root).unwrap().to_owned(),
                m.mode(),
                m.ino(),
                m.mtime(),
                m.mtime_nsec(),
                bytes,
            ));
            if m.is_dir() {
                walk(&entry, root, rows);
            }
        }
    }
    let mut rows = Vec::new();
    walk(repo, repo, &mut rows);
    rows
}

fn oracle(repo: &Path, stats: &Statistics) {
    let reference = output(
        repo,
        &[
            &format!("--attr-source={}", stats.commit),
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            "-z",
            "--find-renames=100%",
            stats.parent.as_deref().unwrap_or("--root"),
            &stats.commit,
            "--",
        ],
        None,
    );
    let expected = numstat(&reference).unwrap();
    assert_eq!(expected.len(), stats.rows.len());
    for row in &stats.rows {
        let (key, counts) = expected
            .iter()
            .find(|((old, path), _)| {
                token(path) == row.token && old.map(token) == row.original_token
            })
            .unwrap();
        // Gitlinks deliberately report unknown instead of synthetic lines.
        if key.1 != b"submodule" {
            assert_eq!(*counts, (row.added, row.removed));
        }
    }
}
fn find<'a>(stats: &'a Statistics, name: &str) -> &'a Statistic {
    stats.rows.iter().find(|r| r.label == name).unwrap()
}

#[test]
fn text_binary_rename_empty_delete_mode_and_crlf_whole_file_counts() {
    let d = setup("sha1");
    let repo = d.path();
    for (name, bytes) in [
        ("normal", b"one\ntwo\n".as_slice()),
        ("delete", b"old\n"),
        ("old name", b"rename\n"),
        ("binary", b"\0\xff"),
        ("mode", b"mode\n"),
        ("crlf", b"a\nb\n"),
        ("encoding", b"A\nB\n"),
    ] {
        fs::write(repo.join(name), bytes).unwrap();
    }
    let root = commit(repo, "Root");
    fs::write(repo.join("normal"), b"one\nthree\n").unwrap();
    fs::remove_file(repo.join("delete")).unwrap();
    fs::rename(repo.join("old name"), repo.join("길\tname")).unwrap();
    fs::write(repo.join("binary"), b"\0\x01").unwrap();
    fs::write(repo.join("empty"), b"").unwrap();
    fs::write(repo.join("new"), b"1\n2\n3\n").unwrap();
    fs::set_permissions(repo.join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(repo.join("crlf"), b"a\r\nb\r\n").unwrap();
    fs::write(repo.join("encoding"), b"\xff\xfeA\0\n\0B\0\n\0").unwrap();
    let head = commit(repo, "Changes");
    fs::write(repo.join("normal"), b"staged\n").unwrap();
    git(repo, &["add", "normal"]);
    fs::write(repo.join("normal"), b"working\n").unwrap();
    // Current working attributes must not turn a committed text comparison
    // into a binary result.
    fs::write(repo.join(".gitattributes"), b"normal -diff\n").unwrap();
    let request = request(repo, &head, None);
    let before = fingerprint(repo);
    let stats = statistics(request, || false).unwrap();
    assert_eq!(before, fingerprint(repo));
    oracle(repo, &stats);
    assert_eq!(stats.parent.as_deref(), Some(root.as_str()));
    assert_eq!(
        (find(&stats, "normal").added, find(&stats, "normal").removed),
        (Some(1), Some(1))
    );
    assert_eq!(
        (find(&stats, "crlf").added, find(&stats, "crlf").removed),
        (Some(2), Some(2))
    );
    for name in ["binary", "encoding"] {
        assert_eq!(
            (find(&stats, name).added, find(&stats, name).removed),
            (None, None)
        );
    }
    for name in ["mode", "empty", "길\\tname"] {
        assert_eq!(
            (find(&stats, name).added, find(&stats, name).removed),
            (Some(0), Some(0))
        );
    }
    assert_eq!(
        find(&stats, "길\\tname").original_token,
        Some(token(b"old name"))
    );
    assert_eq!(
        (find(&stats, "delete").added, find(&stats, "delete").removed),
        (Some(0), Some(1))
    );
    assert_eq!(find(&stats, "new").added, Some(3));
}

#[test]
fn root_sha256_unicode_nonutf8_opaque_paths_and_empty_commit() {
    let d = setup("sha256");
    let repo = d.path();
    let blob = git(repo, &["hash-object", "-w", "--", "/dev/null"]);
    let mut tree = format!("100644 blob {blob}\t").into_bytes();
    tree.extend(b"\xff\tfile\0");
    let tree = String::from_utf8(output(repo, &["mktree", "-z"], Some(&tree))).unwrap();
    let head = git(repo, &["commit-tree", tree.trim(), "-m", "Root"]);
    git(repo, &["update-ref", "refs/heads/main", &head]);
    let stats = statistics(request(repo, &head, None), || false).unwrap();
    oracle(repo, &stats);
    assert!(stats.parent.is_none());
    assert_eq!(stats.rows[0].token, "ff0966696c65");
    assert_eq!(stats.rows[0].label, "\\xff\\tfile");
    assert_eq!(stats.rows[0].added, Some(0));
    let empty = git(
        repo,
        &["commit-tree", tree.trim(), "-p", &head, "-m", "Empty"],
    );
    git(repo, &["update-ref", "refs/heads/main", &empty]);
    let stats = statistics(request(repo, &empty, None), || false).unwrap();
    assert!(stats.rows.is_empty());
}

#[test]
fn explicit_merge_parent_gitlink_and_stale_grants() {
    let d = setup("sha1");
    let repo = d.path();
    fs::write(repo.join("base"), b"base\n").unwrap();
    let root = commit(repo, "root");
    git(repo, &["checkout", "-qb", "topic"]);
    fs::write(repo.join("topic"), b"topic\n").unwrap();
    let topic = commit(repo, "topic");
    git(repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("main"), b"main\n").unwrap();
    let main = commit(repo, "main");
    git(repo, &["merge", "-q", "--no-ff", "topic", "-m", "Merge"]);
    let merge = git(repo, &["rev-parse", "HEAD"]);
    assert!(statistics(request(repo, &merge, None), || false).is_err());
    for parent in [&main, &topic] {
        let report = statistics(request(repo, &merge, Some(parent)), || false).unwrap();
        oracle(repo, &report);
        assert_eq!(report.parent_count, 2);
    }
    assert!(statistics(request(repo, &merge, Some(&root)), || false).is_err());
    let stale = request(repo, &merge, Some(&main));
    git(
        repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{root},submodule"),
        ],
    );
    git(repo, &["commit", "-qm", "Gitlink"]);
    let head = git(repo, &["rev-parse", "HEAD"]);
    let stats = statistics(request(repo, &head, None), || false).unwrap();
    assert_eq!(
        (
            find(&stats, "submodule").added,
            find(&stats, "submodule").removed
        ),
        (None, None)
    );
    assert!(statistics(stale, || false).is_err());
    let req = request(repo, &head, None);
    let mut forged = req.clone();
    forged.member_id = "wrong".into();
    assert!(statistics(forged, || false).is_err());
    assert!(statistics(req.clone(), || true).is_err());
    let calls = AtomicUsize::new(0);
    assert!(statistics(req, || calls.fetch_add(1, Ordering::Relaxed) > 2).is_err());
}

#[test]
fn strict_numeric_and_raw_path_pair_parser() {
    let oid = "a".repeat(40);
    let raw = format!(":100644 100644 {oid} {oid} R100\0old\0new\0").into_bytes();
    let good = [raw.as_slice(), b"0\t0\t\0old\0new\0"].concat();
    let rows = join(&raw, &good, 40).unwrap();
    assert_eq!(rows[0].added, Some(0));
    for bad in [
        b"0\t0\t\0old\0else\0".as_slice(),
        b"-\t0\t\0old\0new\0",
        b"0\t0\tnew\0",
        b"0\t0\t\0old\0new",
        b"18446744073709551616\t0\t\0old\0new\0",
    ] {
        assert!(join(&raw, &[raw.as_slice(), bad].concat(), 40).is_err());
    }
    assert!(join(&raw, b"forged", 40).is_err());
    assert!(numstat(b"1\t2\t../file\0").is_err());
    assert!(numstat(b"1\t2\tfile\0".repeat(MAX_ROWS + 1).as_slice()).is_err());
}

#[test]
fn packed_linked_committed_attributes_and_type_change_are_read_only() {
    let base = tempfile::tempdir().unwrap();
    let repo = base.path().join("main");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "--template=", "-b", "main"]);
    fs::write(
        repo.join(".gitattributes"),
        b"forced -diff\ntext diff=probe\n",
    )
    .unwrap();
    fs::write(repo.join("forced"), b"base\n").unwrap();
    fs::write(repo.join("text"), b"base\n").unwrap();
    fs::write(repo.join("type"), b"target\n").unwrap();
    let root = commit(&repo, "Root");
    let linked = base.path().join("linked");
    git(
        &repo,
        &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
    );
    fs::write(linked.join("forced"), b"edit\n").unwrap();
    fs::write(linked.join("text"), b"edit\n").unwrap();
    fs::remove_file(linked.join("type")).unwrap();
    std::os::unix::fs::symlink("target", linked.join("type")).unwrap();
    let head = commit(&linked, "Linked");
    git(&repo, &["repack", "-ad"]);
    let marker = base.path().join("must-not-run");
    let driver = format!("echo invoked > '{}'", marker.display());
    git(&repo, &["config", "diff.external", &driver]);
    git(&repo, &["config", "diff.probe.textconv", &driver]);
    let req = request(&linked, &head, None);
    let before = fingerprint(base.path());
    let stats = statistics(req, || false).unwrap();
    assert_eq!(before, fingerprint(base.path()));
    assert!(!marker.exists());
    assert_eq!(stats.parent.as_deref(), Some(root.as_str()));
    assert_eq!(
        (find(&stats, "forced").added, find(&stats, "forced").removed),
        (None, None)
    );
    assert_eq!(
        (find(&stats, "text").added, find(&stats, "text").removed),
        (Some(1), Some(1))
    );
    assert_eq!(find(&stats, "type").status, "T");
    oracle(&linked, &stats);
    assert!(!marker.exists());
}
