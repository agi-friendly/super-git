use std::fs;
use std::process::Command;

use super::*;
use crate::git::local_commit::{
    execute, hash, preview, reconcile, CommitInput, CommitScope, Receipt,
};

mod incoming;
mod path_list;

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(path)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_AUTHOR_DATE", "1735689600 +0900")
        .env("GIT_COMMITTER_DATE", "1735693200 +0900")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn request(path: &Path) -> HistoryRequest {
    let page = read_log(LogRequest {
        path: path.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    HistoryRequest {
        path: page.path,
        family: page.family,
        instance: page.instance,
        git_dir: page.git_dir,
        sha: page.head.unwrap(),
        proof: None,
    }
}

fn setup() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    git(path, &["init", "-q", "-b", "main"]);
    git(path, &["config", "user.name", "Example"]);
    git(path, &["config", "user.email", "example@example.invalid"]);
    fs::write(path.join("guide"), "Initial guide\n").unwrap();
    git(path, &["add", "guide"]);
    git(path, &["commit", "-qm", "First guide\n\n소개"]);
    temp
}

#[test]
fn root_and_empty_commits_report_full_metadata_and_only_committed_bytes() {
    let temp = setup();
    let path = temp.path();
    let root = request(path);
    git(path, &["commit", "--allow-empty", "-qm", "Empty"]);
    git(path, &["config", "diff.external", "false"]);
    git(path, &["config", "diff.example.textconv", "false"]);
    fs::create_dir_all(root.git_dir.join("info")).unwrap();
    fs::write(root.git_dir.join("info/attributes"), "guide diff=example\n").unwrap();
    fs::write(path.join("guide"), "staged local version").unwrap();
    git(path, &["add", "guide"]);
    fs::write(path.join("guide"), "working local version").unwrap();
    let index = fs::read(root.git_dir.join("index")).unwrap();
    let result = inspect(root.clone()).unwrap();
    assert!(!result.verified);
    assert_eq!(result.sha, root.sha);
    assert_eq!(result.author, "Example");
    assert_eq!(result.date, "2025-01-01T09:00:00+09:00");
    assert_eq!(result.subject, "First guide");
    assert_eq!(result.message, "First guide\n\n소개\n");
    assert!(result.parents.is_empty());
    assert_eq!(result.files.len(), 1);
    assert_eq!(result.files[0].path, "guide");
    assert_eq!(result.files[0].status, "A");
    assert!(result.patch.contains("+Initial guide"));
    assert!(!result.patch.contains("local version"));
    let empty = inspect(request(path)).unwrap();
    assert!(empty.files.is_empty() && empty.patch.is_empty());
    assert_eq!(empty.parents, [root.sha]);
    assert_eq!(fs::read(root.git_dir.join("index")).unwrap(), index);
    assert_eq!(
        fs::read(path.join("guide")).unwrap(),
        b"working local version"
    );
}

#[test]
fn unrelated_object_cannot_be_inspected_via_a_grafted_ancestor() {
    let temp = setup();
    let path = temp.path();
    let mut row = request(path);
    let head = row.sha;
    row.sha = git(path, &["commit-tree", "HEAD^{tree}", "-m", "Unrelated"]);
    assert!(inspect(row.clone()).is_err());
    git(path, &["config", "advice.graftFileDeprecated", "false"]);
    fs::create_dir_all(row.git_dir.join("info")).unwrap();
    fs::write(
        row.git_dir.join("info/grafts"),
        format!("{head} {}\n", row.sha),
    )
    .unwrap();
    git(path, &["merge-base", "--is-ancestor", &row.sha, &head]);
    assert!(inspect(row).is_err());
}

#[test]
fn merge_uses_first_parent_and_nul_delimited_names() {
    let temp = setup();
    let path = temp.path();
    let name = "크루즈\t1\nroute.txt";
    git(path, &["switch", "-qc", "side"]);
    fs::write(path.join(name), "Side route\n").unwrap();
    git(path, &["add", "."]);
    git(path, &["commit", "-qm", "Side route"]);
    let side = request(path).sha;
    git(path, &["switch", "-q", "main"]);
    fs::write(path.join("guide"), "Only main\n").unwrap();
    git(path, &["commit", "-qam", "Other change"]);
    let main = request(path).sha;
    git(path, &["merge", "-q", "--no-ff", "side", "-m", "Merge"]);
    let result = inspect(request(path)).unwrap();
    assert_eq!(result.parents, [main, side]);
    assert_eq!(result.files.len(), 1);
    assert_eq!(result.files[0].path, name);
    assert!(result.patch.contains("+Side route"));
    assert!(!result.patch.contains("Only main"));
}

fn work_receipt(path: &Path) -> (HistoryRequest, ReconcileInput, Receipt, String) {
    let mut target = request(path);
    let work_id = "735ca080-5936-437c-ada9-8a750204cb18";
    fs::write(path.join("guide"), "New route\n").unwrap();
    git(path, &["add", "guide"]);
    let input = CommitInput {
        path: target.path.clone(),
        git_dir: target.git_dir.clone(),
        instance: target.instance.clone(),
        member_id: crate::git::log::worktree_generation(&target.path, &target.git_dir).unwrap(),
        family: target.family.clone(),
        work_id: Some(work_id.into()),
        head: target.sha.clone(),
        branch: "main".into(),
        message: "Record the route".into(),
        selected: vec!["guide".into()],
        scope: CommitScope::Selected,
    };
    let plan = preview(&input).unwrap();
    let receipt = execute(&input, &plan.plan_id, true).unwrap();
    let recovery = ReconcileInput {
        path: input.path,
        git_dir: input.git_dir,
        instance: target.instance.clone(),
        family: input.family,
        work_id: input.work_id,
        head: input.head,
        branch: input.branch,
        plan_id: plan.plan_id,
    };
    target.sha = receipt.commit.clone();
    target.proof = Some(WorkProof {
        work_id: work_id.into(),
        plan_id: receipt.plan_id.clone(),
        parent: receipt.parent.clone(),
        tree: receipt.tree.clone(),
        branch: receipt.branch.clone(),
    });
    (target, recovery, receipt, input.member_id)
}

#[test]
fn member_history_requires_the_exact_generation_and_a_current_binding() {
    let temp = setup();
    let (target, recovery, receipt, member) = work_receipt(temp.path());
    let dir = target.git_dir.join("super-git-commits");
    let record = dir.join(format!("{}.json", receipt.plan_id));
    let binding = dir.join(format!("{}.binding", receipt.plan_id));
    let bytes = fs::read(&record).unwrap();
    let index = fs::read(target.git_dir.join("index")).unwrap();
    let log = fs::read(target.git_dir.join("logs/HEAD")).unwrap();

    assert!(changed_paths(target.clone()).is_err());
    let result = inspect_member(target.clone(), &member).unwrap();
    assert!(result.verified);
    assert_eq!(result.sha, receipt.commit);
    assert!(inspect_member(target.clone(), "").is_err());
    assert!(inspect_member(target.clone(), "replaced").is_err());
    let mut unbound = target.clone();
    unbound.proof = None;
    assert!(inspect_member(unbound, &member).is_err());

    let mut changed = serde_json::from_slice::<Receipt>(&bytes).unwrap();
    changed.tree.clone_from(&receipt.parent);
    fs::write(&record, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(inspect_member(target.clone(), &member).is_err());
    fs::write(&record, &bytes).unwrap();
    assert!(inspect_member(target.clone(), &member).unwrap().verified);

    // A legacy record is still valid on its original route but cannot
    // prove which generation of the checkout produced a native attempt.
    let legacy = serde_json::to_vec(&(
        "super-git.work-commit-binding.v1",
        &target.path,
        &target.git_dir,
        &target.family,
        &target.instance,
        recovery.work_id.as_deref().unwrap(),
        &receipt,
    ))
    .unwrap();
    fs::write(&binding, hash(&legacy)).unwrap();
    assert!(inspect(target.clone()).unwrap().verified);
    assert!(inspect_member(target.clone(), &member).is_err());
    assert_eq!(fs::read(record).unwrap(), bytes);
    assert_eq!(fs::read(target.git_dir.join("index")).unwrap(), index);
    assert_eq!(fs::read(target.git_dir.join("logs/HEAD")).unwrap(), log);
}

#[test]
fn an_advanced_branch_allows_verified_history_but_never_reconciliation() {
    let temp = setup();
    let path = temp.path();
    let (mut target, recovery, receipt, member) = work_receipt(path);
    assert_eq!(reconcile(&recovery).unwrap(), receipt);
    git(path, &["commit", "--allow-empty", "-qm", "Later work"]);
    assert!(reconcile(&recovery).is_err());
    let mut ordinary = target.clone();
    ordinary.proof = None;
    assert!(!inspect(ordinary).unwrap().verified);
    assert!(inspect_member(target.clone(), &member).unwrap().verified);
    let result = inspect(target.clone()).unwrap();
    assert!(result.verified);
    assert_eq!(result.tree, receipt.tree);
    let mut bad = target.clone();
    bad.proof.as_mut().unwrap().tree = receipt.parent.clone();
    assert!(inspect(bad).is_err());
    let mut bad = target.clone();
    bad.proof.as_mut().unwrap().work_id = "433155fb-8a00-4ced-b6d7-7341fe354ee0".into();
    assert!(inspect(bad).is_err());

    // The object and receipt still exist after the ref moves away. There
    // must be no replacement lookup by title or time.
    git(path, &["update-ref", "HEAD", &receipt.parent]);
    assert!(inspect_member(target.clone(), &member).is_err());
    assert!(inspect(target.clone()).is_err());
    target.proof = None;
    assert!(inspect(target).is_err());
}

#[test]
fn invalid_objects_and_incomplete_proofs_never_downgrade_to_ordinary_history() {
    let temp = setup();
    let path = temp.path();
    let original = request(path);
    git(path, &["tag", "-a", "release", "-m", "Tag"]);
    for sha in [
        original.sha[..10].into(),
        "--help".into(),
        "e".repeat(40),
        git(path, &["rev-parse", "release"]),
        git(path, &["rev-parse", "HEAD:guide"]),
    ] {
        assert!(inspect(HistoryRequest {
            sha,
            ..original.clone()
        })
        .is_err());
    }
    let mut wire = serde_json::json!({
        "path": original.path, "git_dir": original.git_dir, "family": original.family,
        "instance": original.instance, "sha": original.sha,
    });
    assert!(serde_json::from_value::<HistoryRequest>(wire.clone()).is_ok());
    for proof in [
        serde_json::Value::Null,
        serde_json::json!({"work_id": "invalid"}),
    ] {
        wire["proof"] = proof;
        assert!(serde_json::from_value::<HistoryRequest>(wire.clone()).is_err());
    }
    assert!(inspect(HistoryRequest {
        instance: "other".into(),
        ..original
    })
    .is_err());
}

#[test]
fn oversized_patch_returns_an_error_instead_of_truncating_the_review() {
    let temp = setup();
    let path = temp.path();
    fs::write(path.join("guide"), vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
    git(path, &["commit", "-qam", "Large file"]);
    assert!(inspect(request(path))
        .unwrap_err()
        .to_string()
        .contains("1 MiB"));
}

fn displayed(path: &Path, name: Option<&str>, sha: &str) -> crate::git::log::refs::RefRequest {
    use crate::git::log::refs::{read, RefRequest, Scope};
    let saved = request(path);
    let mut query = RefRequest {
        path: saved.path,
        git_dir: saved.git_dir,
        family: saved.family,
        instance: saved.instance,
        head: Some(saved.sha),
        branch: Some("main".to_owned()),
        scope: Scope {
            kind: if name.is_some() { "ref" } else { "all" }.into(),
            name: name.map(str::to_owned),
            snapshot: None,
        },
        offset: 0,
        selection: Some(sha.to_owned()),
    };
    query.scope.snapshot = Some(read(query.clone()).unwrap().snapshot);
    query
}

#[test]
fn ref_details_follow_only_the_displayed_tag_or_combined_snapshot() {
    let temp = setup();
    let path = temp.path();
    let head = request(path);
    git(path, &["switch", "-qc", "release"]);
    fs::write(path.join("guide"), "Tagged edit\n").unwrap();
    git(path, &["commit", "-qam", "Printed edition"]);
    let sha = git(path, &["rev-parse", "HEAD"]);
    git(path, &["tag", "-a", "release", "-m", "Edition"]);
    git(path, &["switch", "-q", "main"]);
    git(path, &["update-ref", "refs/heads/release", &head.sha]);

    let tag = displayed(path, Some("refs/tags/release"), &sha);
    let combined = displayed(path, None, &sha);
    let result = ref_detail::inspect(tag.clone()).unwrap();
    assert_eq!(result.sha, sha);
    assert!(!result.verified);
    assert!(result.patch.contains("+Tagged edit"));
    assert_eq!(ref_detail::inspect(combined.clone()).unwrap().sha, sha);
    assert!(ref_detail::inspect(displayed(path, Some("refs/heads/release"), &sha)).is_err());
    assert!(inspect(HistoryRequest { sha, ..head }).is_err());
    for mut invalid in [tag.clone(), combined.clone()] {
        invalid.scope.snapshot = None;
        assert!(ref_detail::inspect(invalid).is_err());
    }
    git(path, &["tag", "-d", "release"]);
    assert!(ref_detail::inspect(tag).is_err());
    assert!(ref_detail::inspect(combined).is_err());
}

#[test]
fn ref_details_require_the_actual_page_even_if_the_commit_is_reachable() {
    let temp = setup();
    let path = temp.path();
    let root = request(path).sha;
    let mut tip = root.clone();
    for _ in 0..100 {
        tip = git(
            path,
            &["commit-tree", "HEAD^{tree}", "-p", &tip, "-m", "Next"],
        );
    }
    git(path, &["update-ref", "refs/remotes/origin/other", &tip]);
    let mut page = displayed(path, Some("refs/remotes/origin/other"), &root);
    assert!(ref_detail::inspect(page.clone()).is_err());
    assert!(ref_detail::changed_paths(page.clone()).is_err());
    page.offset = 100;
    assert_eq!(ref_detail::inspect(page.clone()).unwrap().sha, root);
    assert_eq!(ref_detail::changed_paths(page.clone()).unwrap().sha, root);
    page.selection = Some(tip);
    assert!(ref_detail::inspect(page.clone()).is_err());
    assert!(ref_detail::changed_paths(page.clone()).is_err());
    page.selection = None;
    assert!(ref_detail::inspect(page).is_err());
}
