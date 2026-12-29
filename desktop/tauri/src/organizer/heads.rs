use super::*;
use serde_json::json;

fn repository() -> Repository {
    Repository {
        id: 0,
        name: "Garden".into(),
        branch: Some("작업/topic".into()),
        head: Some("a".repeat(40)),
        identity: "b".repeat(64),
        available: true,
        reason: None,
    }
}

#[test]
fn only_one_available_member_with_the_exact_grant_can_supply_the_tip() {
    let expected = repository();
    assert!(Check::catalog(&expected, &[]).is_err());
    assert!(Check::catalog(&expected, &[repository(), repository()]).is_err());
    for wrong in [
        Repository {
            id: 1,
            ..repository()
        },
        Repository {
            identity: "c".repeat(64),
            ..repository()
        },
        Repository {
            available: false,
            ..repository()
        },
    ] {
        assert!(Check::catalog(&expected, &[wrong]).is_err());
    }
}

#[test]
fn full_tip_detached_and_unborn_are_distinct_observations() {
    let mut row = repository();
    for width in [40, 64] {
        row.head = Some("a".repeat(width));
        row.branch = Some("작업/topic".into());
        let attached = Check::catalog(&repository(), std::slice::from_ref(&row)).unwrap();
        assert_eq!(attached.head.is_some(), crate::STANDARD_ORGANIZER);
        if let Some(head) = attached.head {
            assert_eq!(head.sha, row.head);
            assert_eq!(head.branch, row.branch);
        }
        row.branch = None;
        let detached = Check::catalog(&repository(), std::slice::from_ref(&row)).unwrap();
        assert_eq!(detached.label, "Detached · aaaaaaaaaa");
        assert_eq!(detached.head.is_some(), crate::STANDARD_ORGANIZER);
        if let Some(head) = detached.head {
            assert_eq!(head.sha, row.head);
            assert_eq!(head.branch, None);
        }
    }
    row.head = None;
    row.branch = Some("new".into());
    let unborn = Check::catalog(&repository(), &[row]).unwrap();
    assert_eq!(unborn.head.is_some(), crate::STANDARD_ORGANIZER);
    if let Some(head) = unborn.head {
        assert_eq!(head.sha, None);
        assert_eq!(head.branch.as_deref(), Some("new"));
    }
}

#[test]
fn malformed_observations_never_supply_a_tip() {
    let mut row = repository();
    let absent = |row: &Repository| {
        let result = Check::catalog(&repository(), std::slice::from_ref(row));
        assert!(result.ok().and_then(|check| check.head).is_none());
    };
    for sha in [
        "a".repeat(10),
        "a".repeat(41),
        "0".repeat(40),
        "0".repeat(64),
        "A".repeat(40),
        "g".repeat(64),
    ] {
        row.head = Some(sha);
        absent(&row);
    }
    row.head = None;
    for branch in [None, Some(String::new()), Some("branch\nname".into())] {
        row.branch = branch;
        absent(&row);
    }
}

#[test]
fn tips_are_transient_and_never_become_grants_or_secondary_tab_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("organizer")
        .join("v1")
        .join("practice-v1");
    std::fs::create_dir_all(&root).unwrap();
    let profile = root.join("profile");
    let manager = Organizer::open(&profile, true, false).unwrap();
    let path = root.join("repos").join("Garden");
    let member = Checkout {
        name: "Garden".into(),
        branch: "main".into(),
        main: true,
        git_dir: path.join(".git"),
        path,
        family: format!("sha256:{}", "c".repeat(64)),
        instance: format!("sha256:{}", "d".repeat(64)),
        member_id: format!("sha256:{}", "e".repeat(64)),
        identity: repository().identity,
        scope: None,
    };
    let mut state = manager.lock().unwrap();
    state.model.register(0, vec![member.clone()]).unwrap();
    state.model.apply(1, Action::Open { repo: 0 }).unwrap();
    assert!(state.snapshot().entries[0].checked_head.is_none());
    let check = || Check::catalog(&repository(), &[repository()]);
    state.checks.insert(0, check());
    let snap = state.snapshot();
    let wire = serde_json::to_value(&snap.entries[0]).unwrap();
    assert_eq!(wire["branch"], "작업/topic");
    assert!(wire.get("checked_head").is_none());
    if crate::STANDARD_ORGANIZER {
        assert_eq!(
            wire["checkedHead"],
            json!({"sha":"a".repeat(40),"branch":"작업/topic"})
        );
    } else {
        assert!(wire.get("checkedHead").is_none());
    }
    assert!(Organizer::tabs(&snap)[0].head.is_none());
    state.model.apply(2, Action::Star { repo: 0 }).unwrap();
    let data = std::fs::read_to_string(profile.join("workspace.json")).unwrap();
    assert!(!data.contains(&"a".repeat(40)));
    assert!(!data.contains("checkedHead"));
    state.checks.insert(0, Err(UNAVAILABLE.into()));
    state.discard_heads();
    let failed = state.snapshot();
    assert!(!failed.entries[0].available);
    assert!(failed.entries[0].checked_head.is_none());
    state.checks.insert(0, check());
    state.model.register(3, vec![member]).unwrap();
    state.checks.insert(0, Ok(Check::registered("main".into())));
    assert!(state.snapshot().entries[0].checked_head.is_none());
    state.checks.insert(0, check());
    drop(state);
    assert!(manager.grant(0).unwrap().repo.head.is_none());
    manager.reset().unwrap();
    assert!(manager.snapshot().unwrap().entries[0]
        .checked_head
        .is_none());
    drop(manager);
    let restored = Organizer::open(&profile, true, false).unwrap();
    assert!(restored.snapshot().unwrap().entries[0]
        .checked_head
        .is_none());
}
