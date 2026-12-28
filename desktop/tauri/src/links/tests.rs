use super::*;
use serde_json::json;

fn checkout(n: usize, family: usize) -> Checkout {
    Checkout {
        name: "Garden".into(),
        branch: "main".into(),
        main: n == family,
        family: format!("sha256:{family:064x}"),
        instance: format!("sha256:{family:064x}"),
        member_id: format!("sha256:{n:064x}"),
        identity: format!("{n:064x}"),
        path: format!("hidden-{n}").into(),
        git_dir: format!("hidden-{n}/.git").into(),
        scope: None,
    }
}

fn anchor(repo: usize) -> Anchor {
    Anchor {
        repo,
        identity: format!("{repo:064x}"),
        scope: "refs/tags/한글".into(),
        selection: "a".repeat(40),
        snapshot: "d".repeat(64),
        offset: 100,
        head: None,
        branch: None,
    }
}

fn row() -> Row {
    Row {
        ticket: "ticket".into(),
        row: 4,
    }
}

fn apply(state: &State, request: Request, selected: Option<(Anchor, &Checkout)>) -> State {
    let plan = state.plan(request, selected).unwrap();
    let outputs = plan.checks.iter().map(|c| c.test_output(None)).collect();
    let (_, next, jump) = state.publish(plan, outputs).unwrap();
    assert!(jump.is_none());
    next.unwrap()
}

fn marked() -> State {
    apply(
        &State::default(),
        Request::Mark {
            revision: 0,
            row: row(),
        },
        Some((anchor(1), &checkout(1, 1))),
    )
}

fn link() -> Request {
    Request::Link {
        revision: 1,
        row: row(),
        name: "  Work  ".into(),
    }
}

fn linked() -> State {
    apply(&marked(), link(), Some((anchor(2), &checkout(2, 2))))
}

#[test]
fn require_native_rows_and_recheck_both_ends_in_order() {
    let state = marked();
    assert!(state.groups.is_empty());
    assert!(state.plan(link(), None).is_err());
    assert!(state
        .plan(link(), Some((anchor(2), &checkout(3, 2))))
        .is_err());
    // A sibling viewing the same commit is not a second endpoint.
    assert!(state
        .plan(link(), Some((anchor(2), &checkout(2, 1))))
        .is_err());
    let plan = || {
        state
            .plan(link(), Some((anchor(2), &checkout(2, 2))))
            .unwrap()
    };
    assert_eq!(plan().checks.len(), 2);
    let p = plan();
    let swapped = p.checks.iter().rev().map(|c| c.test_output(None)).collect();
    assert!(state.publish(p, swapped).is_err());
    assert!(state.publish(plan(), vec![]).is_err());
    let p = plan();
    let outputs = p.checks.iter().map(|c| c.test_output(None)).collect();
    let cleared = apply(&state, Request::Clear { revision: 1 }, None);
    assert!(cleared.publish(p, outputs).is_err());
    assert!(state.pending.is_some());
}

#[test]
fn same_sha_different_family_roundtrip_and_bidirectional_membership() {
    let saved = serde_json::to_string(&linked()).unwrap();
    assert!(!saved.contains("hidden-"));
    let state: State = serde_json::from_str(&saved).unwrap();
    assert!(state.pending.is_none());
    for (repo, family, matches) in [
        (1, 1, [true, false]),
        (2, 2, [false, true]),
        (3, 1, [true, false]),
        (4, 4, [false, false]),
    ] {
        let plan = state
            .plan(
                Request::List { row: Some(row()) },
                Some((anchor(repo), &checkout(repo, family))),
            )
            .unwrap();
        let (reply, next, jump) = state.publish(plan, vec![]).unwrap();
        assert!(next.is_none() && jump.is_none());
        assert_eq!(reply.groups[0].name, "Work");
        assert!(reply.groups[0]
            .members
            .iter()
            .map(|m| m.current)
            .eq(matches));
        assert_eq!(reply.groups[0].members[0].here, repo == 1);
        let text = serde_json::to_string(&reply).unwrap();
        for private in ["sha256:", "binding", "family", "hidden-"] {
            assert!(!text.contains(private));
        }
    }
}

#[test]
fn no_replacement_or_implicit_sibling_jump() {
    let state = linked();
    let group = &state.groups[0];
    let plan = state
        .plan(
            Request::Open {
                revision: 2,
                group: group.id.clone(),
                member: group.members[0].id.clone(),
            },
            None,
        )
        .unwrap();
    let c = &plan.checks[0];
    assert!(c.accepts(&checkout(1, 1)).is_ok());
    assert!(c.accepts(&checkout(3, 1)).is_err());
    for change in [
        "path",
        "git_dir",
        "family",
        "member_id",
        "instance",
        "identity",
    ] {
        let mut modified = serde_json::to_value(checkout(1, 1)).unwrap();
        modified[change] = json!("replacement");
        assert!(c
            .accepts(&serde_json::from_value(modified).unwrap())
            .is_err());
    }
    let verified = c.test_output(Some(211));
    let (_, next, jump) = state.publish(plan, vec![verified]).unwrap();
    assert!(next.is_none());
    let jump = jump.unwrap();
    assert_eq!(jump.repo, 1);
    assert_eq!(jump.reading.offset, 211);
    assert_eq!(jump.reading.scope, anchor(1).scope);
    assert_eq!(jump.reading.sha, anchor(1).selection);
}

#[test]
fn explicit_repoint_add_rename_and_unlink_are_local_edits() {
    let state = linked();
    let id = state.groups[0].id.clone();
    let repoint = || Request::Repoint {
        revision: 2,
        group: id.clone(),
        row: row(),
    };
    assert!(state
        .plan(repoint(), Some((anchor(3), &checkout(3, 3))))
        .is_err());
    let moved = apply(&state, repoint(), Some((anchor(3), &checkout(3, 1))));
    assert_eq!(moved.groups[0].members[0].id, state.groups[0].members[0].id);
    assert_eq!(moved.groups[0].members[0].repo, 3);
    let add = || Request::Add {
        revision: 3,
        group: id.clone(),
        row: row(),
    };
    assert!(moved
        .plan(add(), Some((anchor(1), &checkout(1, 1))))
        .is_err());
    let many = apply(&moved, add(), Some((anchor(4), &checkout(4, 4))));
    let rename = |name: &str| Request::Rename {
        revision: 4,
        group: id.clone(),
        name: name.to_owned(),
    };
    assert!(many.plan(rename("one\ntwo"), None).is_err());
    let named = apply(&many, rename("별빛"), None);
    assert_eq!(named.groups[0].name, "별빛");
    assert!(named.plan(rename("stale"), None).is_err());
    let remove = |n: usize| Request::Remove {
        revision: n as u64 + 5,
        group: id.clone(),
        member: named.groups[0].members[n].id.clone(),
    };
    let pair = apply(&named, remove(0), None);
    assert_eq!(pair.groups[0].members.len(), 2);
    let empty = apply(&pair, remove(1), None);
    assert!(empty.groups.is_empty());
    assert_eq!(named.groups[0].members.len(), 3);
}

#[test]
fn reject_forged_coordinates_or_damaged_store() {
    for value in [
        json!({"kind":"mark","row":{"ticket":"a","row":0,"sha":"HEAD"},"revision":0}),
        json!({"kind":"link","name":"a","row":{"ticket":"a","row":1},"revision":0,"path":"x"}),
        json!({"kind":"open","group":"a","member":"b","revision":0,"scope":"HEAD"}),
    ] {
        assert!(serde_json::from_value::<Request>(value).is_err());
    }
    let mut corrupt = linked();
    corrupt.groups[0].members[0].sha = "a".repeat(39);
    assert!(corrupt.validate().is_err());
    let mut duplicate = linked();
    duplicate.groups.push(duplicate.groups[0].clone());
    assert!(duplicate.validate().is_err());
}
