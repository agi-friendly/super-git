use super::*;
use crate::workspace::Action;
use std::{fs, path::Path};
use tempfile::tempdir;

const START: u64 = 1_800_000_000_000;

fn entry(path: &Path) -> Checkout {
    Checkout {
        path: path.to_owned(),
        git_dir: path.join(".git"),
        family: format!("sha256:{:064x}", 1),
        instance: format!("sha256:{:064x}", 2),
        member_id: format!("sha256:{:064x}", 3),
        identity: "b".repeat(64),
        name: "Garden".into(),
        branch: "main".into(),
        main: true,
        scope: None,
    }
}

fn anchor() -> Anchor {
    Anchor {
        repo: 0,
        identity: "b".repeat(64),
        scope: "HEAD".into(),
        snapshot: "a".repeat(64),
        offset: 900,
        selection: "c".repeat(40),
        branch: Some("main".into()),
        head: Some("e".repeat(40)),
    }
}
fn key() -> Key {
    Key::new(&anchor(), &entry(Path::new("fixture"))).unwrap()
}
fn row() -> Row {
    Row {
        ticket: "native".into(),
        row: 95,
    }
}
fn save(revision: u64) -> Request {
    Request::Save {
        revision,
        row: row(),
    }
}
fn visit(id: &str) -> Request {
    Request::Visit {
        revision: 1,
        id: id.into(),
        row: row(),
    }
}
fn sample(start: u64) -> Sample {
    Clock::default().sample_for_test(0, start, 0).unwrap()
}

fn single() -> Bookmarks {
    let mut state = Bookmarks::default();
    assert_eq!(
        state.apply(&save(0), Some(key()), &sample(START)).unwrap(),
        "saved"
    );
    state
}
fn reopen(state: Bookmarks) -> Bookmarks {
    Bookmarks::load(Some(&state.encode().unwrap())).unwrap()
}

#[test]
fn same_key_does_not_renew_and_deadline_survives_restart_and_rollback() {
    let mut state = reopen(single());
    let expires = START + clock::TTL_MS;
    let id = state.marks[0].id.clone();
    assert_eq!(
        state
            .apply(&save(1), Some(key()), &sample(expires - 1))
            .unwrap(),
        "exists"
    );
    assert_eq!(state.marks[0].expires, expires);
    assert_eq!(
        state
            .apply(&visit(&id), Some(key()), &sample(expires - 1))
            .unwrap(),
        "located"
    );
    // Same approved row, but the worker finished at the exact deadline.
    assert_eq!(
        state
            .apply(&visit(&id), Some(key()), &sample(expires))
            .unwrap(),
        "listed"
    );
    let mut state = reopen(state);
    let rollback = Clock::default()
        .sample_for_test(state.high_water_ms, START, 0)
        .unwrap();
    state.apply(&save(1), Some(key()), &rollback).unwrap();
    assert_eq!(state.marks.len(), 1);
    assert_eq!(state.marks[0].status, Status::Expired);
    assert_eq!(state.marks[0].created, START);
    assert_eq!(state.marks[0].id, id);
}

#[test]
fn clock_reversal_is_terminal_even_if_utc_recovers() {
    let mut state = single();
    let rollback = Clock::default()
        .sample_for_test(START, START - 1, 0)
        .unwrap();
    state.apply(&Request::List {}, None, &rollback).unwrap();
    let mut state = reopen(state);
    let id = state.marks[0].id.clone();
    assert_eq!(
        state
            .apply(&visit(&id), Some(key()), &sample(START + 1))
            .unwrap(),
        "listed"
    );
    assert_eq!(state.marks[0].status, Status::Clock);
    assert_eq!(
        state
            .apply(&save(1), Some(key()), &sample(START + 2))
            .unwrap(),
        "listed"
    );
    state
        .apply(
            &Request::Remove { revision: 1, id },
            None,
            &sample(START + 3),
        )
        .unwrap();
    assert!(state.marks.is_empty());
    assert_eq!(state.revision, 2);
}

#[test]
fn original_scope_and_member_are_stronger_than_shared_sha() {
    let state = single();
    let req = visit(&state.marks[0].id);
    let original = anchor();
    let checkout = entry(Path::new("fixture"));
    let moved = Anchor {
        snapshot: "1".repeat(64),
        head: Some("e".repeat(40)),
        ..original.clone()
    };
    state
        .check(&req, Some(&Key::new(&moved, &checkout).unwrap()))
        .unwrap();
    for other in [
        Anchor {
            scope: "ALL".into(),
            ..original.clone()
        },
        Anchor {
            scope: "refs/heads/main".into(),
            ..original.clone()
        },
        Anchor {
            branch: None,
            ..original.clone()
        },
        Anchor {
            branch: Some("Main".into()),
            ..original.clone()
        },
        Anchor {
            repo: 1,
            ..original.clone()
        },
        Anchor {
            selection: "d".repeat(40),
            ..original.clone()
        },
    ] {
        assert!(state
            .check(&req, Some(&Key::new(&other, &checkout).unwrap()))
            .is_err());
    }
    for other in [
        Checkout {
            family: "other".into(),
            ..checkout.clone()
        },
        Checkout {
            instance: "other".into(),
            ..checkout.clone()
        },
        Checkout {
            member_id: "other".into(),
            ..checkout.clone()
        },
        Checkout {
            git_dir: "other".into(),
            ..checkout.clone()
        },
        entry(Path::new("other")),
    ] {
        assert!(state
            .check(&req, Some(&Key::new(&original, &other).unwrap()))
            .is_err());
    }
    assert!(Key::new(
        &original,
        &Checkout {
            identity: "other".into(),
            ..checkout
        }
    )
    .is_err());
}

#[test]
fn ref_detached_and_all_require_same_snapshot_and_reject_lookalike_renewal() {
    let checkout = entry(Path::new("fixture"));
    for original in [
        Anchor {
            scope: "refs/heads/한글".into(),
            ..anchor()
        },
        Anchor {
            scope: "ALL".into(),
            ..anchor()
        },
        Anchor {
            branch: None,
            ..anchor()
        },
    ] {
        let mut state = Bookmarks::default();
        let first = Key::new(&original, &checkout).unwrap();
        state.apply(&save(0), Some(first), &sample(START)).unwrap();
        let changed = Key::new(
            &Anchor {
                snapshot: "f".repeat(64),
                ..original
            },
            &checkout,
        )
        .unwrap();
        assert!(state
            .check(&visit(&state.marks[0].id), Some(&changed))
            .is_err());
        assert!(state
            .apply(&save(1), Some(changed), &sample(START + 1))
            .is_err());
        assert_eq!(state.marks.len(), 1);
    }
}

#[test]
fn limits_revision_and_proof_tampering_fail_closed() {
    let mut state = single();
    assert!(state.apply(&save(0), Some(key()), &sample(START)).is_err());
    for i in 1..LIMIT {
        state
            .apply(
                &save(i as u64),
                Some(Key {
                    sha: format!("{i:064x}"),
                    ..key()
                }),
                &sample(START),
            )
            .unwrap();
    }
    assert!(state
        .apply(
            &save(LIMIT as u64),
            Some(Key {
                sha: "f".repeat(40),
                ..key()
            }),
            &sample(START)
        )
        .is_err());
    let mut record = state.encode().unwrap();
    assert_eq!(Bookmarks::load(Some(&record)).unwrap().marks.len(), LIMIT);
    record["data"]["marks"][0]["expires"] = serde_json::json!(START + clock::TTL_MS + 1);
    assert!(Bookmarks::load(Some(&record)).is_err());
    let mut malformed = single();
    malformed.marks[0].expires += 1;
    assert!(malformed.encode().is_err());
}

#[test]
fn loading_legacy_and_saving_mark_keeps_layout_and_protects_other_writers() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let mut ws = Workspace::open(&dir).unwrap();
    let c = entry(&dir.join("Map"));
    ws.register(0, vec![c.clone()]).unwrap();
    ws.apply(1, Action::Open { repo: 0 }).unwrap();
    let file = dir.join("workspace.json");
    let legacy = fs::read(&file).unwrap();
    drop(ws);
    let mut ws = Workspace::open(&dir).unwrap();
    let before = serde_json::to_value(ws.snapshot()).unwrap();
    assert!(publish(&mut ws, &Request::List {}, None)
        .unwrap()
        .marks
        .is_empty());
    assert_eq!(fs::read(&file).unwrap(), legacy);
    let original = Key::new(&anchor(), &c).unwrap();
    let saved = publish(&mut ws, &save(0), Some(original)).unwrap();
    assert_eq!(saved.marks.len(), 1);
    assert!(Workspace::open(&dir).is_err());
    assert_eq!(serde_json::to_value(ws.snapshot()).unwrap(), before);
    drop(ws);
    let mut ws = Workspace::open(&dir).unwrap();
    let fresh = publish(&mut ws, &Request::List {}, None).unwrap();
    assert_eq!(fresh.marks[0].expires, saved.marks[0].expires);
    assert_eq!(fresh.marks[0].id, saved.marks[0].id);
    let mut foreign = fs::read(&file).unwrap();
    foreign.push(b' ');
    fs::write(&file, &foreign).unwrap();
    assert!(publish(&mut ws, &Request::List {}, None).is_err());
    assert!(publish(
        &mut ws,
        &Request::Remove {
            revision: 1,
            id: fresh.marks[0].id.clone()
        },
        None
    )
    .is_err());
    assert_eq!(fs::read(&file).unwrap(), foreign);
}

#[test]
fn unrelated_profile_data_survives_an_invalid_bookmark_section() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let mut ws = Workspace::open(&dir).unwrap();
    ws.register(0, vec![entry(&dir.join("Map"))]).unwrap();
    ws.apply(1, Action::Open { repo: 0 }).unwrap();
    ws.set_bookmarks(single()).unwrap();
    let file = dir.join("workspace.json");
    drop(ws);
    let mut bad: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    bad["bookmarks"]["checksum"] = Value::Null;
    let bytes = serde_json::to_vec(&bad).unwrap();
    fs::write(&file, &bytes).unwrap();
    let mut ws = Workspace::open(&dir).unwrap();
    assert!(publish(&mut ws, &Request::List {}, None).is_err());
    assert_eq!(ws.snapshot().target, Some(0));
    assert_eq!(fs::read(&file).unwrap(), bytes);
}

#[test]
fn protocol_never_accepts_remote_coordinates_or_clock_overrides() {
    for text in [
        r#"{"kind":"list","now":0}"#,
        r#"{"kind":"save","revision":0,"row":{"ticket":"x","row":0,"sha":"abc"}}"#,
        r#"{"kind":"visit","revision":0,"id":"x","row":{"ticket":"x","row":0},"path":"other"}"#,
        r#"{"kind":"remove","revision":1,"id":"x","expires":10}"#,
        r#"{"kind":"renew","revision":1,"id":"x"}"#,
    ] {
        assert!(serde_json::from_str::<Request>(text).is_err());
    }
}

#[test]
fn stored_deadlines_and_failed_clock_proofs_block_worker_dispatch_after_reopen() {
    let now = Clock::default().observe(0).unwrap().high_water_ms;
    for (created, expected) in [
        (now - 2 * clock::TTL_MS, Status::Expired),
        (now + clock::TTL_MS, Status::Clock),
    ] {
        let tmp = tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap().join("profile");
        let mut ws = Workspace::open(&dir).unwrap();
        let c = entry(&dir.join("Map"));
        ws.register(0, vec![c.clone()]).unwrap();
        ws.apply(1, Action::Open { repo: 0 }).unwrap();
        let proof = Key::new(&anchor(), &c).unwrap();
        let mut stored = Bookmarks::default();
        stored
            .apply(&save(0), Some(proof.clone()), &sample(created))
            .unwrap();
        let id = stored.marks[0].id.clone();
        ws.set_bookmarks(stored).unwrap();
        drop(ws);
        let mut ws = Workspace::open(&dir).unwrap();
        assert!(preflight(&mut ws, &visit(&id), &proof).is_err());
        drop(ws);
        let mut ws = Workspace::open(&dir).unwrap();
        let listed = publish(&mut ws, &Request::List {}, None).unwrap();
        assert_eq!(listed.marks[0].status, expected);
        assert_eq!(listed.marks[0].expires, created + clock::TTL_MS);
        assert_eq!(listed.revision, 1);
        assert_eq!(ws.snapshot().revision, 2);
        let removed = publish(&mut ws, &Request::Remove { revision: 1, id }, None).unwrap();
        assert_eq!(removed.result, "removed");
        assert!(removed.marks.is_empty());
    }
}

#[test]
fn no_profile_authority_in_other_roles_or_secondary_window() {
    let standard: Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let permitted = |config: &Value| {
        config["app"]["security"]["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|cap| {
                cap["permissions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p == "commit-bookmarks")
            })
            .map(|cap| cap["windows"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(permitted(&standard), vec![serde_json::json!(["primary"])]);
    for config in [
        include_str!("../../branch-manager-config.json"),
        include_str!("../../fetch-config.json"),
        include_str!("../../selected-config.json"),
        include_str!("../../work-changes-config.json"),
        include_str!("../../writer-config.json"),
    ] {
        assert!(permitted(&serde_json::from_str(config).unwrap()).is_empty());
    }
    assert_eq!(
        crate::BOOKMARKS,
        !cfg!(any(
            feature = "manager-branches",
            feature = "fetch-practice",
            feature = "selected-files-lab",
            feature = "organizer-changes",
            feature = "workspace-write-lab"
        ))
    );
}
