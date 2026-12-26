use std::path::PathBuf;
use std::process::Command;

use super::*;
use crate::config::store::SavedRepository;
use crate::git::local_commit::{execute, preview};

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
        scope: CommitScope::All,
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

fn selected(repo: &Path, paths: &[&str]) -> CommitInput {
    CommitInput {
        scope: CommitScope::Selected,
        ..request(repo, paths)
    }
}

#[test]
fn selected_linked_commit_uses_staged_versions_and_preserves_both_indexes() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("retained"), "original\n").unwrap();
    fs::write(repo.join("obsolete"), "obsolete\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "initial files"]);
    let owner = tempfile::tempdir().unwrap();
    let linked = owner.path().join("review tree");
    git(
        repo,
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    let parent_index = fs::read(repo.join(".git/index")).unwrap();
    fs::write(linked.join("guide"), "chosen edit\n").unwrap();
    fs::write(linked.join("retained"), "stay staged\n").unwrap();
    fs::write(linked.join("new"), "chosen addition\n").unwrap();
    git(&linked, &["rm", "obsolete"]);
    git(&linked, &["add", "."]);
    git(&linked, &["update-index", "--chmod=+x", "new"]);
    fs::write(linked.join("new"), "later addition\n").unwrap();
    fs::write(linked.join("guide"), "later edit\n").unwrap();
    fs::write(linked.join("retained"), "unrelated edits\n").unwrap();

    let input = selected(&linked, &["obsolete", "guide", "new"]);
    let index = fs::read(input.git_dir.join("index")).unwrap();
    let plan = preview(&input).unwrap();
    let review = &plan.review;
    assert!(review.blockers.is_empty(), "{:?}", review.blockers);
    assert_eq!(review.staged_paths, ["guide", "new", "obsolete"]);
    assert_eq!(review.remaining_staged, ["retained"]);
    assert!(review.staged_diff.contains("chosen edit"));
    assert!(review.staged_diff.contains("chosen addition"));
    assert!(!review.staged_diff.contains("stay staged"));
    assert!(!review.staged_diff.contains("later"));
    assert!(review.unstaged_diff.contains("later edit"));
    assert!(review.unstaged_diff.contains("later addition"));
    assert!(review.unstaged_diff.contains("unrelated edits"));

    let receipt = execute(&input, &plan.plan_id, true).unwrap();
    assert_eq!(receipt.parent, input.head);
    assert_eq!(git(&linked, &["show", "HEAD:guide"]), "chosen edit");
    assert_eq!(git(&linked, &["show", "HEAD:new"]), "chosen addition");
    assert!(git(&linked, &["ls-tree", "HEAD", "new"]).starts_with("100755 blob "));
    assert_eq!(git(&linked, &["ls-tree", "HEAD", "obsolete"]), "");
    assert_eq!(git(&linked, &["show", "HEAD:retained"]), "original");
    assert_eq!(git(&linked, &["show", ":retained"]), "stay staged");
    assert_eq!(
        git(&linked, &["diff", "--cached", "--name-only"]),
        "retained"
    );
    assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), index);
    assert_eq!(fs::read(linked.join("guide")).unwrap(), b"later edit\n");
    assert_eq!(fs::read(linked.join("new")).unwrap(), b"later addition\n");
    assert_eq!(
        fs::read(linked.join("retained")).unwrap(),
        b"unrelated edits\n"
    );
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), input.head);
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), parent_index);
    assert_eq!(fs::read(repo.join("guide")).unwrap(), b"base\n");
}

#[test]
fn selected_paths_are_literal_even_when_named_like_globs_or_options() {
    let temp = setup();
    let repo = temp.path();
    let picks = ["*.txt", ":(exclude)kept.txt", "-flag", "part\t1\n경로"];
    for name in picks.into_iter().chain(["kept.txt"]) {
        fs::write(repo.join(name), name).unwrap();
    }
    git(repo, &["add", "."]);
    let input = selected(repo, &picks);
    let plan = preview(&input).unwrap();
    assert!(plan.review.blockers.is_empty());
    assert_eq!(plan.review.remaining_staged, ["kept.txt"]);
    execute(&input, &plan.plan_id, true).unwrap();
    let paths = git(repo, &["ls-tree", "-rz", "--name-only", "HEAD"]);
    let actual: BTreeSet<_> = paths.split_terminator('\0').collect();
    assert_eq!(actual, picks.into_iter().chain(["guide"]).collect());
    assert_eq!(git(repo, &["diff", "--cached", "--name-only"]), "kept.txt");
}

#[test]
fn old_requests_require_every_path_and_selective_plans_bind_the_scope() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("a"), "A").unwrap();
    fs::write(repo.join("b"), "B").unwrap();
    git(repo, &["add", "."]);
    let input = selected(repo, &["a"]);
    let mut json = serde_json::to_value(&input).unwrap();
    assert_eq!(json["scope"], "selected");
    json.as_object_mut().unwrap().remove("scope");
    let legacy: CommitInput = serde_json::from_value(json).unwrap();
    assert_eq!(legacy.scope, CommitScope::All);
    assert!(!preview(&legacy).unwrap().review.blockers.is_empty());
    for invalid in [&[][..], &["a", "a"], &["a", "missing"], &["*"]] {
        assert!(!preview(&selected(repo, invalid))
            .unwrap()
            .review
            .blockers
            .is_empty());
    }
    let plan = preview(&input).unwrap();
    assert!(execute(&legacy, &plan.plan_id, true).is_err());
    assert!(execute(&selected(repo, &["b"]), &plan.plan_id, true).is_err());
    assert!(execute(&input, &plan.plan_id, false).is_err());
    fs::write(repo.join("b"), "changed staged B").unwrap();
    git(repo, &["add", "b"]);
    assert!(execute(&input, &plan.plan_id, true).is_err());
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), input.head);
    let full = selected(repo, &["a", "b"]);
    let full_plan = preview(&full).unwrap();
    assert!(full_plan.review.remaining_staged.is_empty());
    execute(&full, &full_plan.plan_id, true).unwrap();
    assert_eq!(git(repo, &["show", "HEAD:b"]), "changed staged B");
}

#[test]
fn partial_commit_rejects_renames_and_file_directory_exchanges() {
    let temp = setup();
    let repo = temp.path();
    git(repo, &["mv", "guide", "moved"]);
    fs::write(repo.join("other"), "other").unwrap();
    git(repo, &["add", "."]);
    for pick in ["other", "moved"] {
        assert!(preview(&selected(repo, &[pick])).is_err());
    }
    assert!(preview(&selected(repo, &["other", "moved"]))
        .unwrap()
        .review
        .blockers
        .is_empty());
    let temp = setup();
    let repo = temp.path();
    git(repo, &["rm", "guide"]);
    fs::create_dir(repo.join("guide")).unwrap();
    fs::write(repo.join("guide/entry"), "unrelated").unwrap();
    git(repo, &["add", "."]);
    assert!(preview(&selected(repo, &["guide/entry"])).is_err());
}

#[test]
fn pending_staging_receipt_blocks_both_scopes() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("a"), "A").unwrap();
    fs::write(repo.join("b"), "B").unwrap();
    git(repo, &["add", "."]);
    let part = selected(repo, &["a"]);
    let full = request(repo, &["a", "b"]);
    let plan = preview(&part).unwrap();
    let dir = part.git_dir.join("super-git-stage");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("pending.json"), "{}").unwrap();
    for input in [&part, &full] {
        let blocked = preview(input).unwrap();
        assert!(blocked
            .review
            .blockers
            .iter()
            .any(|s| s.contains("Unfinished staging")));
    }
    assert!(execute(&part, &plan.plan_id, true).is_err());
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), part.head);
}
