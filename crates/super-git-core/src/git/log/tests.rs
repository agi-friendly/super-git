use std::path::Path;
use std::process::Command;

use super::*;
use crate::config::store::SavedRepository;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run Git");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

fn request(path: &Path) -> LogRequest {
    LogRequest {
        path: path.to_owned(),
        family: None,
        git_dir: None,
        selection: None,
        cursor: None,
        metadata_only: false,
        include_changes: false,
    }
}

#[test]
fn nul_fields_preserve_tabs_unicode_empty_subject_and_sha256_parents() {
    let id = "a".repeat(64);
    let parent = "b".repeat(64);
    let data = format!("{id}\0{parent}\0test\0date\0-1\0a\tcafé\0{parent}\0\0test\0date\0-1\0\0");
    let commits = parse_log(&data).unwrap();
    assert_eq!(commits[0].subject, "a\tcafé");
    assert_eq!(commits[0].parents, vec![parent]);
    assert!(commits[1].parents.is_empty());
    assert!(commits[1].subject.is_empty());
}

#[test]
fn malformed_records_do_not_create_graph_edges() {
    let id = "a".repeat(40);
    assert!(parse_log(&format!("{id}\0HEAD\0test\0date\0-1\0text\0")).is_err());
    assert!(parse_log(&format!("{id}\0\0test\0")).is_err());
    assert!(parse_log("1234\0\0test\0date\0-1\0text\0").is_err());
}

#[test]
fn unborn_detached_and_missing_selection_are_distinct() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let empty = read_log(request(repo)).unwrap();
    assert_eq!(empty.branch.as_deref(), Some("main"));
    assert!(empty.head.is_none() && empty.commits.is_empty() && empty.next.is_none());

    git(repo, &["commit", "--allow-empty", "-qm", "first"]);
    git(repo, &["switch", "-q", "--detach"]);
    let mut lookup = request(repo);
    lookup.selection = Some("1".repeat(40));
    let page = read_log(lookup).unwrap();
    assert!(page.branch.is_none());
    assert_eq!(page.head.as_ref(), Some(&page.commits[0].sha));
    assert!(!page.selection_available);
}

#[test]
fn linked_tree_uses_registry_family_but_requires_its_own_git_dir() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("project");
    let other = temp.path().join("other tree");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "first"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            other.to_str().unwrap(),
        ],
    );
    let child = other.join("nested");
    fs::create_dir(&child).unwrap();

    let main = read_log(request(&repo)).unwrap();
    let linked = read_log(request(&child)).unwrap();
    assert_eq!(linked.family, SavedRepository::from_path(&repo).unwrap().id);
    assert_eq!(main.family, linked.family);
    assert_ne!(main.git_dir, linked.git_dir);
    assert_eq!(linked.path, fs::canonicalize(other).unwrap());
    assert_eq!(linked.branch.as_deref(), Some("side"));
    let mut stale = request(&linked.path);
    stale.family = Some(linked.family);
    stale.git_dir = Some(main.git_dir);
    assert!(read_log(stale)
        .unwrap_err()
        .to_string()
        .contains("identity changed"));
}

#[test]
fn pages_are_anchored_and_match_the_git_walk() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    for i in 0..PAGE_SIZE {
        git(
            repo,
            &["commit", "--allow-empty", "-qm", &format!("row {i}")],
        );
    }
    assert!(read_log(request(repo)).unwrap().next.is_none());
    git(repo, &["commit", "--allow-empty", "-qm", "tip"]);
    let expected = git(repo, &["rev-list", "--topo-order", "HEAD"]);
    let mut lookup = request(repo);
    lookup.selection = Some(expected.lines().last().unwrap().into());
    let first = read_log(lookup).unwrap();
    assert!(first.selection_available);
    assert_eq!(first.commits.len(), PAGE_SIZE);
    let mut more = request(repo);
    more.cursor = first.next;
    let last = read_log(more).unwrap();
    assert!(last.next.is_none());
    let ids: Vec<_> = first
        .commits
        .iter()
        .chain(&last.commits)
        .map(|row| row.sha.as_str())
        .collect();
    assert_eq!(ids, expected.lines().collect::<Vec<_>>());

    let mut stale = request(repo);
    stale.cursor = Some(Cursor {
        tip: first.head.unwrap(),
        offset: PAGE_SIZE,
    });
    git(repo, &["commit", "--allow-empty", "-qm", "moved"]);
    assert!(read_log(stale)
        .unwrap_err()
        .to_string()
        .contains("HEAD changed"));
}

#[test]
fn status_is_opt_in_and_available_for_unborn_and_metadata_reads() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let minimal: LogRequest = serde_json::from_value(serde_json::json!({"path":repo})).unwrap();
    let log = read_log(minimal).unwrap();
    assert!(log.changes.is_none() && log.changes_error.is_none());

    let mut lookup = request(repo);
    lookup.include_changes = true;
    assert!(read_log(lookup).unwrap().changes.unwrap().is_empty());
    fs::create_dir(repo.join("new")).unwrap();
    fs::write(repo.join("new/file.txt"), "new").unwrap();
    git(repo, &["config", "status.showUntrackedFiles", "no"]);
    let mut lookup = request(repo);
    lookup.include_changes = true;
    lookup.metadata_only = true;
    let page = read_log(lookup).unwrap();
    assert!(page.head.is_none() && page.commits.is_empty());
    assert_eq!(
        serde_json::to_value(&page.changes).unwrap(),
        serde_json::json!([{
            "path": "new/file.txt",
            "original": null,
            "index": "?",
            "worktree": "?",
            "conflict": false,
        }])
    );
}

#[test]
fn status_distinguishes_index_and_worktree_and_preserves_rename_paths() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("old name"), "move").unwrap();
    fs::write(repo.join("mixed"), "before").unwrap();
    git(repo, &["add", "."]);
    git(
        repo,
        &["commit", "-qm", "first", "--date=2001-01-01T01:00:00Z"],
    );
    git(repo, &["mv", "old name", "new name"]);
    fs::write(repo.join("mixed"), "staged").unwrap();
    git(repo, &["add", "mixed"]);
    fs::write(repo.join("mixed"), "working").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let mut lookup = request(repo);
    lookup.include_changes = true;
    let page = read_log(lookup).unwrap();
    assert_eq!(
        page.commits[0].date,
        git(repo, &["log", "-1", "--format=%cs"])
    );
    assert_eq!(
        page.commits[0].timestamp.to_string(),
        git(repo, &["log", "-1", "--format=%ct"])
    );
    let files = page.changes.unwrap();
    assert_eq!(files.len(), 2);
    let mixed = files.iter().find(|row| row.path == "mixed").unwrap();
    assert_eq!((mixed.index, mixed.worktree), ('M', 'M'));
    assert!(mixed.original.is_none() && !mixed.conflict);
    let moved = files.iter().find(|row| row.path == "new name").unwrap();
    assert_eq!((moved.index, moved.worktree), ('R', ' '));
    assert_eq!(moved.original.as_deref(), Some("old name"));
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(repo.join("mixed")).unwrap(), b"working");
}

#[test]
fn metadata_reports_an_unmerged_path_without_changing_index_stages() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    for content in ["base", "theirs", "ours"] {
        fs::write(repo.join("file"), content).unwrap();
        git(repo, &["add", "file"]);
        git(repo, &["commit", "-qm", content]);
    }
    git(repo, &["read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1"]);
    let before = fs::read(repo.join(".git/index")).unwrap();
    let mut lookup = request(repo);
    lookup.include_changes = true;
    lookup.metadata_only = true;
    let page = read_log(lookup).unwrap();
    assert!(page.commits.is_empty() && page.head.is_some());
    let files = page.changes.unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].conflict);
    assert_eq!((files[0].index, files[0].worktree), ('U', 'U'));
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), before);
}

#[test]
fn status_failure_keeps_history_without_reporting_clean() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["commit", "-qm", "first", "--allow-empty"]);
    git(repo, &["config", "status.relativePaths", "invalid-boolean"]);
    let mut lookup = request(repo);
    lookup.include_changes = true;
    let page = read_log(lookup).unwrap();
    assert_eq!(page.commits[0].subject, "first");
    assert!(page.changes.is_none() && page.changes_error.is_some());
}

#[test]
fn status_paths_are_exact_or_rejected() {
    let files = changes::parse("C  new\nfile\0old\tname\0?? café\0".as_bytes()).unwrap();
    assert_eq!(files[0].path, "new\nfile");
    assert_eq!(files[0].original.as_deref(), Some("old\tname"));
    assert_eq!(files[1].path, "café");
    assert!(changes::parse(b"?? x\0?? \xff\0").is_err());
    assert!(changes::parse(b"R  to\0").is_err());
    assert!(changes::parse(b" M path").is_err());
    assert!(changes::parse(b"?? \0").is_err());
}
