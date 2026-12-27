use std::process::Command;

use super::*;
use crate::config::store::{AppHome, AppHomeSource, ConfigStore};
use crate::git::execute_worktree::execute_worktree_create_plan;
use crate::git::execute_worktree_remove::validate_fresh_scan;
use crate::git::preview_worktree::preview_worktree_create;
use crate::git::preview_worktree_remove::preview_worktree_remove;
use crate::model::ExecuteUndoToken;

fn created(temp: &tempfile::TempDir) -> WorktreeUndoToken {
    let repo = temp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    fs::write(repo.join("content"), "unchanged\n").unwrap();
    git(&["add", "content"]);
    git(&["commit", "-qm", "initial"]);
    git(&["branch", "topic"]);
    let home = AppHome::from_home(temp.path().join("state"), AppHomeSource::EnvSuperGitHome);
    let plan = preview_worktree_create(
        &repo,
        &home,
        &ConfigStore::new(home.config_file.clone()),
        None,
        "topic".into(),
    )
    .unwrap();
    let result = execute_worktree_create_plan(plan).unwrap();
    let Some(ExecuteUndoToken::Worktree(token)) = result.undo_token else {
        panic!("creation must issue a worktree token");
    };
    *token
}

#[test]
fn unchanged_head_and_paths_do_not_authorize_replaced_checkout_or_admin() {
    for replace_admin in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let token = created(&temp);
        let git = Git::default();
        let admin = git
            .run_path_in(&token.target_path, ["rev-parse", "--absolute-git-dir"])
            .unwrap();
        validate_removal_target(&git, &token).unwrap();
        let preview = || preview_worktree_remove(&token.repository, &token.target_path).unwrap();
        let scan = || {
            worktree_remove::scan_worktree_remove_target(&token.repository, &token.target_path)
                .unwrap()
        };
        let approved = preview();
        assert_eq!(
            approved.target.generation.as_ref(),
            Some(&token.target_generation)
        );
        validate_fresh_scan(&approved, &scan()).unwrap();
        let snapshot = || {
            (
                fs::read(token.target_path.join("content")).unwrap(),
                fs::read(admin.join("index")).unwrap(),
                fs::read(&token.execution_record_path).unwrap(),
                git.run_in(&token.target_path, ["show-ref", "--head"])
                    .unwrap()
                    .stdout,
                worktree::list_worktrees(&token.repository).unwrap(),
            )
        };
        let before = snapshot();
        // Keep every file and Git pointer intact, changing just one directory's
        // identity. Only exercise the read-only check on this replacement.
        let dir = if replace_admin {
            &admin
        } else {
            &token.target_path
        };
        let saved = temp.path().join("original");
        fs::rename(dir, &saved).unwrap();
        fs::create_dir(dir).unwrap();
        for entry in fs::read_dir(saved).unwrap() {
            let entry = entry.unwrap();
            fs::rename(entry.path(), dir.join(entry.file_name())).unwrap();
        }
        validate_target_head_and_ref(&git, &token).unwrap();
        validate_target_is_clean(&token.target_path).unwrap();
        assert!(matches!(
            validate_removal_target(&git, &token),
            Err(SuperGitError::UndoPreconditionMismatch { field, .. }) if field == "target_generation"
        ));
        let replaced = scan();
        assert!(matches!(
            validate_fresh_scan(&approved, &replaced),
            Err(SuperGitError::ExecutePreconditionMismatch { field, .. }) if field == "target.generation"
        ));
        let reviewed = preview();
        assert_ne!(approved.plan_id, reviewed.plan_id);
        validate_fresh_scan(&reviewed, &replaced).unwrap();
        assert_eq!(before, snapshot());
    }
}

#[test]
fn missing_generation_and_legacy_receipts_fail_closed() {
    let temp = tempfile::tempdir().unwrap();
    let token = created(&temp);
    let mut legacy = serde_json::to_value(&token).unwrap();
    legacy.as_object_mut().unwrap().remove("target_generation");
    let legacy = serde_json::from_value(legacy).unwrap();
    assert_eq!(
        validate_static_token(&legacy).unwrap_err().code(),
        "worktree_generation_required"
    );

    let mut receipt = read_record(&token).unwrap();
    receipt.target_generation = None;
    write_record_replace(&token.execution_record_path, &receipt).unwrap();
    assert_eq!(
        validate_execution_record(&token).unwrap_err().code(),
        "execution_record_generation_mismatch"
    );
    receipt.schema_version = "super-git.worktree-execution.v0.1".to_string();
    write_record_replace(&token.execution_record_path, &receipt).unwrap();
    assert_eq!(
        validate_execution_record(&token).unwrap_err().code(),
        "unsupported_execution_record_schema"
    );
    validate_removal_target(&Git::default(), &token).unwrap();
}

#[test]
fn concurrent_interrupted_and_consumed_claims_cannot_authorize_another_undo() {
    let temp = tempfile::tempdir().unwrap();
    let token = created(&temp);
    let file = fs::File::open(&token.execution_record_path).unwrap();
    file.try_lock().unwrap();
    // A concurrent spawn can briefly retain the same open file description.
    // Closing only our descriptor does not release an inherited flock.
    let inherited = file.try_clone().unwrap();
    drop(file);
    assert_eq!(
        claim_undo(&token).unwrap_err().code(),
        "execution_record_lock_failed"
    );
    inherited.unlock().unwrap();
    let mut pending = claim_undo(&token).unwrap();
    assert_eq!(
        validate_execution_record(&token).unwrap_err().code(),
        "undo_outcome_unconfirmed"
    );
    assert!(matches!(
        partial_failure(&token, std::io::Error::other("interrupted").into()),
        SuperGitError::UndoWorktreePartialFailure {
            target_path_exists: Some(true),
            worktree_list_entry_present: Some(true),
            ..
        }
    ));
    pending.status = "undone".to_string();
    pending.undo_token = None;
    write_record_replace(&token.execution_record_path, &pending).unwrap();
    assert_eq!(
        validate_execution_record(&token).unwrap_err().code(),
        "undo_token_consumed"
    );
    validate_removal_target(&Git::default(), &token).unwrap();
}
