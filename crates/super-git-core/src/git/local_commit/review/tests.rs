use std::process::Command;

use super::*;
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
    let page = read_log(LogRequest {
        path: repo.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    CommitInput {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        member_id: page.member_id,
        work_id: None,
        head: page.head.unwrap(),
        branch: page.branch.unwrap_or_default(),
        message: "Update guide".into(),
        scope: CommitScope::All,
        selected: files.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn single_and_work_commit_previews_require_the_selected_member() {
    let temp = setup();
    let owner = tempfile::tempdir().unwrap();
    let linked = owner.path().join("linked");
    git(
        temp.path(),
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    fs::write(linked.join("guide"), "selected\n").unwrap();
    git(&linked, &["add", "guide"]);
    let main = request(temp.path(), &["guide"]);
    let mut input = selected(&linked, &["guide"]);
    assert_eq!(input.instance, main.instance);
    assert_eq!(input.head, main.head);
    assert_ne!(input.member_id, main.member_id);
    for name in ["member_id", "instance"] {
        let mut old = serde_json::to_value(&input).unwrap();
        old.as_object_mut().unwrap().remove(name);
        assert!(serde_json::from_value::<CommitInput>(old).is_err());
    }
    let index = fs::read(input.git_dir.join("index")).unwrap();
    let refs = git(&linked, &["for-each-ref"]);
    let member_id = input.member_id.clone();
    for run in [None, Some("735ca080-5936-437c-ada9-8a750204cb18".into())] {
        input.work_id = run;
        input.member_id.clone_from(&member_id);
        let plan = preview(&input).unwrap();
        assert!(plan.review.blockers.is_empty());
        assert_eq!(
            plan.plan_id,
            hash(&serde_json::to_vec(&("super-git.commit.v2", &input, &plan.review)).unwrap())
        );
        for stale in [String::new(), main.member_id.clone()] {
            input.member_id = stale;
            assert!(preview(&input).is_err());
            assert!(super::super::reconcile::can_review_again(&input, &plan.plan_id).is_err());
        }
    }
    assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), index);
    assert_eq!(git(&linked, &["for-each-ref"]), refs);
    assert_eq!(fs::read(linked.join("guide")).unwrap(), b"selected\n");
    assert!(!input.git_dir.join("super-git-commits").exists());
}

#[test]
fn a_stat_only_worktree_change_never_refreshes_the_live_index_in_preview() {
    let temp = setup();
    let repo = temp.path();
    let path = repo.join("guide");
    fs::write(&path, "chosen\n").unwrap();
    git(repo, &["add", "guide"]);
    let input = request(repo, &["guide"]);
    let index = input.git_dir.join("index");
    let before = fs::read(&index).unwrap();
    // A copy or editor save can invalidate Git's stat cache with no byte change.
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    let review = preview(&input);
    assert_eq!(
        fs::read(&index).unwrap(),
        before,
        "preview refreshed the live index"
    );
    let review = review.unwrap().review;
    assert!(review.blockers.is_empty());
    assert!(review.staged_diff.contains("+chosen"));
    assert!(review.unstaged_diff.is_empty());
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
fn a_private_index_must_preserve_cached_binary_policy() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), b"text treated as binary\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(repo.join(".git/info/attributes"), "guide diff=demo\n").unwrap();
    git(repo, &["config", "diff.demo.binary", "true"]);
    let review = inspect(&request(repo, &["guide"])).unwrap();
    assert!(review.blockers.iter().any(|b| b.contains("Binary staged")));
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

#[cfg(unix)]
mod recovery {
    use super::*;
    use crate::git::local_commit::{
        execute_with_outcome, reconcile, reconcile::binding, Outcome, Receipt, ReconcileInput,
    };
    use std::os::unix::fs::symlink;

    fn prepare(repo: &Path) -> (CommitInput, ReconcileInput) {
        fs::write(repo.join("guide"), "staged version\n").unwrap();
        git(repo, &["add", "guide"]);
        let input = request(repo, &["guide"]);
        let plan = preview(&input).unwrap();
        let query = ReconcileInput {
            path: input.path.clone(),
            git_dir: input.git_dir.clone(),
            family: input.family.clone(),
            instance: input.instance.clone(),
            work_id: None,
            branch: input.branch.clone(),
            head: input.head.clone(),
            plan_id: plan.plan_id,
        };
        (input, query)
    }

    #[test]
    fn recovery_checks_the_member_and_accepts_only_exact_legacy_receipts() {
        for work_id in [
            None,
            Some("20A3FAC0-AE81-433C-B816-7C845C94961A".to_owned()),
        ] {
            let temp = setup();
            let (mut input, mut query) = prepare(temp.path());
            input.work_id.clone_from(&work_id);
            query.work_id.clone_from(&work_id);
            query.plan_id = preview(&input).unwrap().plan_id;
            let receipt = execute(&input, &query.plan_id, true).unwrap();
            let path = input
                .git_dir
                .join("super-git-commits")
                .join(format!("{}.binding", query.plan_id));
            let token = |member: &str| {
                binding(
                    &input.path,
                    &input.git_dir,
                    &input.family,
                    &input.instance,
                    member,
                    work_id.as_deref(),
                    &receipt,
                )
                .unwrap()
            };
            assert_eq!(fs::read_to_string(&path).unwrap(), token(&input.member_id));
            assert_eq!(reconcile(&query).unwrap(), receipt);
            fs::write(&path, token("other member")).unwrap();
            assert!(reconcile(&query).is_err());

            // Reproduce the two original on-disk checksum encodings.
            let legacy = if let Some(id) = work_id {
                serde_json::to_vec(&(
                    "super-git.work-commit-binding.v1",
                    &input.path,
                    &input.git_dir,
                    &input.family,
                    &input.instance,
                    id,
                    &receipt,
                ))
                .unwrap()
            } else {
                serde_json::to_vec(&(
                    "super-git.commit-binding.v1",
                    &input.path,
                    &input.git_dir,
                    &input.family,
                    &input.instance,
                    &receipt,
                ))
                .unwrap()
            };
            fs::write(&path, hash(&legacy)).unwrap();
            assert_eq!(reconcile(&query).unwrap(), receipt);
            query.instance = "other instance".into();
            assert!(reconcile(&query).is_err());
        }
    }

    #[test]
    fn identical_git_inputs_do_not_share_work_run_authority() {
        let temp = setup();
        let (mut input, mut query) = prepare(temp.path());
        assert!(serde_json::to_value(&input)
            .unwrap()
            .get("work_id")
            .is_none());
        assert!(serde_json::to_value(&query)
            .unwrap()
            .get("work_id")
            .is_none());
        let first = "20A3FAC0-AE81-433C-B816-7C845C94961A";
        let other = "aadd3a57-e024-4316-9656-321145bc3399";
        input.work_id = Some(first.into());
        let plan = preview(&input).unwrap();
        assert_ne!(plan.plan_id, query.plan_id);
        input.work_id = Some(other.into());
        assert_ne!(preview(&input).unwrap().plan_id, plan.plan_id);
        assert!(execute(&input, &plan.plan_id, true).is_err());
        input.work_id = None;
        assert!(execute(&input, &plan.plan_id, true).is_err());
        input.work_id = Some("not-a-run".into());
        assert!(preview(&input).is_err());
        input.work_id = Some(first.into());
        input.instance.clear();
        assert!(preview(&input).is_err());

        input.instance.clone_from(&query.instance);
        let receipt = execute(&input, &plan.plan_id, true).unwrap();
        query.plan_id = plan.plan_id;
        assert!(reconcile(&query).is_err());
        query.work_id = Some(other.into());
        assert!(reconcile(&query).is_err());
        query.work_id = Some(first.into());
        assert_eq!(reconcile(&query).unwrap(), receipt);
    }

    #[test]
    fn refusal_is_distinct_from_replay_or_an_uncertain_writer() {
        let temp = setup();
        let repo = temp.path();
        let (mut input, query) = prepare(repo);
        let outcome = |input: &CommitInput, confirm| {
            execute_with_outcome(input, &query.plan_id, confirm)
                .unwrap_err()
                .outcome
        };
        assert_eq!(outcome(&input, false), Outcome::NotApplied);
        input.instance = "replaced".into();
        assert!(preview(&input).is_err());
        assert_eq!(outcome(&input, true), Outcome::Uncertain);
        input.instance.clone_from(&query.instance);
        let lock = input.git_dir.join("index.lock");
        fs::write(&lock, "occupied").unwrap();
        assert_eq!(outcome(&input, true), Outcome::Uncertain);
        assert_eq!(fs::read(&lock).unwrap(), b"occupied");
        fs::remove_file(lock).unwrap();

        fs::write(repo.join("guide"), "new working version").unwrap();
        assert_eq!(outcome(&input, true), Outcome::NotApplied);
        git(repo, &["commit", "-qm", "Different operation"]);
        assert_eq!(outcome(&input, true), Outcome::NotApplied);
        assert!(reconcile(&query).is_err());
    }

    #[test]
    fn only_a_complete_local_record_at_the_current_tip_can_be_reconciled() {
        let temp = setup();
        let repo = temp.path();
        let (input, mut query) = prepare(repo);
        let receipt = execute_with_outcome(&input, &query.plan_id, true).unwrap();
        let index = fs::read(input.git_dir.join("index")).unwrap();
        let reflog = fs::read(input.git_dir.join("logs/HEAD")).unwrap();
        assert_eq!(reconcile(&query).unwrap(), receipt);
        assert_eq!(reconcile(&query).unwrap(), receipt);
        assert_eq!(
            execute_with_outcome(&input, &query.plan_id, true)
                .unwrap_err()
                .outcome,
            Outcome::Uncertain
        );

        let dir = input.git_dir.join("super-git-commits");
        let pending = dir.join("pending.json");
        fs::write(&pending, "{}").unwrap();
        assert!(reconcile(&query).is_err());
        assert_eq!(fs::read(&pending).unwrap(), b"{}");
        fs::remove_file(pending).unwrap();
        let completed = dir.join(format!("{}.json", receipt.plan_id));
        let proof = dir.join(format!("{}.binding", receipt.plan_id));
        for file in [&completed, &proof] {
            let backup = input.git_dir.join("elsewhere");
            fs::rename(file, &backup).unwrap();
            symlink(&backup, file).unwrap();
            assert!(reconcile(&query).is_err());
            fs::remove_file(file).unwrap();
            fs::hard_link(&backup, file).unwrap();
            assert!(reconcile(&query).is_err());
            fs::remove_file(file).unwrap();
            fs::rename(&backup, file).unwrap();
        }
        let moved = input.git_dir.join("moved");
        fs::rename(&dir, &moved).unwrap();
        symlink(&moved, &dir).unwrap();
        assert!(reconcile(&query).is_err());
        fs::remove_file(&dir).unwrap();
        fs::rename(&moved, &dir).unwrap();
        assert_eq!(reconcile(&query).unwrap(), receipt);
        query.plan_id = "../outside".into();
        assert!(reconcile(&query).is_err());
        query.plan_id = receipt.plan_id.clone();
        assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), index);
        assert_eq!(fs::read(input.git_dir.join("logs/HEAD")).unwrap(), reflog);
        git(repo, &["commit", "--allow-empty", "-qm", "Advance"]);
        assert!(reconcile(&query).is_err());
        assert_eq!(
            execute_with_outcome(&input, &query.plan_id, true)
                .unwrap_err()
                .outcome,
            Outcome::Uncertain
        );
    }

    #[test]
    fn a_consistent_receipt_cannot_replace_git_object_verification() {
        let temp = setup();
        let repo = temp.path();
        let (input, query) = prepare(repo);
        let mut receipt = execute(&input, &query.plan_id, true).unwrap();
        let dir = input.git_dir.join("super-git-commits");
        let put = |receipt: &Receipt| {
            let token = binding(
                &query.path,
                &query.git_dir,
                &query.family,
                &query.instance,
                &input.member_id,
                query.work_id.as_deref(),
                receipt,
            )
            .unwrap();
            fs::write(dir.join(format!("{}.binding", query.plan_id)), token).unwrap();
            fs::write(
                dir.join(format!("{}.json", query.plan_id)),
                serde_json::to_vec(receipt).unwrap(),
            )
            .unwrap();
        };
        let actual_tree = receipt.tree.clone();
        receipt.tree = git(repo, &["rev-parse", "HEAD^1^{tree}"]);
        put(&receipt);
        assert!(reconcile(&query).is_err());

        // A valid tree and first parent are insufficient for a merge.
        receipt.tree = actual_tree;
        receipt.commit = git(
            repo,
            &[
                "commit-tree",
                &receipt.tree,
                "-p",
                &query.head,
                "-p",
                "HEAD",
                "-m",
                "Merge",
            ],
        );
        git(repo, &["update-ref", "HEAD", &receipt.commit]);
        put(&receipt);
        assert!(reconcile(&query).is_err());
    }
}
