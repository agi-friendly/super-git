use super::*;

fn fresh() -> ReadRequest {
    ReadRequest {
        repo: 0,
        scope: "HEAD".into(),
        snapshot: None,
        offset: 0,
        mode: "page".into(),
    }
}

#[test]
fn reject_path_arguments_revision_expressions_and_unbound_navigation() {
    for key in [
        "path",
        "git_dir",
        "cursor",
        "selection",
        "arguments",
        "identity",
    ] {
        let mut raw = serde_json::to_value(fresh()).unwrap();
        raw[key] = "untrusted".into();
        assert!(serde_json::from_value::<ReadRequest>(raw).is_err());
    }
    let mut request = fresh();
    assert_eq!(request.checked_scope().unwrap().kind, "head");
    for name in [
        "HEAD~1",
        "--all",
        "tags/demo",
        "refs/stash",
        "refs/heads/bad\nref",
    ] {
        request.scope = name.into();
        assert!(request.checked_scope().is_err());
    }
    request.scope = "refs/heads/한글".into();
    assert_eq!(
        request.checked_scope().unwrap().name,
        Some(request.scope.clone())
    );
    request.scope = "ALL".into();
    assert_eq!(request.checked_scope().unwrap().kind, "all");
    request.offset = 100;
    assert!(request.checked_scope().is_err());
    request.snapshot = Some("F".repeat(64));
    assert!(request.checked_scope().is_err());
    request.snapshot = Some("e".repeat(64));
    assert!(request.checked_scope().is_ok());
    request.mode = "window".into();
    for offset in [0, 100, 199_900] {
        request.offset = offset;
        assert!(request.checked_scope().is_ok());
    }
    for offset in [1, 99, 101, 200_000, usize::MAX] {
        request.offset = offset;
        assert!(request.checked_scope().is_err());
    }
    request.mode = "oldest".into();
    assert!(request.checked_scope().is_err());
    request.offset = 0;
    assert!(request.checked_scope().is_ok());
    request.snapshot = None;
    assert!(request.checked_scope().is_err());
}

#[test]
fn jump_exposes_exact_frontier_and_root_witness_without_a_member_token() {
    let repo = Repository {
        id: 0,
        name: "Map".into(),
        branch: None,
        head: Some("a".repeat(40)),
        identity: "b".repeat(64),
        available: true,
        reason: None,
    };
    let mut request = fresh();
    request.offset = 100;
    request.mode = "window".into();
    request.snapshot = Some("c".repeat(64));
    let result = refs::RefPage {
        refs: vec![],
        snapshot: request.snapshot.clone().unwrap(),
        shallow: true,
        window: Some(refs::Window {
            offset: 100,
            total: 201,
            lanes: vec!["d".repeat(40)],
            member_id: "private".into(),
            shallow: true,
            next_sha: Some("e".repeat(40)),
            next_parents: Some(vec![]),
        }),
        commits: vec![],
        next: Some(200),
        next_sha: None,
        next_parents: None,
        selection_available: true,
    };
    let page = make_page(request, &repo, result).unwrap();
    let json = serde_json::to_string(&page).unwrap();
    assert!(!json.contains("private"));
    let decoded: Page = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.lanes, Some(vec!["d".repeat(40)]));
    assert_eq!(decoded.total, Some(201));
    assert_eq!(decoded.next_sha, Some("e".repeat(40)));
    assert_eq!(decoded.next_parents, Some(vec![]));
}
