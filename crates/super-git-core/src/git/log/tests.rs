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
    }
}

#[test]
fn nul_fields_preserve_tabs_unicode_empty_subject_and_sha256_parents() {
    let id = "a".repeat(64);
    let parent = "b".repeat(64);
    let data = format!("{id}\0{parent}\0test\0date\0a\tcafé\0{parent}\0\0test\0date\0\0");
    let commits = parse_log(&data).unwrap();
    assert_eq!(commits[0].subject, "a\tcafé");
    assert_eq!(commits[0].parents, vec![parent]);
    assert!(commits[1].parents.is_empty());
    assert!(commits[1].subject.is_empty());
}

#[test]
fn malformed_records_do_not_create_graph_edges() {
    let id = "a".repeat(40);
    assert!(parse_log(&format!("{id}\0HEAD\0test\0date\0text\0")).is_err());
    assert!(parse_log(&format!("{id}\0\0test\0")).is_err());
    assert!(parse_log("1234\0\0test\0date\0text\0").is_err());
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
