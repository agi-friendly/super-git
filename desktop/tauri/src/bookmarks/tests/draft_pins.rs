use super::*;
use crate::{reader::Repository, workspace::DraftRequest};
use serde_json::json;

const TEXT: &str = "  A saved draft\n한글 <plain text>\n";

fn fixture(dir: &Path) -> (Workspace, Repository, Key) {
    let mut ws = Workspace::open(dir).unwrap();
    let target = entry(&dir.join("Map"));
    let source = Checkout {
        member_id: format!("sha256:{:064x}", 5),
        instance: format!("sha256:{:064x}", 4),
        identity: "a".repeat(64),
        ..entry(&dir.join("Map copy"))
    };
    ws.register(0, vec![target.clone(), source.clone()])
        .unwrap();
    ws.apply(1, Action::Open { repo: 0 }).unwrap();
    ws.apply(2, Action::Open { repo: 1 }).unwrap();
    ws.apply(3, Action::Close { repo: 0 }).unwrap();
    // Same family label, branch, subject and commit in a different instance.
    let repo = Repository {
        id: 0,
        name: target.name,
        branch: Some(target.branch),
        head: Some(anchor().selection),
        identity: target.identity,
        available: true,
        reason: None,
    };
    let key = Key::new(
        &Anchor {
            repo: 1,
            identity: source.identity.clone(),
            ..anchor()
        },
        &source,
    )
    .unwrap();
    edit_text(&mut ws, &repo, TEXT);
    (ws, repo, key)
}

fn token(ws: &mut Workspace, repo: &Repository) -> String {
    ws.draft(Some(repo), DraftRequest::Open {})
        .unwrap()
        .pin_token()
        .unwrap()
        .to_owned()
}

fn edit_text(ws: &mut Workspace, repo: &Repository, message: &str) {
    let view = ws.draft(Some(repo), DraftRequest::Open {}).unwrap();
    ws.draft(
        Some(repo),
        DraftRequest::Save {
            token: serde_json::to_value(view).unwrap()["token"]
                .as_str()
                .unwrap()
                .to_owned(),
            message: message.to_owned(),
        },
    )
    .unwrap();
}

fn attach(ws: &mut Workspace, repo: &Repository, revision: u64) -> Request {
    Request::Attach {
        revision,
        row: row(),
        layout: ws.snapshot().revision,
        target: 0,
        token: token(ws, repo),
    }
}

fn visit_pin(ws: &mut Workspace, repo: &Repository, id: &str) -> Request {
    Request::VisitPin {
        revision: 1,
        id: id.to_owned(),
        row: row(),
        layout: ws.snapshot().revision,
        target: 0,
        token: token(ws, repo),
    }
}

#[test]
fn original_target_outside_tabs_exact_source_and_draft_survive_restart() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let (mut ws, repo, key) = fixture(&dir);
    let initial = serde_json::to_value(ws.snapshot()).unwrap();
    let req = attach(&mut ws, &repo, 0);
    let before = token(&mut ws, &repo);
    let path = dir.join("workspace.json");
    let original = fs::read(&path).unwrap();
    preflight(&mut ws, &req, &key).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(ws.draft_owner(0), None);
    let saved = publish_pin(&mut ws, &req, key.clone(), &repo).unwrap();
    assert_eq!(saved.result, "saved");
    assert_eq!(saved.pins.len(), 1);
    assert_eq!(token(&mut ws, &repo), before);
    assert_eq!(serde_json::to_value(ws.snapshot()).unwrap(), initial);
    let reply = serde_json::to_value(saved).unwrap();
    let pin = &reply["pins"][0];
    assert_eq!(pin["repo"], 1);
    assert_eq!(pin["target"], 0);
    assert_eq!(pin["sha"], key.sha);
    assert_eq!(pin["attached"], true);
    assert!(!reply.to_string().contains("plain text"));
    assert!(!reply.to_string().contains(&before));
    assert!(!reply.to_string().contains(ws.draft_owner(0).unwrap()));
    let id = pin["id"].as_str().unwrap();
    drop(ws);

    let mut ws = Workspace::open(&dir).unwrap();
    // Recently closed tabs are scoped to a process, unlike the layout.
    assert_eq!(initial["reopen"], 0);
    let mut initial = initial;
    initial["reopen"] = Value::Null;
    assert_eq!(serde_json::to_value(ws.snapshot()).unwrap(), initial);
    let repeat = attach(&mut ws, &repo, 1);
    let again = publish_pin(&mut ws, &repeat, key.clone(), &repo).unwrap();
    assert_eq!(again.result, "exists");
    assert_eq!(serde_json::to_value(again).unwrap()["pins"][0], *pin);
    assert!(preflight(&mut ws, &req, &key).is_err());
    let view = visit_pin(&mut ws, &repo, id);
    for changed in [
        Key {
            repo: 0,
            ..key.clone()
        },
        Key {
            binding: "b".repeat(64),
            ..key.clone()
        },
        Key {
            scope: "ALL".into(),
            ..key.clone()
        },
        Key {
            branch: None,
            ..key.clone()
        },
        Key {
            sha: "d".repeat(40),
            ..key.clone()
        },
    ] {
        assert!(preflight(&mut ws, &view, &changed).is_err());
    }
    // Even an unused SHA in the normal bookmark list cannot be claimed by ID.
    assert!(publish(
        &mut ws,
        &Request::Remove {
            revision: 0,
            id: id.into()
        },
        None
    )
    .is_err());
    assert!(publish(&mut ws, &Request::List {}, None)
        .unwrap()
        .marks
        .is_empty());
    assert_eq!(
        publish_pin(&mut ws, &view, key, &repo).unwrap().result,
        "located"
    );
    let removed = publish(
        &mut ws,
        &Request::RemovePin {
            revision: 1,
            id: id.into(),
        },
        None,
    )
    .unwrap();
    assert!(removed.pins.is_empty());
    assert_eq!(removed.revision, 2);
    assert_eq!(token(&mut ws, &repo), before);
    assert_eq!(serde_json::to_value(ws.snapshot()).unwrap(), initial);
}

#[test]
fn changed_target_head_layout_editor_or_storage_denies_first_attachment() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let (mut ws, repo, key) = fixture(&dir);
    let original = attach(&mut ws, &repo, 0);
    preflight(&mut ws, &original, &key).unwrap();
    for changed in [
        Repository {
            available: false,
            ..repo.clone()
        },
        Repository {
            id: 1,
            ..repo.clone()
        },
        Repository {
            head: Some("d".repeat(40)),
            ..repo.clone()
        },
        Repository {
            identity: "a".repeat(64),
            ..repo.clone()
        },
        Repository {
            branch: Some("other".into()),
            ..repo.clone()
        },
    ] {
        assert!(publish_pin(&mut ws, &original, key.clone(), &changed).is_err());
    }
    ws.apply(4, Action::Pin { repo: 1 }).unwrap();
    assert!(publish_pin(&mut ws, &original, key.clone(), &repo).is_err());
    ws.apply(5, Action::Open { repo: 0 }).unwrap();
    ws.apply(6, Action::Pin { repo: 0 }).unwrap();
    ws.apply(7, Action::Select { repo: 1 }).unwrap();
    assert!(preflight(&mut ws, &original, &key).is_err());
    let changed = attach(&mut ws, &repo, 0);
    edit_text(&mut ws, &repo, "new");
    edit_text(&mut ws, &repo, TEXT);
    assert!(publish_pin(&mut ws, &changed, key.clone(), &repo).is_err());
    let attach = attach(&mut ws, &repo, 0);
    preflight(&mut ws, &attach, &key).unwrap();
    let file = dir.join("workspace.json");
    let mut foreign = fs::read(&file).unwrap();
    foreign.push(b' ');
    fs::write(&file, &foreign).unwrap();
    assert!(publish_pin(&mut ws, &attach, key, &repo).is_err());
    assert_eq!(fs::read(&file).unwrap(), foreign);
    drop(ws);
    let ws = Workspace::open(&dir).unwrap();
    assert!(ws.draft_owner(0).is_none());
    assert!(ws.bookmarks().unwrap().pins.is_empty());
}

#[test]
fn fresh_text_edit_retains_reference_but_discard_and_identical_recreation_do_not() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let (mut ws, repo, key) = fixture(&dir);
    let req = attach(&mut ws, &repo, 0);
    publish_pin(&mut ws, &req, key.clone(), &repo).unwrap();
    let id = ws.bookmarks().unwrap().pins[0].mark.id.clone();
    let stale = visit_pin(&mut ws, &repo, &id);
    edit_text(&mut ws, &repo, "changed");
    assert!(preflight(&mut ws, &stale, &key).is_err());
    let updated = visit_pin(&mut ws, &repo, &id);
    assert_eq!(
        publish_pin(&mut ws, &updated, key.clone(), &repo)
            .unwrap()
            .result,
        "located"
    );
    let remove = DraftRequest::Discard {
        token: token(&mut ws, &repo),
    };
    ws.draft(Some(&repo), remove).unwrap();
    edit_text(&mut ws, &repo, "changed");
    let latest = visit_pin(&mut ws, &repo, &id);
    assert!(preflight(&mut ws, &latest, &key).is_err());
    let listed = publish(&mut ws, &Request::Pins {}, None).unwrap();
    let pin = &serde_json::to_value(listed).unwrap()["pins"][0];
    assert_eq!(pin["attached"], false);
    assert_eq!(pin["status"], "unavailable");
    let again = attach(&mut ws, &repo, 1);
    assert_eq!(
        publish_pin(&mut ws, &again, key, &repo).unwrap().result,
        "saved"
    );
    let updated = ws.bookmarks().unwrap();
    assert_eq!(updated.pins.len(), 2);
    assert_eq!(updated.pins[1].mark.id, id);
}

#[test]
fn pin_expiry_and_clock_block_persist_through_canceled_bookmark_and_restart() {
    for rollback in [false, true] {
        let tmp = tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap().join("profile");
        let (mut ws, repo, key) = fixture(&dir);
        let req = attach(&mut ws, &repo, 0);
        publish_pin(&mut ws, &req, key.clone(), &repo).unwrap();
        let mut state = ws.bookmarks().unwrap();
        let old = state.pins[0].mark.clone();
        let deadline = old.created + clock::TTL_MS;
        assert_eq!(state.next_deadline(), Some(deadline));
        let mut simulated = Clock::default();
        let before = simulated
            .sample_for_test(old.created, deadline - 1, 0)
            .unwrap();
        state.observe(&before);
        assert_eq!(state.pins[0].mark.status, Status::Saved);
        let at = simulated
            .sample_for_test(
                before.high_water_ms,
                if rollback { deadline - 2 } else { deadline },
                0,
            )
            .unwrap();
        ws.set_bookmarks(state).unwrap();
        // Another list's cancellable read may never publish. Its storage
        // fence still has to settle the pin's deadline or clock failure.
        assert!(crossed_deadline(&mut ws, Some(deadline), &at)
            .unwrap()
            .is_some());
        drop(ws);
        let mut ws = Workspace::open(&dir).unwrap();
        // Inspect the durable result before a live preflight starts the
        // process clock. In the rollback case only one millisecond remains.
        let original_status = if rollback {
            Status::Clock
        } else {
            Status::Expired
        };
        let assert_same_pin = |state: &Bookmarks| {
            assert_eq!(state.pin_revision, 1);
            assert_eq!(state.pins.len(), 1);
            let mark = &state.pins[0].mark;
            assert_eq!(mark.id, old.id);
            assert_eq!(mark.key, old.key);
            assert_eq!(mark.created, old.created);
            assert_eq!(mark.expires, Some(deadline));
            mark.status
        };
        let mut stored = ws.bookmarks().unwrap();
        assert_eq!(assert_same_pin(&stored), original_status);
        assert_eq!(stored.high_water_ms, at.high_water_ms);

        if rollback {
            // Simulate the two reads on this copy only. Elapsed time can
            // cross the deadline while UTC is still below the saved floor.
            let mut restart = Clock::default();
            for (elapsed, expected) in [(0, Status::Clock), (1, Status::Expired)] {
                let time = restart
                    .sample_for_test(stored.high_water_ms, old.created, elapsed)
                    .unwrap();
                assert_eq!(time.now_ms, deadline - 1 + elapsed);
                stored.observe(&time);
                assert_eq!(assert_same_pin(&stored), expected);
            }
            // A second restart with the wall clock reset cannot revive it.
            stored = reopen(stored);
            let reset = Clock::default()
                .sample_for_test(stored.high_water_ms, old.created, 0)
                .unwrap();
            assert!(reset.now_ms < deadline);
            stored.observe(&reset);
            assert_eq!(assert_same_pin(&stored), Status::Expired);
        }

        let visit = visit_pin(&mut ws, &repo, &old.id);
        let retry = attach(&mut ws, &repo, 1);
        let mut previous = original_status;
        for request in [visit, retry] {
            assert!(preflight(&mut ws, &request, &key).is_err());
            let current = assert_same_pin(&ws.bookmarks().unwrap());
            // Profile I/O is not instantaneous. The only legal transition
            // after a clock block is expiry, never the reverse.
            assert!(
                current == previous || (previous == Status::Clock && current == Status::Expired)
            );
            previous = current;
        }
        drop(ws);
        let reopened = Workspace::open(&dir).unwrap();
        assert_eq!(assert_same_pin(&reopened.bookmarks().unwrap()), previous);
    }
}

#[test]
fn typed_pins_cannot_inject_coordinates_messages_or_other_lifetimes() {
    let valid = json!({"kind":"attach","revision":0,"row":{"ticket":"opaque","row":9},
        "layout":8,"target":0,"token":"0".repeat(64)});
    assert!(serde_json::from_value::<Request>(valid.clone()).is_ok());
    for field in [
        "message", "sha", "path", "scope", "created", "duration", "expires", "owner", "binding",
        "rowId",
    ] {
        let mut invalid = valid.clone();
        invalid[field] = json!("override");
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let (mut ws, repo, key) = fixture(&dir);
    let req = attach(&mut ws, &repo, 0);
    publish_pin(&mut ws, &req, key, &repo).unwrap();
    let mut state = ws.bookmarks().unwrap();
    let mark = &mut state.pins[0].mark;
    mark.duration = Period::Forever;
    mark.expires = None;
    assert!(state.encode().is_err());
}
