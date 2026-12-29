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
