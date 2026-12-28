use super::*;
use serde_json::json;

fn commit(hex: &str) -> LogCommit {
    LogCommit {
        sha: hex.repeat(40),
        parents: vec![],
        subject: "<sample> 한글".into(),
        author: "A".into(),
        committer: "C".into(),
        authored_at: String::new(),
        committed_at: String::new(),
        date: "2026-01-01".into(),
        timestamp: 1,
    }
}

fn sample() -> (Checkout, Repository, Overview) {
    let checkout = Checkout {
        path: "private-folder".into(),
        git_dir: "private-admin".into(),
        family: "private-family".into(),
        instance: "private-instance".into(),
        member_id: "private-member".into(),
        identity: "private-grant".into(),
        name: "Example".into(),
        branch: "main".into(),
        main: true,
        scope: None,
    };
    let repo = Repository {
        id: 15,
        name: checkout.name.clone(),
        head: Some("a".repeat(40)),
        branch: Some(checkout.branch.clone()),
        identity: checkout.identity.clone(),
        available: true,
        reason: None,
    };
    let result = Overview {
        path: checkout.path.clone(),
        git_dir: checkout.git_dir.clone(),
        family: checkout.family.clone(),
        instance: checkout.instance.clone(),
        member_id: checkout.member_id.clone(),
        name: checkout.name.clone(),
        branch: repo.branch.clone(),
        head: repo.head.clone(),
        operation: None,
        staged: None,
        unstaged: None,
        untracked: None,
        conflicts: None,
        status_error: Some("private-status".into()),
        tracking: "remote".into(),
        upstream: Some("refs/remotes/origin/main".into()),
        upstream_tip: Some("b".repeat(40)),
        ref_updated_at: Some(99),
        ahead: Some(2),
        behind: Some(1),
        recent: vec![commit("a")],
        incoming: vec![commit("b")],
        comparison_error: None,
    };
    (checkout, repo, result)
}

#[test]
fn only_a_tab_and_workspace_revision_cross_inbound() {
    let mut raw = json!({"repo":15, "revision":3});
    let request: Request = serde_json::from_value(raw.clone()).unwrap();
    assert_eq!((request.repo, request.revision), (15, 3));
    for field in ["path", "sha", "branch", "status", "identity", "cursor"] {
        raw[field] = json!("other");
        assert!(serde_json::from_value::<Request>(raw.clone()).is_err());
        raw.as_object_mut().unwrap().remove(field);
    }
}

#[test]
fn display_evidence_does_not_disclose_a_grant_or_working_status() {
    let (checkout, repo, result) = sample();
    let data = serde_json::to_value(summarize(&checkout, &repo, result).unwrap()).unwrap();
    assert_eq!(data["repo"], 15);
    assert_eq!(data["refUpdatedAt"], 99);
    assert_eq!(data["ahead"], 2);
    assert_eq!(data["behind"], 1);
    assert_eq!(data["recent"][0]["subject"], "<sample> 한글");
    assert_eq!(data["incoming"][0]["sha"], "b".repeat(40));
    assert!(!data.to_string().contains("private-"));
    for key in [
        "staged",
        "unstaged",
        "untracked",
        "conflicts",
        "statusError",
        "operation",
    ] {
        assert!(data.get(key).is_none());
    }
}

#[test]
fn incomplete_comparison_has_no_counts_but_keeps_verified_local_rows() {
    let (checkout, repo, mut result) = sample();
    result.comparison_error = Some("private-unknown".into());
    result.ahead = None;
    result.behind = None;
    result.incoming.clear();
    let summary = summarize(&checkout, &repo, result).unwrap();
    assert_eq!((summary.ahead, summary.behind), (None, None));
    assert_eq!(summary.ref_updated_at, Some(99));
    assert_eq!(summary.recent.len(), 1);
    assert_eq!(
        summary.comparison_error.as_deref(),
        Some("Could not verify the local comparison.")
    );
}

#[test]
fn refuses_drift_partial_evidence_and_oversized_rows() {
    let cases: &[fn(&mut Overview)] = &[
        |r: &mut Overview| r.member_id.clear(),
        |r| r.instance.clear(),
        |r| r.family.clear(),
        |r| r.git_dir.clear(),
        |r| r.path.clear(),
        |r| r.branch = None,
        |r| r.head = None,
        |r| r.staged = Some(0),
        |r| r.ahead = None,
        |r| r.behind = Some(2),
        |r| r.upstream_tip = None,
        |r| r.recent.clear(),
        |r| r.recent.push(commit("b")),
        |r| r.incoming[0].sha = "b".repeat(8),
        |r| r.recent[0].subject = "a".repeat(512 * 1024),
    ];
    for change in cases {
        let (checkout, repo, mut result) = sample();
        change(&mut result);
        assert!(summarize(&checkout, &repo, result).is_err());
    }
}

#[cfg(unix)]
#[test]
fn extra_metadata_does_not_grant_a_redirect_or_indirect_head() {
    use std::fs;
    use std::os::unix::fs::symlink;
    let (mut checkout, repo, _) = sample();
    let folder = tempfile::tempdir().unwrap();
    checkout.path = folder.path().to_owned();
    checkout.git_dir = checkout.path.join("admin");
    let admin = &checkout.git_dir;
    fs::create_dir(admin).unwrap();
    let verify = || metadata::verify(&checkout, &repo);
    fs::write(admin.join("HEAD"), "ref: refs/heads/other\n").unwrap();
    assert!(verify().is_err());
    fs::write(admin.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    verify().unwrap();
    for name in [
        "sequencer/todo",
        "logs/refs/remotes/origin/main",
        "rebase-merge",
        "../.mailmap",
    ] {
        let link = admin.join(name);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(admin, &link).unwrap();
        assert!(verify().is_err());
        fs::remove_file(&link).unwrap();
        verify().unwrap();
    }
    fs::hard_link(admin.join("HEAD"), admin.join("sequencer/todo")).unwrap();
    assert!(verify().is_err());
}
