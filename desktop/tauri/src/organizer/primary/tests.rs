use super::*;
use crate::session::View;
use serde_json::json;

fn example_grant(base: &Path) -> Primary {
    let path = base.join("repos/Atlas");
    Primary {
        git_dir: path.join(".git"),
        path,
        family: "sha256:".to_owned() + &"1".repeat(64),
        instance: "sha256:".to_owned() + &"2".repeat(64),
        member_id: "sha256:".to_owned() + &"3".repeat(64),
        proof: format!("v3:{}", "4".repeat(64)),
        branch: "main".into(),
        head: EXAMPLE_HEAD.into(),
        name: "Atlas".into(),
        slots: sample_slots(),
        tags: sample_tags(false, true),
        refs: vec![
            REMOTE_TIP.into(),
            "bb8c16d72cda42738e526fbe2686bc9510fbdfdc".into(),
            EXAMPLE_HEAD.into(),
        ],
    }
}

#[test]
fn only_native_choices_and_opaque_tickets_cross_the_renderer_boundary() {
    for request in [
        json!({"kind":"list"}),
        json!({"kind":"pick"}),
        json!({"kind":"open","id":0}),
        json!({"kind":"register","token":"chosen"}),
        json!({"kind":"paged","token":"offer"}),
        json!({"kind":"page","ticket":"selected","direction":"previous"}),
    ] {
        assert!(serde_json::from_value::<Action>(request.clone()).is_ok());
        for name in [
            "path", "ref", "grant", "expected", "branch", "sha", "offset", "checkout", "command",
            "approved", "index", "source", "witness", "raw", "seed", "manifest", "expires",
        ] {
            let mut forged = request.clone();
            forged[name] = json!("untrusted");
            assert!(serde_json::from_value::<Action>(forged).is_err());
        }
    }
    for kind in [
        "history", "changes", "fetch", "combined", "bookmark", "track", "layout", "revision",
    ] {
        assert!(serde_json::from_value::<Action>(json!({"kind":kind})).is_err());
    }
}

#[test]
fn previous_and_next_require_the_same_ordered_parent_edge() {
    let first = Cursor {
        offset: 0,
        first: ("a".into(), vec![]),
        next: Some(("b".into(), vec!["c".into(), "d".into()])),
    };
    let mut second = Cursor {
        offset: 100,
        first: first.next.clone().unwrap(),
        next: None,
    };
    assert!(first.destination(&Direction::Previous).is_err());
    assert!(second.destination(&Direction::Next).is_err());
    assert_eq!(first.destination(&Direction::Next).unwrap(), (100, false));
    assert_eq!(
        second.destination(&Direction::Previous).unwrap(),
        (0, false)
    );
    first.check(&Direction::Next, &second).unwrap();
    second.check(&Direction::Previous, &first).unwrap();
    second.first.1.reverse();
    assert!(first.check(&Direction::Next, &second).is_err());
    assert!(second.check(&Direction::Previous, &first).is_err());
}

#[test]
fn expired_wrong_kind_and_dismissed_reviews_cannot_register_or_become_pages() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("primary-refs/organizer/v1/practice-check-one");
    std::fs::create_dir_all(&base).unwrap();
    let profile = base.join("profile");
    let manager = Organizer::open(&profile, true, true).unwrap();
    let grant = example_grant(&base);
    let issue = || Pending {
        token: "review".into(),
        grant: grant.clone(),
        purpose: Purpose::Register,
        expires: Instant::now() + TTL,
    };
    assert!(issue().consume("wrong").is_err());
    assert!(matches!(
        issue().consume("review").unwrap().purpose,
        Purpose::Register
    ));
    assert!(Pending {
        expires: Instant::now(),
        ..issue()
    }
    .consume("review")
    .is_err());
    let view = View::default();
    let key = view.begin().unwrap();
    // A registration approval cannot be spent on navigation. Even a
    // well-formed but misdirected token must be lost, not left replayable.
    let mut seq = 0;
    for action in [
        Action::Paged {
            token: "review".into(),
        },
        Action::Page {
            ticket: "review".into(),
            direction: Direction::Next,
        },
    ] {
        manager.lock().unwrap().primary = Some(issue());
        seq += 1;
        let request = super::super::Request::Primary { action };
        assert!(manager.handle(&view, &key, 0, seq, request, None).is_err());
        assert!(manager.lock().unwrap().primary.is_none());
        seq += 1;
        let retry = super::super::Request::Primary {
            action: Action::Register {
                token: "review".into(),
            },
        };
        assert!(manager.handle(&view, &key, 0, seq, retry, None).is_err());
        assert!(!profile.join("workspace.json").exists());
    }
    manager.lock().unwrap().primary = Some(issue());
    manager.cancel(&view, &key, seq + 1).unwrap();
    assert!(manager.lock().unwrap().primary.is_none());
    let retry = || super::super::Request::Primary {
        action: Action::Register {
            token: "review".into(),
        },
    };
    assert!(manager
        .handle(&view, &key, 0, seq + 2, retry(), None)
        .is_err());
    assert!(!profile.join("workspace.json").exists());
    let mut state = manager.lock().unwrap();
    assert!(publish(
        &mut state,
        &key,
        PreparedRead::Register(grant.clone(), Instant::now())
    )
    .is_err());
    assert!(!profile.join("workspace.json").exists());
    publish(
        &mut state,
        &key,
        PreparedRead::Register(grant.clone(), Instant::now() + TTL),
    )
    .unwrap();
    assert!(state.model.entry(0).is_none());
    assert!(state.model.snapshot().target.is_none());
    assert!(state.model.snapshot().tabs.is_empty());
    assert!(state.model.register_primary(grant.clone()).is_err());
    drop(state);
    assert!(manager.grant(0).is_err());
    assert!(manager.changes_target().is_err());
    drop(manager);
    let second = Organizer::open(&profile, true, true).unwrap();
    assert_eq!(
        second.lock().unwrap().model.primary_logs().unwrap(),
        [grant]
    );
    assert!(second.lock().unwrap().primary.is_none());
    assert!(second.handle(&view, &key, 1, 3, retry(), None).is_err());
    assert!(second.grant(0).is_err());
}
