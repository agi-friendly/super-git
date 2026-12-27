use std::fs;
use std::process::Command;

use super::*;
use LocateState::*;

fn git(tree: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(tree)
        .args([
            "-c",
            "user.name=Example",
            "-c",
            "user.email=demo@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_AUTHOR_DATE", "1735689600 +0000")
        .env("GIT_COMMITTER_DATE", "1735689600 +0000")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn record(tree: &Path) -> LocateRequest {
    let page = read_log(LogRequest {
        path: tree.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    LocateRequest {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        sha: page.head.unwrap(),
    }
}

fn create(tree: &Path) -> LocateRequest {
    fs::create_dir_all(tree).unwrap();
    git(tree, &["init", "-q", "-b", "main"]);
    fs::write(tree.join("guide"), "base").unwrap();
    git(tree, &["add", "guide"]);
    git(tree, &["commit", "-qm", "첫 번째 경로"]);
    record(tree)
}

#[test]
fn linked_roots_share_instance_but_use_their_own_head_and_git_directory() {
    let temp = tempfile::tempdir().unwrap();
    let first = create(&temp.path().join("main"));
    let linked = temp.path().join("other checkout");
    git(
        &first.path,
        &["worktree", "add", "-qb", "other", linked.to_str().unwrap()],
    );
    git(
        &linked,
        &["commit", "--allow-empty", "-qm", "Other version"],
    );
    let second = record(&linked);
    assert_eq!(first.family, second.family);
    assert_eq!(first.instance, second.instance);
    assert_eq!(first.instance, record(&first.path).instance);
    assert_ne!(first.git_dir, second.git_dir);

    fs::write(linked.join("guide"), "staged").unwrap();
    git(&linked, &["add", "guide"]);
    fs::write(linked.join("guide"), "working").unwrap();
    let before = fs::read(second.git_dir.join("index")).unwrap();
    let result = locate(LocateRequest {
        sha: first.sha.clone(),
        ..second.clone()
    })
    .unwrap();
    assert_eq!(result.state, Available);
    assert_eq!(result.subject.as_deref(), Some("첫 번째 경로"));
    assert_eq!(result.branch.as_deref(), Some("other"));
    assert_eq!(result.head.as_ref(), Some(&second.sha));
    let outside = locate(LocateRequest {
        sha: second.sha.clone(),
        ..first.clone()
    })
    .unwrap();
    assert_eq!(outside.state, OutsideHistory);
    assert!(outside.subject.is_none());
    assert_eq!(
        locate(LocateRequest {
            git_dir: first.git_dir,
            ..second.clone()
        })
        .unwrap()
        .state,
        IdentityChanged
    );
    assert_eq!(fs::read(second.git_dir.join("index")).unwrap(), before);
    assert_eq!(fs::read(linked.join("guide")).unwrap(), b"working");
    assert_eq!(git(&linked, &["rev-parse", "HEAD"]), second.sha);
}

#[test]
fn reused_path_is_rejected_even_if_the_new_clone_has_an_identical_commit() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("guide");
    let original = create(&repo);
    fs::rename(&repo, temp.path().join("retired")).unwrap();
    assert_eq!(locate(original.clone()).unwrap().state, MissingCheckout);
    let replacement = create(&repo);
    assert_eq!(replacement.sha, original.sha);
    assert_eq!(replacement.family, original.family);
    assert_ne!(replacement.instance, original.instance);
    assert_eq!(locate(original).unwrap().state, IdentityChanged);
    assert_eq!(locate(replacement).unwrap().state, Available);
}

#[test]
fn loss_of_nested_repository_never_selects_its_parent() {
    let temp = tempfile::tempdir().unwrap();
    let parent = create(temp.path());
    let child = create(&parent.path.join("nested"));
    assert_eq!(child.sha, parent.sha);
    fs::rename(&child.git_dir, parent.path.join("moved-metadata")).unwrap();
    assert_eq!(locate(child).unwrap().state, IdentityChanged);
}

#[test]
fn only_full_native_commit_ids_are_accepted_and_replacements_are_ignored() {
    let temp = tempfile::tempdir().unwrap();
    let request = create(temp.path());
    git(&request.path, &["tag", "-a", "release", "-m", "tag"]);
    for sha in [
        "--help".into(),
        "release".into(),
        "HEAD".into(),
        request.sha[..12].into(),
        git(&request.path, &["rev-parse", "release"]),
        git(&request.path, &["rev-parse", "HEAD:guide"]),
        git(&request.path, &["rev-parse", "HEAD^{tree}"]),
        "a".repeat(64),
    ] {
        assert_eq!(
            locate(LocateRequest {
                sha,
                ..request.clone()
            })
            .unwrap()
            .state,
            InvalidId
        );
    }
    assert_eq!(
        locate(LocateRequest {
            sha: "a".repeat(40),
            ..request.clone()
        })
        .unwrap()
        .state,
        MissingCommit
    );
    let alternate = git(
        &request.path,
        &["commit-tree", "HEAD^{tree}", "-m", "Replacement"],
    );
    git(&request.path, &["replace", &request.sha, &alternate]);
    assert_eq!(
        locate(request).unwrap().subject.as_deref(),
        Some("첫 번째 경로")
    );
}

#[test]
fn sha256_prefix_is_not_a_full_sha1_id_and_unborn_head_has_no_history() {
    let temp = tempfile::tempdir().unwrap();
    git(
        temp.path(),
        &["init", "-q", "-b", "main", "--object-format=sha256"],
    );
    git(temp.path(), &["commit", "--allow-empty", "-qm", "Initial"]);
    let request = record(temp.path());
    assert_eq!(request.sha.len(), 64);
    assert_eq!(locate(request.clone()).unwrap().state, Available);
    assert_eq!(
        locate(LocateRequest {
            sha: request.sha[..40].into(),
            ..request.clone()
        })
        .unwrap()
        .state,
        InvalidId
    );
    git(temp.path(), &["switch", "--orphan", "unborn"]);
    assert_eq!(locate(request).unwrap().state, OutsideHistory);
}

#[test]
fn linked_lookup_rejects_a_graft_outside_the_selected_commit() {
    let temp = tempfile::tempdir().unwrap();
    let main = create(&temp.path().join("main"));
    let linked = temp.path().join("review");
    git(
        &main.path,
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    let selected = git(
        &linked,
        &["commit-tree", "HEAD^{tree}", "-m", "Unrelated root"],
    );
    let mut request = record(&linked);
    request.sha = selected.clone();
    assert_eq!(locate(request.clone()).unwrap().state, OutsideHistory);

    // The selected object's real parents are intact. Only a different
    // commit makes this unrelated root appear to be an ancestor.
    git(&linked, &["config", "advice.graftFileDeprecated", "false"]);
    fs::create_dir_all(main.git_dir.join("info")).unwrap();
    fs::write(
        main.git_dir.join("info/grafts"),
        format!("{} {selected}\n", main.sha),
    )
    .unwrap();
    git(&linked, &["merge-base", "--is-ancestor", &selected, "HEAD"]);
    let index = fs::read(request.git_dir.join("index")).unwrap();
    assert!(locate(request.clone()).is_err());
    assert!(locate_ref(
        request.clone(),
        Scope {
            kind: "all".into(),
            name: None,
            snapshot: None,
        }
    )
    .is_err());
    assert_eq!(fs::read(request.git_dir.join("index")).unwrap(), index);
    assert_eq!(git(&linked, &["rev-parse", "HEAD"]), main.sha);
}

#[test]
fn lookup_never_publishes_a_truncated_or_oversized_subject() {
    let temp = tempfile::tempdir().unwrap();
    let mut request = create(temp.path());
    let message = request.git_dir.join("message");
    // The record includes the full ID, one NUL and a trailing newline.
    let limit = 8 * 1024 * 1024 - request.sha.len() - 2;
    for length in [limit, limit + 1] {
        fs::write(&message, vec![b'x'; length]).unwrap();
        git(
            &request.path,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-F",
                message.to_str().unwrap(),
            ],
        );
        request.sha = git(&request.path, &["rev-parse", "HEAD"]);
        let result = locate(request.clone());
        if length == limit {
            assert_eq!(result.unwrap().subject.unwrap().len(), limit);
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
fn final_check_discards_results_if_branch_or_tip_moves() {
    let temp = tempfile::tempdir().unwrap();
    let original = create(temp.path());
    let result = locate(original.clone()).unwrap();
    git(temp.path(), &["switch", "-qc", "same-tip"]);
    assert!(recheck(&original, None, result).is_err());
    let result = locate(original.clone()).unwrap();
    git(temp.path(), &["commit", "--allow-empty", "-qm", "Advance"]);
    assert!(recheck(&original, None, result).is_err());
}

#[test]
fn unchanged_tip_cannot_reuse_a_lookup_across_depth_or_graft_changes() {
    let temp = tempfile::tempdir().unwrap();
    let request = create(temp.path());
    git(temp.path(), &["commit", "--allow-empty", "-qm", "Advance"]);
    let result = locate(request.clone()).unwrap();
    assert_eq!(result.state, Available);
    let head = result.head.as_ref().unwrap();
    fs::write(request.git_dir.join("shallow"), format!("{head}\n")).unwrap();
    assert!(recheck(&request, None, result).is_err());

    let boundary = refs::graph_boundary(&Git::default(), &request.path).unwrap();
    let result = locate(request.clone()).unwrap();
    assert_eq!(result.state, OutsideHistory);
    fs::create_dir_all(request.git_dir.join("info")).unwrap();
    fs::write(request.git_dir.join("info/grafts"), "").unwrap();
    assert!(recheck(&request, boundary, result).is_err());
}

#[test]
fn saved_ref_resolves_only_against_its_current_ancestry() {
    let temp = tempfile::tempdir().unwrap();
    let base = create(temp.path());
    let repo = &base.path;
    git(repo, &["switch", "-qc", "side"]);
    git(
        repo,
        &["commit", "-q", "--allow-empty", "-m", "Side version"],
    );
    let saved = record(repo);
    git(repo, &["switch", "-q", "main"]);
    git(repo, &["commit", "-q", "--allow-empty", "-m", "Only main"]);
    let current = record(repo);
    let mut scope = Scope {
        kind: "ref".into(),
        name: Some("refs/heads/side".into()),
        snapshot: None,
    };
    assert_eq!(locate(saved.clone()).unwrap().state, OutsideHistory);
    let found = locate_ref(saved.clone(), scope.clone()).unwrap();
    assert_eq!(found.state, Available);
    assert_eq!(found.subject.as_deref(), Some("Side version"));
    assert_eq!(found.head.as_ref(), Some(&current.sha));
    assert_eq!(found.branch.as_deref(), Some("main"));
    let excluded = locate_ref(current, scope.clone()).unwrap();
    assert_eq!(excluded.state, OutsideHistory);
    assert!(excluded.subject.is_none());
    let mut stale = saved.clone();
    stale.instance = "other".into();
    assert_eq!(
        locate_ref(stale, scope.clone()).unwrap().state,
        IdentityChanged
    );

    // The old commit still exists in the object database after both moves.
    git(repo, &["update-ref", "refs/heads/side", &base.sha]);
    assert_eq!(
        locate_ref(saved.clone(), scope.clone()).unwrap().state,
        OutsideHistory
    );
    git(repo, &["update-ref", "-d", "refs/heads/side"]);
    assert!(locate_ref(saved.clone(), scope.clone()).is_err());
    scope.snapshot = Some("old".into());
    assert!(locate_ref(saved, scope).is_err());
}

#[test]
fn combined_link_can_resolve_a_tagged_commit_from_an_unborn_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let saved = create(temp.path());
    let repo = &saved.path;
    git(repo, &["tag", "-a", "saved", "-m", "Saved"]);
    git(repo, &["switch", "--orphan", "new"]);
    git(repo, &["update-ref", "-d", "refs/heads/main"]);
    let scope = Scope {
        kind: "all".into(),
        name: None,
        snapshot: None,
    };
    let result = locate_ref(saved.clone(), scope.clone()).unwrap();
    assert_eq!(result.state, Available);
    assert_eq!(result.head, None);
    assert_eq!(result.branch.as_deref(), Some("new"));
    assert_eq!(locate(saved.clone()).unwrap().state, OutsideHistory);
    let mut missing = saved;
    missing.sha = "a".repeat(40);
    assert_eq!(locate_ref(missing, scope).unwrap().state, MissingCommit);
}
