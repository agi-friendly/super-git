use std::fs;

use super::*;
use crate::git::log::refs::Scope;
use crate::git::log::{read_desktop_log, LogRequest};

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Explorer",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_ALLOW_PROTOCOL", "")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn setup() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    git(path, &["init", "-q", "-b", "main"]);
    fs::write(path.join(":(glob)*"), "snapshot\n").unwrap();
    fs::write(path.join("other"), "unrelated\n").unwrap();
    git(path, &["add", "--all"]);
    git(path, &["commit", "-qm", "Original"]);
    temp
}

fn request(path: &Path, token: &[u8], action: Action) -> Request {
    let page = read_desktop_log(LogRequest {
        path: path.to_owned(),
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
            selection: page.head.clone(),
            head: page.head,
            branch: page.branch,
            scope: Scope {
                kind: "head".into(),
                name: None,
                snapshot: page.snapshot,
            },
            offset: 0,
        },
        token: encode(token),
        member_id: page.member_id,
        action,
        revision: None,
        parent: None,
    }
}

#[test]
fn path_tokens_are_lossless_and_never_revision_expressions() {
    for path in [
        b"\xff".as_slice(),
        b"line\n\tbreak",
        b"\\xff",
        b":(glob)*",
        b"--all",
    ] {
        assert_eq!(decode(&encode(path)).unwrap(), path);
    }
    assert_ne!(display(b"\xff"), display(b"\\xff"));
    assert_ne!(display(b"a\nb"), display(b"a\\nb"));
    for path in [
        b"/absolute".as_slice(),
        b"../outside",
        b"a//b",
        b"a/./b",
        b"b/",
        b"a\0b",
    ] {
        assert!(decode(&encode(path)).is_err());
    }
    for token in ["a", "aaQQ", "FF", "HEAD:readme"] {
        assert!(decode(token).is_err());
    }
}

#[test]
fn literal_paths_cannot_expand_or_read_later_versions() {
    let dir = setup();
    let repo = dir.path();
    let file = repo.join(":(glob)*");
    fs::write(&file, "index\n").unwrap();
    git(repo, &["add", "--all"]);
    fs::write(&file, "disk\n").unwrap();
    fs::write(repo.join(".gitattributes"), "* -diff\n").unwrap();
    git(repo, &["config", "diff.external", "false"]);
    let index = fs::read(repo.join(".git/index")).unwrap();
    let snapshot = inspect(request(repo, b":(glob)*", Action::Blob)).unwrap();
    assert_eq!(snapshot.text.as_deref(), Some("snapshot\n"));
    let mut diff = request(repo, b":(glob)*", Action::Diff);
    diff.revision.clone_from(&diff.query.selection);
    let patch = inspect(diff).unwrap().text.unwrap();
    assert!(patch.contains("+snapshot"), "{patch}");
    assert!(!patch.contains("unrelated"));
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(file).unwrap(), b"disk\n");
}

#[test]
fn selection_is_bound_to_the_page_checkout_and_snapshot() {
    let dir = setup();
    let repo = dir.path();
    let mut bad = request(repo, b"", Action::Tree);
    bad.member_id.push('!');
    assert!(inspect(bad).is_err());

    let mut wrong = request(repo, b"", Action::Tree);
    wrong.query.scope.snapshot = None;
    assert!(inspect(wrong).is_err());

    let mut invisible = request(repo, b"", Action::Tree);
    invisible.query.selection = Some(git(
        repo,
        &["commit-tree", "HEAD^{tree}", "-m", "Unreferenced"],
    ));
    assert!(inspect(invisible).is_err());

    let stale = request(repo, b"", Action::Tree);
    git(repo, &["switch", "-qc", "same-tip"]);
    assert!(inspect(stale).is_err());
}

#[test]
fn a_patch_cannot_bypass_the_verified_path_history() {
    let dir = setup();
    let repo = dir.path();
    let root = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["mv", "other", "renamed"]);
    git(repo, &["commit", "-qm", "Exact rename"]);
    let moved = request(repo, b"renamed", Action::History);
    let history = serde_json::to_value(inspect(moved).unwrap().history).unwrap();
    assert_eq!(history[0]["previous_label"], "other");
    assert_eq!(history[0]["status"], "R100");
    assert_eq!(history[1]["revision"], root);
    let mut origin = request(repo, b"renamed", Action::Diff);
    origin.revision = Some(root.clone());
    assert!(inspect(origin).unwrap().text.unwrap().contains("a/other"));
    let mut wrong = request(repo, b":(glob)*", Action::Diff);
    wrong.revision.clone_from(&wrong.query.selection);
    wrong.parent = Some(root);
    assert!(inspect(wrong).is_err());
}

#[test]
fn incomplete_and_ambiguous_history_never_authorizes_a_guess() {
    let dir = setup();
    let repo = dir.path();
    git(repo, &["mv", "other", "one"]);
    fs::copy(repo.join("one"), repo.join("two")).unwrap();
    git(repo, &["add", "--all"]);
    git(repo, &["commit", "-qm", "Two possible destinations"]);
    for name in [b"one", b"two"] {
        let history = inspect(request(repo, name, Action::History)).unwrap();
        assert!(history.partial);
        assert_eq!(history.history.len(), 1);
        let row = serde_json::to_value(&history.history[0]).unwrap();
        assert!(row["previous_label"].is_null());
    }
    let tip = git(repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join(".git/shallow"), format!("{tip}\n")).unwrap();
    let history = inspect(request(repo, b"one", Action::History)).unwrap();
    assert!(history.partial && history.history.is_empty());
    let mut fake = request(repo, b"one", Action::Diff);
    fake.revision = Some(tip);
    assert!(inspect(fake).is_err());
}

#[test]
fn an_old_name_that_became_a_folder_cannot_expand_a_file_patch() {
    let dir = setup();
    let repo = dir.path();
    let parent = git(repo, &["rev-parse", "HEAD"]);
    fs::rename(repo.join("other"), repo.join("temp")).unwrap();
    fs::create_dir(repo.join("other")).unwrap();
    fs::rename(repo.join("temp"), repo.join("other/readme")).unwrap();
    fs::write(repo.join("other/sibling"), "sibling content\n").unwrap();
    git(repo, &["add", "--all"]);
    git(
        repo,
        &[
            "commit",
            "-qm",
            "Move a file into a folder with the same name",
        ],
    );
    let diff = |name: &[u8]| {
        let mut input = request(repo, name, Action::Diff);
        input.revision.clone_from(&input.query.selection);
        input.parent = Some(parent.clone());
        inspect(input)
    };
    assert!(diff(b"other/readme").is_err());
    let folder = diff(b"other").unwrap().text.unwrap();
    assert!(folder.contains("+sibling content"));
    assert!(folder.contains("+unrelated"));
    assert!(!folder.contains("-unrelated"));
}
