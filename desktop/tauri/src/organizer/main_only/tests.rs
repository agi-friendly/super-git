use super::*;
use crate::organizer::Request;
use crate::session::View;
use serde_json::json;
use std::{fs, os::unix::fs::symlink};

#[test]
fn no_path_scope_or_owner_overrides_are_deserializable() {
    for action in [
        json!({"kind":"list"}),
        json!({"kind":"pick"}),
        json!({"kind":"readOnce"}),
        json!({"kind":"openOnce"}),
        json!({"kind":"forget"}),
        json!({"kind":"register","token":"example"}),
        json!({"kind":"paged","token":"example"}),
        json!({"kind":"page","ticket":"example","direction":"next"}),
    ] {
        let request = json!({"kind":"mainOnly","action":action});
        assert!(serde_json::from_value::<Request>(request.clone()).is_ok());
        for key in [
            "approved", "owner", "path", "grant", "scope", "ref", "sha", "id", "linked", "mode",
            "offset", "witness", "total",
        ] {
            let mut invalid = request.clone();
            invalid["action"][key] = json!(true);
            assert!(serde_json::from_value::<Request>(invalid).is_err());
        }
    }
    assert!(serde_json::from_value::<Action>(json!({"kind":"open","id":0})).is_err());
}

#[test]
fn selected_root_is_bound_across_the_native_decision() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let path = base.join("Main 한글");
    fs::create_dir(&path).unwrap();
    // macOS can return decomposed Korean text. The panel must supply
    // the actual OS spelling, never a normalized replacement by the host.
    let path = path.canonicalize().unwrap();
    let held = hold(&path).unwrap();
    still_selected(&path, &held).unwrap();
    let target = base.join("Moved");
    fs::rename(&path, &target).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(still_selected(&path, &held).is_err());
    let alias = base.join("Alias");
    symlink(&target, &alias).unwrap();
    assert!(hold(&alias).is_err());
    let check = Mode::Check(path.clone());
    assert!(check.allow(&target, None).is_err());
    assert!(check.allow(&alias, None).is_err());
    assert!(check.allow(&path, None).is_ok());
}

#[test]
fn only_the_exact_main_window_owns_an_unexpired_review() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp
        .path()
        .canonicalize()
        .unwrap()
        .join("organizer/v1/local");
    fs::create_dir_all(&base).unwrap();
    let profile = base.join("profile");
    let manager = Organizer::open(&profile, false, false).unwrap();
    let view = View::default();
    let owner = view.begin().unwrap();
    let list = || Request::MainOnly {
        action: Action::List {},
    };
    assert_eq!(
        manager.handle(&view, &owner, 0, 1, list(), None).is_ok(),
        crate::STANDARD_ORGANIZER
    );
    if !crate::STANDARD_ORGANIZER {
        return;
    }
    let generation = manager
        .lock()
        .unwrap()
        .model
        .verified_generation()
        .unwrap()
        .to_owned();
    let review = || {
        Box::new(Session {
            scope: Scope::Registration,
            owner: owner.clone(),
            profile: generation.clone(),
            revision: 0,
            expires: Instant::now() + TTL,
            token: "ticket".into(),
            grant: Primary {
                path: base.join("missing"),
                git_dir: base.join("missing/.git"),
                name: "missing".into(),
                family: String::new(),
                instance: String::new(),
                member_id: String::new(),
                head: "a".repeat(40),
                branch: "trunk".into(),
                proof: String::new(),
                tags: vec![],
                slots: vec![],
                refs: vec![],
            },
            total: 1,
            source: serde_json::from_value(json!({"grant":vec![0u8;32],"manifest":vec![0u8;32]}))
                .unwrap(),
            phase: Phase::Review,
            index: None,
        })
    };
    assert!(review().check("another", &generation, 0).is_err());
    assert!(review().check(&owner, "other profile", 0).is_err());
    assert!(review().check(&owner, &generation, 1).is_err());
    let mut expired = review();
    expired.expires = Instant::now();
    assert!(expired.check(&owner, &generation, 0).is_err());
    assert!(publish(
        &mut manager.lock().unwrap(),
        &owner,
        PreparedRead::Review(expired),
        manager.main_mode.as_ref()
    )
    .is_err());
    let approve = || Request::MainOnly {
        action: Action::Register {
            token: "ticket".into(),
        },
    };
    manager.lock().unwrap().direct = Some(review());
    let blocked = manager.handle(
        &view,
        &owner,
        0,
        2,
        Request::MainOnly {
            action: Action::ReadOnce {},
        },
        None,
    );
    assert!(matches!(blocked,Err(reason) if reason==INVALID));
    {
        let state = manager.lock().unwrap();
        assert_eq!(state.generation, 1);
        assert_eq!(state.direct.as_ref().unwrap().token, "ticket");
    }
    let wrong = Request::MainOnly {
        action: Action::Paged {
            token: "ticket".into(),
        },
    };
    assert!(manager.handle(&view, &owner, 0, 2, wrong, None).is_err());
    assert!(manager.lock().unwrap().direct.is_none());
    assert!(manager
        .handle(&view, &owner, 0, 3, approve(), None)
        .is_err());
    manager.lock().unwrap().direct = Some(review());
    manager.cancel(&view, &owner, 4).unwrap();
    assert!(manager
        .handle(&view, &owner, 0, 5, approve(), None)
        .is_err());
    manager.lock().unwrap().direct = Some(review());
    assert!(manager
        .handle(&view, &owner, 1, 6, approve(), None)
        .is_err());
    assert!(manager.lock().unwrap().direct.is_none());
    manager.lock().unwrap().direct = Some(review());
    manager.reset().unwrap();
    assert!(manager.lock().unwrap().direct.is_none());

    let temporary = || {
        let mut ticket = review();
        ticket.scope = Scope::Once;
        ticket.phase = Phase::Offer;
        ticket
    };
    let paged = || Action::Paged {
        token: "ticket".into(),
    };
    let page = || Request::MainOnly { action: paged() };
    let mut ticket = temporary();
    assert!(ticket.check("another", &generation, 0).is_err());
    assert!(ticket.check(&owner, "other profile", 0).is_err());
    assert!(ticket.check(&owner, &generation, 1).is_err());
    let check = Mode::Check(base.join("sample"));
    assert!(ticket.can_continue(&paged(), None, Some(&check)));
    assert!(!ticket.can_continue(&paged(), None, Some(&Mode::Ordinary)));
    assert!(!ticket.can_continue(
        &Action::Register {
            token: "ticket".into()
        },
        None,
        Some(&check)
    ));
    ticket.expires = Instant::now();
    manager.lock().unwrap().direct = Some(ticket);
    assert!(matches!(manager.handle(&view, &owner, 0, 1, page(), None),Err(e) if e==EXPIRED));
    manager.lock().unwrap().direct = Some(temporary());
    assert!(matches!(manager.handle(&view, &owner, 0, 2, approve(),None),Err(e) if e==STALE));
    assert!(matches!(manager.handle(&view, &owner, 0, 3, page(),None),Err(e) if e==EXPIRED));
    manager.lock().unwrap().direct = Some(temporary());
    manager.cancel(&view, &owner, 4).unwrap();
    assert!(matches!(manager.handle(&view, &owner, 0, 5, page(),None),Err(e) if e==EXPIRED));
    assert!(manager.lock().unwrap().direct.is_none());
    assert!(!profile.join("workspace.json").exists());
}

#[test]
fn hidden_profile_refuses_mixed_ordinary_data_before_creating_a_window() {
    if !crate::STANDARD_ORGANIZER {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let base = temp
        .path()
        .canonicalize()
        .unwrap()
        .join("organizer/v1/main-check-test");
    fs::create_dir_all(&base).unwrap();
    let profile = base.join("profile");
    let expected = base.join("repos/Atlas");
    let model = crate::workspace::Workspace::open(&profile).unwrap();
    model.verify_main_check(&expected).unwrap();
    // Even an otherwise valid persisted empty profile must not count
    // as a first launch. The only valid restart is a single receipt.
    drop(model);
    let file = profile.join("workspace.json");
    if !file.exists() {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file).unwrap()
          .write_all(br#"{"version":1,"revision":1,"members":[],"families":[],"roots":[],"tabs":[],"recent":[],"spaces":[],"viewing":null,"target":null,"active":null,"path_order":false}"#).unwrap();
    }
    let model = crate::workspace::Workspace::open(&profile).unwrap();
    assert!(model.verify_main_check(&expected).is_err());
}

#[test]
fn ordinary_session_cannot_request_the_unsaved_synthetic_scope() {
    if !crate::STANDARD_ORGANIZER {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let folder = temp
        .path()
        .canonicalize()
        .unwrap()
        .join("organizer/v1/local");
    fs::create_dir_all(&folder).unwrap();
    let profile = folder.join("profile");
    let manager = Organizer::open(&profile, false, false).unwrap();
    assert!(manager.direct_main());
    for reason in [
        "Cannot verify the selected checkout, linked worktree records or Git settings.",
        "Cannot verify matching linked worktree pointers. Check the family in a trusted Git tool.",
    ] {
        let notice = manager.add_folder_notice(reason.to_owned());
        assert!(notice.starts_with(reason) && notice.contains("Open Main Once"));
    }
    assert_eq!(manager.add_folder_notice(STALE.into()), STALE);
    assert!(!manager.temporary_allowed(0, None));
    let view = View::default();
    let owner = view.begin().unwrap();
    let result = manager.handle(
        &view,
        &owner,
        0,
        1,
        Request::MainOnly {
            action: Action::ReadOnce {},
        },
        None,
    );
    assert!(matches!(result,Err(reason) if reason==INVALID));
    assert!(!profile.join("workspace.json").exists());
    let state = manager.lock().unwrap();
    assert!(state.direct.is_none() && state.model.main_record().unwrap().is_none());
}
