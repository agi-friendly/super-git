use super::*;
use crate::{changes::candidate::Reason, reader::Checkout, workspace::Action};
use std::path::Path;
use super_git_core::git::log::FileChange;

const SNAPSHOT: &str = "listed-status";
const TEXT: &str = "Review the staged version\n한글";

fn fixture(dir: &Path) -> (Workspace, Repository) {
    let mut model = Workspace::open(dir).unwrap();
    let entries = ["A", "B"]
        .into_iter()
        .enumerate()
        .map(|(id, name)| Checkout {
            name: name.into(),
            path: dir.join(name),
            git_dir: dir.join(name).join(".git"),
            branch: "main".into(),
            family: format!("sha256:{id:064x}"),
            instance: format!("sha256:{id:064x}"),
            member_id: format!("sha256:{id:064x}"),
            identity: format!("{id:064x}"),
            main: true,
            scope: None,
        })
        .collect();
    model.register(0, entries).unwrap();
    model.apply(1, Action::Open { repo: 0 }).unwrap();
    model.apply(2, Action::Open { repo: 1 }).unwrap();
    let state = model.snapshot();
    assert_eq!((state.target, state.viewing), (Some(0), Some(1)));
    let pin = Repository {
        id: 0,
        name: "A".into(),
        identity: model.entry(0).unwrap().identity.clone(),
        head: Some("c".repeat(40)),
        branch: Some("main".into()),
        available: true,
        reason: None,
    };
    (model, pin)
}

fn save(model: &mut Workspace, pin: &Repository, text: &str) {
    let current = model.draft(Some(pin), DraftRequest::Open {}).unwrap();
    let request = DraftRequest::Save {
        token: current.revision_proof().into(),
        message: text.into(),
    };
    model.draft(Some(pin), request).unwrap();
}

fn remember(model: &mut Workspace, pin: &Repository) -> CandidateList {
    let list = changes::Reply::List {
        name: pin.name.clone(),
        head: pin.head.clone(),
        branch: pin.branch.clone(),
        snapshot: SNAPSHOT.into(),
        rows: vec![FileChange {
            path: "note.txt".into(),
            original: None,
            index: 'M',
            worktree: 'M',
            conflict: false,
        }],
    };
    let revision = model.snapshot().revision;
    CandidateList::remember(model, revision, pin, &list).unwrap()
}

fn reply(pin: &Repository, message: Option<String>) -> changes::Reply {
    changes::Reply::Candidate {
        row: 0,
        snapshot: SNAPSHOT.into(),
        head: pin.head.clone(),
        branch: pin.branch.clone(),
        message,
        assessment: Assessment::Limited {
            reason: Reason::Boundary,
            blob: "d".repeat(40),
            patch: "staged".into(),
            remaining: vec![],
            excluded: vec!["note.txt".into()],
            excluded_patch: "working".into(),
        },
    }
}

#[test]
fn list_requires_exact_target_layout_row_and_saved_draft_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut model, pin) = fixture(&tmp.path().canonicalize().unwrap().join("profile"));
    save(&mut model, &pin, TEXT);
    let list = remember(&mut model, &pin);
    let rev = model.snapshot().revision;
    list.check(&mut model, rev, &pin, SNAPSHOT, 0).unwrap();
    let other = Repository {
        id: 1,
        ..pin.clone()
    };
    let replaced = Repository {
        identity: "e".repeat(64),
        ..pin.clone()
    };
    for (revision, target, snapshot, row) in [
        (rev, &other, SNAPSHOT, 0),
        (rev, &replaced, SNAPSHOT, 0),
        (rev + 1, &pin, SNAPSHOT, 0),
        (rev, &pin, "different", 0),
        (rev, &pin, SNAPSHOT, 1),
    ] {
        assert!(list
            .check(&mut model, revision, target, snapshot, row)
            .is_err());
    }
    // Restoring identical text does not restore the saved draft revision.
    save(&mut model, &pin, "intermediate");
    save(&mut model, &pin, TEXT);
    assert_eq!(model.snapshot().revision, rev);
    assert!(list.check(&mut model, rev, &pin, SNAPSHOT, 0).is_err());
}

#[test]
fn only_the_host_can_attach_the_pinned_saved_message() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut model, pin) = fixture(&tmp.path().canonicalize().unwrap().join("profile"));
    let list = remember(&mut model, &pin);
    assert!(matches!(
        list.finish(&mut model, &pin, 0, reply(&pin, None)).unwrap(),
        changes::Reply::Candidate {
            assessment: Assessment::Blocked {
                reason: Reason::Draft
            },
            message: None,
            ..
        }
    ));
    save(&mut model, &pin, TEXT);
    let list = remember(&mut model, &pin);
    assert!(list
        .finish(&mut model, &pin, 0, reply(&pin, Some(TEXT.into())))
        .is_err());
    assert!(list.finish(&mut model, &pin, 1, reply(&pin, None)).is_err());
    assert!(matches!(
        list.finish(&mut model, &pin, 0, reply(&pin, None)).unwrap(),
        changes::Reply::Candidate {
            assessment: Assessment::Limited { .. },
            message: Some(text),
            ..
        } if text == TEXT
    ));
}

#[test]
fn reopening_retains_the_saved_draft_but_requires_a_new_list() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    let (mut model, pin) = fixture(&dir);
    save(&mut model, &pin, TEXT);
    let view = View::default();
    let old = view.begin().unwrap();
    view.review_state(&old).unwrap().candidate_list = Some(remember(&mut model, &pin));
    view.close();
    drop(model);

    let mut restored = Workspace::open(&dir).unwrap();
    let draft = restored.draft(Some(&pin), DraftRequest::Open {}).unwrap();
    assert_eq!(draft.review_message().unwrap(), Some(TEXT));
    let key = view.begin().unwrap();
    assert!(view.review_state(&old).is_err());
    assert!(view.review_state(&key).unwrap().candidate_list.is_none());
}

#[test]
fn working_review_needs_the_original_rows_pin_and_draft_but_never_returns_a_draft() {
    use changes::{Reply, Request};
    use super_git_core::git::log::working_diff::WorkingEdit;

    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let (mut model, pin) = fixture(&base.join("profile"));
    let (mut peer, peer_pin) = fixture(&base.join("other"));
    save(&mut model, &pin, TEXT);
    save(&mut peer, &peer_pin, TEXT);
    let list = remember(&mut model, &pin);
    let revision = model.snapshot().revision;
    let request = |rows| Request::Working {
        snapshot: SNAPSHOT.into(),
        rows,
    };
    let check = |model: &mut Workspace, pin: &Repository, rows| {
        list.check_request(model, revision, pin, &request(rows))
    };
    check(&mut model, &pin, vec![0]).unwrap();
    for rows in [vec![], vec![0, 0], vec![0, 1], vec![1]] {
        assert!(check(&mut model, &pin, rows).is_err());
    }
    assert!(check(&mut peer, &peer_pin, vec![0]).is_err());
    let replaced = Repository {
        identity: "e".repeat(64),
        ..pin.clone()
    };
    assert!(check(&mut model, &replaced, vec![0]).is_err());

    let answer = || Reply::Working {
        snapshot: SNAPSHOT.into(),
        rows: vec![0],
        head: pin.head.clone().unwrap(),
        branch: pin.branch.clone().unwrap(),
        files: vec![WorkingEdit {
            path: "note.txt".into(),
            mode: "100644".into(),
            index_blob: "d".repeat(40),
            working_blob: "e".repeat(40),
            patch: "working".into(),
            staged_patch: Some("staged".into()),
        }],
    };
    let response = serde_json::to_value(list.working(&[0], answer()).unwrap()).unwrap();
    for key in ["message", "approval", "plan_id", "token", "execute"] {
        assert!(response.get(key).is_none());
    }
    assert!(list.working(&[0], reply(&pin, None)).is_err());
    for (key, value) in [
        ("snapshot", serde_json::json!("newer")),
        ("rows", serde_json::json!([1])),
        ("files", serde_json::json!([])),
        ("head", serde_json::json!("a".repeat(40))),
        ("branch", serde_json::json!("elsewhere")),
    ] {
        let mut late = response.clone();
        late[key] = value;
        assert!(list
            .working(&[0], serde_json::from_value(late).unwrap())
            .is_err());
    }
    let mut late = response.clone();
    late["files"][0]["staged_patch"] = serde_json::Value::Null;
    assert!(list
        .working(&[0], serde_json::from_value(late).unwrap())
        .is_err());
    let mut late = response;
    late["files"][0]["path"] = "neighbor.txt".into();
    assert!(list
        .working(&[0], serde_json::from_value(late).unwrap())
        .is_err());

    save(&mut model, &pin, "Newer");
    save(&mut model, &pin, TEXT);
    assert!(check(&mut model, &pin, vec![0]).is_err());
}
