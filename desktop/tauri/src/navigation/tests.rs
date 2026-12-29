use super::*;
use crate::session::View;
use serde_json::json;

fn catalog() -> [Repository; 1] {
    [Repository {
        id: 0,
        name: "Example".into(),
        branch: Some("main".into()),
        head: Some(format!("{:040x}", 0)),
        identity: "private".into(),
        available: true,
        reason: None,
    }]
}

fn open(scope: &str) -> Action {
    Action::Open {
        repo: 0,
        scope: scope.to_owned(),
    }
}

fn page(offset: usize) -> Page {
    let id = |n: usize| format!("{n:040x}");
    let ids = |n: usize| if n == 199 { vec![] } else { vec![id(n + 1)] };
    let commits = (offset..offset + 100)
        .map(|n| {
            json!({
                "sha":id(n),"parents":ids(n),"subject":"a","author":"b","committer":"c",
                "authored_at":"","committed_at":"","timestamp":0,"date":""
            })
        })
        .collect::<Vec<_>>();
    serde_json::from_value(json!({
        "repo":0,"identity":"private","scope":"HEAD","snapshot":"s","head":id(0),
        "branch":"main","offset":offset,"shallow":false,"commits":commits,
        "refs":[{"kind":"local","name":"refs/heads/main","tip":id(0),"object":id(0),"subject":"a"}],
        "next":(offset==0).then_some(100),"next_sha":(offset==0).then(||id(100)),
        "next_parents":(offset==0).then(||ids(100))
    }))
    .unwrap()
}

fn start(nav: &mut Navigation) -> String {
    let req = nav.plan(&open("HEAD"), &catalog()).unwrap();
    let reply = nav.publish(&req, page(0), &catalog()[0], "public").unwrap();
    assert_eq!(reply.page.identity, "public");
    reply.ticket
}

#[test]
fn exact_scopes_and_native_only_cursors() {
    let mut nav = Navigation::default();
    for raw in [
        json!({"kind":"exec","args":["log"]}),
        json!({"kind":"open","scope":"HEAD","repo":0,"path":"."}),
        json!({"kind":"next","ticket":"x","cursor":{}}),
        json!({"kind":"next","ticket":"x","offset":100}),
    ] {
        assert!(serde_json::from_value::<Action>(raw).is_err());
    }
    let main = open("refs/heads/main");
    assert!(nav.plan(&main, &catalog()).is_err());
    let ticket = start(&mut nav);
    assert!(nav.plan(&main, &catalog()).is_ok());
    for scope in [
        "refs/heads/main^",
        "refs/heads/Main",
        "HEAD@{1}",
        "refs/heads/other",
    ] {
        assert!(nav.plan(&open(scope), &catalog()).is_err());
    }
    let action = Action::Next { ticket };
    assert_eq!(nav.plan(&action, &catalog()).unwrap().offset, 100);
    assert!(Navigation::default().plan(&action, &catalog()).is_err());
    start(&mut nav);
    assert!(nav.plan(&action, &catalog()).is_err());
}

#[test]
fn both_sha_and_ordered_parent_witnesses_required() {
    let mut nav = Navigation::default();
    let ticket = start(&mut nav);
    let next = nav.plan(&Action::Next { ticket }, &catalog()).unwrap();
    let page2 = page(100);
    let mut bad = page2.clone();
    bad.commits[0].parents.push("wrong parent".into());
    let mut replaced = page2.clone();
    replaced.identity = "different".into();
    let mut shifted = page2.clone();
    shifted.snapshot = "other".into();
    let mut swapped = page2.clone();
    swapped.commits[0].sha = "other".into();
    for invalid in [bad, replaced, shifted, swapped] {
        assert!(nav
            .publish(&next, invalid, &catalog()[0], "public")
            .is_err());
    }
    let right = nav.publish(&next, page2, &catalog()[0], "public").unwrap();
    let previous = nav
        .plan(
            &Action::Previous {
                ticket: right.ticket,
            },
            &catalog(),
        )
        .unwrap();
    let mut wrong = page(0);
    wrong.next_parents = Some(vec![]);
    assert!(nav
        .publish(&previous, wrong, &catalog()[0], "public")
        .is_err());
}

#[test]
fn canceled_delivery_of_same_page_preserves_reading_position() {
    let mut nav = Navigation::default();
    let ticket = start(&mut nav);
    let newest = nav
        .plan(
            &Action::Newest {
                ticket: ticket.clone(),
            },
            &catalog(),
        )
        .unwrap();
    let discarded = nav
        .publish(&newest, page(0), &catalog()[0], "public")
        .unwrap();
    assert_eq!(discarded.ticket, ticket);
    assert!(nav.plan(&Action::Next { ticket }, &catalog()).is_ok());
}

#[test]
fn revocation_is_ordered_and_local_even_on_reopen() {
    let a = View::default();
    let b = View::default();
    let key = a.begin().unwrap();
    let other = b.begin().unwrap();
    let read = |k: &str, n| a.schedule(k, n, &open("HEAD"), &catalog());
    assert!(read(&other, 1).is_err());
    a.cancel(&key, 2).unwrap();
    assert!(read(&key, 2).is_err());
    assert!(read(&key, 1).is_err());
    let old = read(&key, 3).unwrap();
    let _new = read(&key, 4).unwrap();
    let source = crate::worker::Source::Folder("not-a-path".into());
    assert_eq!(
        old.run(&a, &source, &catalog()[0], "").err().as_deref(),
        Some(CANCELED)
    );
    assert!(b.schedule(&other, 1, &open("HEAD"), &catalog()).is_ok());
    a.close();
    let fresh = a.begin().unwrap();
    assert!(read(&key, 5).is_err());
    let pending: Vec<_> = (1..8).map(|n| read(&fresh, n).unwrap()).collect();
    assert!(read(&fresh, 8).is_err());
    drop(pending);
    assert!(read(&fresh, 9).is_ok());
}

#[test]
fn single_path_projection_checks_live_page_and_rejects_shallow_boundary() {
    let mut nav = Navigation::default();
    let ticket = start(&mut nav);
    let anchor = nav.single_anchor(&ticket, 99).unwrap();
    assert_eq!(anchor.selection, format!("{:040x}", 99));
    assert!(nav.single_anchor(&ticket, 100).is_err());
    let peer = start(&mut Navigation::default());
    assert!(nav.single_anchor(&peer, 0).is_err());
    let new_ticket = start(&mut nav);
    assert!(nav.single_anchor(&ticket, 99).is_err());
    assert_eq!(anchor, nav.single_anchor(&new_ticket, 99).unwrap());
    let mut boundary = page(0);
    boundary.shallow = true;
    let req = nav.plan(&open("HEAD"), &catalog()).unwrap();
    let latest = nav
        .publish(&req, boundary, &catalog()[0], "public")
        .unwrap();
    assert!(nav.single_anchor(&latest.ticket, 0).is_err());
}
