use std::path::PathBuf;
use std::process::Command;

use super::*;
use crate::config::store::SavedRepository;

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn setup() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.name", "Example"]);
    git(repo, &["config", "user.email", "review@example.invalid"]);
    fs::write(repo.join("guide"), "base\n").unwrap();
    git(repo, &["add", "guide"]);
    git(repo, &["commit", "-qm", "base"]);
    temp
}

fn request(repo: &Path, files: &[&str]) -> CommitInput {
    CommitInput {
        path: fs::canonicalize(repo).unwrap(),
        git_dir: PathBuf::from(git(repo, &["rev-parse", "--absolute-git-dir"])),
        family: SavedRepository::from_path(repo).unwrap().id,
        head: git(repo, &["rev-parse", "HEAD"]),
        branch: git(repo, &["branch", "--show-current"]),
        message: "Update guide".into(),
        selected: files.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn staged_patch_excludes_newer_edits_and_binds_both_versions_under_locks() {
    let temp = setup();
    let repo = temp.path();
    let path = repo.join("guide");
    fs::write(&path, "staged\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::write(&path, "working\n").unwrap();
    fs::write(repo.join("note"), "private").unwrap();
    git(repo, &["config", "diff.external", "false"]);
    git(repo, &["config", "diff.demo.textconv", "false"]);
    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(repo.join(".git/info/attributes"), "guide diff=demo\n").unwrap();
    let input = request(repo, &["guide"]);
    let index = fs::read(input.git_dir.join("index")).unwrap();
    let first = inspect(&input).unwrap();
    assert!(first.blockers.is_empty(), "{:?}", first.blockers);
    assert_eq!(first.staged_paths, ["guide"]);
    assert_eq!(first.excluded, ["guide", "note"]);
    assert_eq!(first.index_hash, super::super::hash(&index));
    assert!(first.staged_diff.contains("+staged"));
    assert!(!first.staged_diff.contains("working"));
    assert!(first.unstaged_diff.contains("-staged\n+working"));
    assert!(!first.unstaged_diff.contains("private"));

    // Final verification also runs while Git's ref transaction owns HEAD.
    fs::write(input.git_dir.join("HEAD.lock"), "").unwrap();
    fs::write(input.git_dir.join("index.lock"), "").unwrap();
    let locked = inspect(&input).unwrap();
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(locked).unwrap()
    );
    fs::write(&path, "working again\n").unwrap();
    let drift = inspect(&input).unwrap();
    assert_ne!(first.worktree_hash, drift.worktree_hash);
    assert_eq!(first.staged_entries_hash, drift.staged_entries_hash);
    assert_eq!(index, fs::read(input.git_dir.join("index")).unwrap());
}

#[test]
fn rename_requires_exact_destination_set_and_detects_new_staged_bytes() {
    let temp = setup();
    let repo = temp.path();
    let name = "guide\tpart\n2";
    git(repo, &["mv", "guide", name]);
    fs::write(repo.join("other"), "added").unwrap();
    git(repo, &["add", "other"]);
    let mut input = request(repo, &[name, "other"]);
    let first = inspect(&input).unwrap();
    assert!(first.blockers.is_empty(), "{:?}", first.blockers);
    assert_eq!(first.staged_paths, [name, "other"]);
    assert!(first.staged_diff.contains("rename from guide"));
    fs::write(repo.join("other"), "different").unwrap();
    git(repo, &["add", "other"]);
    let changed = inspect(&input).unwrap();
    assert_ne!(first.index_hash, changed.index_hash);
    assert_ne!(first.staged_entries_hash, changed.staged_entries_hash);
    input.selected.push("other".into());
    assert!(!inspect(&input).unwrap().blockers.is_empty());
    input.selected.truncate(1);
    assert!(!inspect(&input).unwrap().blockers.is_empty());
}

#[test]
fn operation_markers_and_target_drift_stop_review() {
    let temp = setup();
    let repo = temp.path();
    git(repo, &["rm", "guide"]);
    let mut input = request(repo, &["guide"]);
    assert!(inspect(&input).unwrap().blockers.is_empty());
    fs::create_dir(input.git_dir.join("sequencer")).unwrap();
    assert!(!inspect(&input).unwrap().blockers.is_empty());
    input.git_dir = repo.join("incorrect");
    assert!(inspect(&input).is_err());
    let input = request(repo, &["guide"]);
    git(repo, &["switch", "-qc", "other"]);
    assert!(inspect(&input).is_err());
    git(repo, &["switch", "--detach", "-q"]);
    assert!(inspect(&request(repo, &["guide"])).is_err());
}

#[test]
fn hidden_gitlink_cannot_enter_the_review_as_an_ordinary_file() {
    let temp = setup();
    let repo = temp.path();
    let head = git(repo, &["rev-parse", "HEAD"]);
    git(
        repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &head,
            "module",
        ],
    );
    git(repo, &["config", "diff.ignoreSubmodules", "all"]);
    assert!(inspect(&request(repo, &["module"])).is_err());
}

#[test]
fn binary_and_oversized_changes_never_produce_an_approvable_preview() {
    let temp = setup();
    let repo = temp.path();
    let input = request(repo, &["guide"]);
    fs::write(repo.join("guide"), b"binary\0payload").unwrap();
    git(repo, &["add", "guide"]);
    assert!(!inspect(&input).unwrap().blockers.is_empty());
    fs::write(repo.join("guide"), vec![b'x'; MAX_DIFF_BYTES + 1]).unwrap();
    git(repo, &["add", "guide"]);
    assert!(inspect(&input).unwrap_err().to_string().contains("1 MiB"));
}

#[cfg(unix)]
#[test]
fn hash_tracks_permissions_and_symlink_targets_without_reading_through_links() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let temp = setup();
    let repo = temp.path();
    let changes = [FileChange {
        path: "guide".into(),
        original: None,
        index: 'A',
        worktree: ' ',
        conflict: false,
    }];
    let path = repo.join("guide");
    let first = working_files(repo, &changes).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    assert_ne!(first, working_files(repo, &changes).unwrap());
    fs::rename(&path, repo.join("original")).unwrap();
    symlink("original", &path).unwrap();
    let linked = working_files(repo, &changes).unwrap();
    fs::write(repo.join("original"), "changed").unwrap();
    assert_eq!(linked, working_files(repo, &changes).unwrap());
    fs::rename(&path, repo.join("moved")).unwrap();
    symlink("missing", &path).unwrap();
    assert_ne!(linked, working_files(repo, &changes).unwrap());
}

#[test]
fn split_index_is_not_a_self_contained_snapshot() {
    let temp = setup();
    let repo = temp.path();
    git(repo, &["rm", "guide"]);
    git(repo, &["update-index", "--split-index"]);
    let review = inspect(&request(repo, &["guide"])).unwrap();
    assert!(review
        .blockers
        .iter()
        .any(|why| why.contains("Split index")));
}

#[test]
fn shared_branch_is_blocked_in_both_checkouts() {
    let temp = setup();
    let repo = temp.path();
    let sibling = tempfile::tempdir().unwrap();
    let linked = sibling.path().join("linked");
    git(
        repo,
        &[
            "worktree",
            "add",
            "--force",
            linked.to_str().unwrap(),
            "main",
        ],
    );
    for checkout in [repo, &linked] {
        git(checkout, &["rm", "guide"]);
        let input = request(checkout, &["guide"]);
        let before = fs::read(input.git_dir.join("index")).unwrap();
        let review = inspect(&input).unwrap();
        assert!(review
            .blockers
            .iter()
            .any(|why| why.contains("multiple worktrees")));
        assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), before);
        assert_eq!(git(checkout, &["rev-parse", "HEAD"]), input.head);
    }
}
