use super::*;
use crate::git::log::{read_desktop_log, refs::Scope, LogRequest};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=patch@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn init(repo: &Path) {
    git(
        repo,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--template=",
            "--object-format=sha1",
        ],
    );
}

fn request(repo: &Path, selection: &str, parent: Option<&str>, format: Format) -> Request {
    let page = read_desktop_log(LogRequest {
        path: repo.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: false,
        include_changes: false,
    })
    .unwrap();
    Request {
        query: RefRequest {
            path: page.path,
            git_dir: page.git_dir,
            family: page.family,
            instance: page.instance,
            selection: Some(selection.to_owned()),
            head: page.head,
            branch: page.branch,
            scope: Scope {
                kind: "head".into(),
                name: None,
                snapshot: page.snapshot,
            },
            offset: 0,
        },
        member_id: page.member_id,
        parent: parent.map(str::to_owned),
        format,
    }
}

// Fingerprint bytes, file mode, modification time and inode identity,
// including Git metadata, not only the working files. Reading atime is
// filesystem-controlled and is not asserted.
type Fingerprint = (PathBuf, u32, i64, i64, u64, Vec<u8>);

fn fingerprint(root: &Path) -> Vec<Fingerprint> {
    fn walk(root: &Path, path: &Path, out: &mut Vec<Fingerprint>) {
        let mut children = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        children.sort();
        for child in children {
            let meta = fs::symlink_metadata(&child).unwrap();
            let bytes = if meta.is_file() {
                fs::read(&child).unwrap()
            } else if meta.is_symlink() {
                fs::read_link(&child)
                    .unwrap()
                    .as_os_str()
                    .as_encoded_bytes()
                    .to_vec()
            } else {
                Vec::new()
            };
            out.push((
                child.strip_prefix(root).unwrap().to_owned(),
                meta.mode(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ino(),
                bytes,
            ));
            if meta.is_dir() {
                walk(root, &child, out);
            }
        }
    }
    let mut records = Vec::new();
    walk(root, root, &mut records);
    records
}

fn apply(repo: &Path, patch: &[u8], check: bool) {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo).arg("apply").arg("--index");
    if check {
        cmd.arg("--check");
    }
    let mut child = cmd
        .arg("-")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(patch).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{:?}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn oracle(src: &Path, parent: Option<&str>, artifact: &Artifact) {
    let tmp = tempfile::tempdir().unwrap();
    let oracle = tmp.path().join("oracle");
    fs::create_dir(&oracle).unwrap();
    if let Some(parent) = parent {
        git(
            &oracle,
            &[
                "clone",
                "-q",
                "--no-hardlinks",
                "--no-checkout",
                src.to_str().unwrap(),
                ".",
            ],
        );
        git(&oracle, &["checkout", "-q", "--detach", parent]);
    } else {
        init(&oracle);
    }
    apply(&oracle, &artifact.bytes, true);
    apply(&oracle, &artifact.bytes, false);
    assert_eq!(
        git(&oracle, &["write-tree"]),
        git(src, &["show", "-s", "--format=%T", &artifact.commit])
    );
    assert_eq!(
        artifact.sha256,
        format!("{:x}", Sha256::digest(&artifact.bytes))
    );
}

#[test]
fn root_and_ordinary_binary_exact_rename_export_byte_artifacts() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    init(&repo);
    fs::write(repo.join("text"), b"first\n").unwrap();
    fs::write(repo.join("old name"), b"exact rename\n").unwrap();
    fs::write(repo.join("binary"), [0, 17, 255, 127, 0, 9]).unwrap();
    fs::write(repo.join("gone"), b"deleted\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Root"]);
    let root = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("text"), b"second\n").unwrap();
    fs::rename(repo.join("old name"), repo.join("new name")).unwrap();
    fs::write(repo.join("binary"), [0, 88, 255, 127, 0, 10]).unwrap();
    fs::remove_file(repo.join("gone")).unwrap();
    fs::write(repo.join("executable"), b"#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(repo.join("executable"), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("text", repo.join("link")).unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Second"]);
    let second = git(&repo, &["rev-parse", "HEAD"]);
    // A newer index and Working tree must not enter either artifact.
    fs::write(repo.join("text"), b"staged only\n").unwrap();
    git(&repo, &["add", "text"]);
    fs::write(repo.join("text"), b"working only\n").unwrap();
    fs::write(
        repo.join(".gitattributes"),
        b"* filter=unused diff=unused\n",
    )
    .unwrap();
    let before = fingerprint(&repo);
    for (selection, parent) in [(&root, None), (&second, Some(root.as_str()))] {
        for format in [Format::Raw, Format::Email] {
            let patch = create(request(&repo, selection, None, format)).unwrap();
            assert_eq!(patch.parent.as_deref(), parent);
            assert_eq!(patch.commit, *selection);
            assert!(!patch
                .bytes
                .windows(b"working only".len())
                .any(|v| v == b"working only"));
            assert!(!patch
                .bytes
                .windows(b"staged only".len())
                .any(|v| v == b"staged only"));
            assert!(patch
                .bytes
                .windows(b"GIT binary patch".len())
                .any(|v| v == b"GIT binary patch"));
            if parent.is_some() {
                assert!(patch
                    .bytes
                    .windows(b"rename from old name".len())
                    .any(|v| v == b"rename from old name"));
            }
            oracle(&repo, parent, &patch);
        }
    }
    assert_eq!(fingerprint(&repo), before);
}

#[test]
fn merge_requires_a_real_explicit_parent_email_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    init(&repo);
    fs::write(repo.join("base"), b"base\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Root"]);
    let root = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "-qb", "side"]);
    fs::write(repo.join("side"), b"side\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Side"]);
    let side = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("main"), b"main\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Main"]);
    let main = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["merge", "-q", "--no-ff", "-m", "Merge", "side"]);
    let merge = git(&repo, &["rev-parse", "HEAD"]);
    let before = fingerprint(&repo);
    assert!(create(request(&repo, &merge, None, Format::Raw)).is_err());
    assert!(create(request(&repo, &merge, Some(&root), Format::Raw)).is_err());
    assert!(create(request(&repo, &merge, Some(&main), Format::Email)).is_err());
    for parent in [&main, &side] {
        let patch = create(request(&repo, &merge, Some(parent), Format::Raw)).unwrap();
        oracle(&repo, Some(parent), &patch);
    }
    assert_eq!(fingerprint(&repo), before);
}

#[test]
fn stale_member_scope_and_nonrow_are_not_authorizations() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    init(&repo);
    fs::write(repo.join("base"), b"base\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Root"]);
    let root = git(&repo, &["rev-parse", "HEAD"]);
    let mut stale = request(&repo, &root, None, Format::Raw);
    stale.member_id.push('!');
    assert!(create(stale).is_err());
    let mut stale = request(&repo, &root, None, Format::Raw);
    stale.query.scope.snapshot = Some("0".repeat(64));
    assert!(create(stale).is_err());
    let mut stale = request(&repo, &root, None, Format::Raw);
    stale.query.selection = Some("HEAD".into());
    assert!(create(stale).is_err());
    git(&repo, &["checkout", "-qb", "unseen"]);
    fs::write(repo.join("unseen"), b"unseen\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Unseen"]);
    let unseen = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "-q", "main"]);
    assert!(create(request(&repo, &unseen, None, Format::Raw)).is_err());
    git(&repo, &["commit", "--allow-empty", "-qm", "Empty"]);
    let empty = git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(
        display_error(create(request(&repo, &empty, None, Format::Raw)).unwrap_err()),
        EMPTY
    );
}

#[test]
fn object_path_and_blob_budget_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    init(&repo);
    let mut data = vec![0u8; 9 * 1024 * 1024];
    data[1] = 1;
    fs::write(repo.join("big"), data).unwrap();
    git(&repo, &["add", "big"]);
    git(&repo, &["commit", "-qm", "Big"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let req = request(&repo, &head, None, Format::Raw);
    let before = fingerprint(&repo);
    assert_eq!(display_error(create(req.clone()).unwrap_err()), LIMIT);
    assert_eq!(fingerprint(&repo), before);
    fs::write(repo.join(".git/objects/info/Alternates"), b"never read\n").unwrap();
    let before = fingerprint(&repo);
    assert!(create(req).is_err());
    assert_eq!(fingerprint(&repo), before);
}

#[test]
fn packed_linked_checkout_and_untrusted_diff_drivers_never_execute() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let repo = base.join("repo");
    let linked = base.join("linked");
    fs::create_dir(&repo).unwrap();
    init(&repo);
    fs::write(repo.join("file"), b"base\n").unwrap();
    fs::write(
        repo.join(".gitattributes"),
        b"file diff=probe filter=probe\n",
    )
    .unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Root"]);
    let root = git(&repo, &["rev-parse", "HEAD"]);
    git(
        &repo,
        &["worktree", "add", "-qb", "side", linked.to_str().unwrap()],
    );
    fs::write(linked.join("file"), b"new\n").unwrap();
    fs::write(linked.join(":(glob)*\n홍길동"), b"literal path\n").unwrap();
    git(&linked, &["add", "--all"]);
    git(&linked, &["commit", "-qm", "Linked"]);
    let side = git(&linked, &["rev-parse", "HEAD"]);
    git(&repo, &["repack", "-ad"]);
    let marker = base.join("DISALLOWED");
    let command = format!("echo invoked > '{}'", marker.display());
    git(&repo, &["config", "diff.external", &command]);
    git(&repo, &["config", "diff.probe.textconv", &command]);
    git(&repo, &["config", "filter.probe.clean", &command]);
    git(&repo, &["config", "filter.probe.process", &command]);
    let before = fingerprint(&base);
    let patch = create(request(&linked, &side, None, Format::Raw)).unwrap();
    assert_eq!(patch.parent.as_deref(), Some(root.as_str()));
    assert!(!marker.exists());
    // Clone oracle without source config; apply only to synthetic checkout.
    oracle(&repo, Some(&root), &patch);
    assert_eq!(fingerprint(&base), before);
}

#[test]
fn patch_like_commit_message_cannot_be_mistaken_for_email_patch() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    init(&repo);
    fs::write(repo.join("file"), b"real\n").unwrap();
    git(&repo, &["add", "file"]);
    git(
        &repo,
        &[
            "commit",
            "-qm",
            "Message\n\ndiff --git a/fake b/fake\n--- a/fake\n+++ b/fake\n@@ -1 +1 @@\n-old\n+fake",
        ],
    );
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let before = fingerprint(&repo);
    assert!(create(request(&repo, &head, None, Format::Email)).is_err());
    let raw = create(request(&repo, &head, None, Format::Raw)).unwrap();
    oracle(&repo, None, &raw);
    assert_eq!(fingerprint(&repo), before);
}

#[test]
fn output_bound_rejects_large_binary_and_hardlinked_store() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    init(&repo);
    // Deterministic incompressible-ish binary to exceed the 1 MiB patch
    // bound while remaining below the per-blob and expanded-object caps.
    let mut state = 1u32;
    let mut data = vec![0u8; 1_500_000];
    for b in &mut data[1..] {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *b = state as u8;
    }
    fs::write(repo.join("big-binary"), data).unwrap();
    git(&repo, &["add", "big-binary"]);
    git(&repo, &["commit", "-qm", "Big binary"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let req = request(&repo, &head, None, Format::Raw);
    let before = fingerprint(&repo);
    assert_eq!(display_error(create(req.clone()).unwrap_err()), LIMIT);
    assert_eq!(fingerprint(&repo), before);
    let object_dir = fs::read_dir(repo.join(".git/objects"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_name().unwrap().len() == 2)
        .unwrap();
    let object = fs::read_dir(object_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::hard_link(object, repo.join("alias")).unwrap();
    let before = fingerprint(&repo);
    assert!(create(req).is_err());
    assert_eq!(fingerprint(&repo), before);
}

#[test]
fn sha256_objects_and_raw_non_utf8_bytes_are_not_lossy() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap();
    git(
        &repo,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--template=",
            "--object-format=sha256",
        ],
    );
    let path = "한국어\nname";
    fs::write(repo.join(path), b"non-UTF8 text: \xff\n").unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "SHA256"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let before = fingerprint(&repo);
    let patch = create(request(&repo, &head, None, Format::Raw)).unwrap();
    assert_eq!(patch.commit.len(), 64);
    assert!(patch.bytes.contains(&0xff)); // raw output is not a UTF-8 UI string
    let target = tempfile::tempdir().unwrap();
    git(
        target.path(),
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--template=",
            "--object-format=sha256",
        ],
    );
    apply(target.path(), &patch.bytes, true);
    apply(target.path(), &patch.bytes, false);
    assert_eq!(
        git(target.path(), &["write-tree"]),
        git(&repo, &["show", "-s", "--format=%T", &head])
    );
    assert_eq!(fingerprint(&repo), before);
}
