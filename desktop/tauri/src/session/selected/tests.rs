use super::*;
use crate::reader::{Page, ReadRequest, Repository};
use serde_json::json;

fn open(nav: &mut Navigation) -> String {
    let repo = Repository {
        id: 7,
        name: "Example".into(),
        branch: Some("main".into()),
        head: Some("a".repeat(40)),
        identity: "private".into(),
        available: true,
        reason: None,
    };
    let request = ReadRequest {
        repo: 7,
        scope: "HEAD".into(),
        snapshot: None,
        offset: 0,
        mode: "page".into(),
    };
    let rows: Vec<_> = ["a", "b"]
        .iter()
        .map(|sha| {
            json!({
                "sha":sha.repeat(40),"parents":[],"subject":"s","author":"b","committer":"c",
                "authored_at":"","committed_at":"","timestamp":0,"date":""
            })
        })
        .collect();
    let page: Page = serde_json::from_value(json!({
        "repo":7,"identity":"private","scope":"HEAD","snapshot":"c".repeat(64),"head":repo.head,
        "branch":"main","offset":0,"shallow":false,"commits":rows,
        "refs":[],"next":null,"next_sha":null,"next_parents":null
    }))
    .unwrap();
    let reply = nav.publish(&request, page, &repo, "public").unwrap();
    serde_json::to_value(reply).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn positions(ticket: &str) -> Vec<Position> {
    vec![
        Position {
            ticket: ticket.to_owned(),
            row: 0,
        },
        Position {
            ticket: ticket.to_owned(),
            row: 1,
        },
    ]
}

#[test]
fn renderer_cannot_select_a_path_or_commit_by_name() {
    for raw in [
        json!({"kind":"inspect","rows":[{"ticket":"a","row":0,"path":"x"}]}),
        json!({"kind":"inspect","rows":[],"sha":"f".repeat(40)}),
        json!({"kind":"diff","ticket":"a","row":0,"token":"abcd"}),
        json!({"kind":"diff","ticket":"a","row":0,"source":7}),
        json!({"kind":"diff","ticket":"a","row":-1}),
    ] {
        assert!(serde_json::from_value::<Request>(raw).is_err());
    }
}

#[test]
fn selection_requires_distinct_live_rows_from_the_owning_window() {
    let mut nav = Navigation::default();
    let ticket = open(&mut nav);
    let rows = positions(&ticket);
    let approved = resolve(&nav, &rows).unwrap();
    assert_eq!(approved[0].repo, 7);
    assert_eq!(approved[1].selection, "b".repeat(40));
    assert!(resolve(&nav, &rows[..1]).is_err());
    assert!(resolve(&nav, &vec![rows[0].clone(); 33]).is_err());
    assert!(resolve(&nav, &[rows[0].clone(), rows[0].clone()]).is_err());
    let mut other = Navigation::default();
    open(&mut other);
    assert!(resolve(&other, &rows).is_err());
    for index in [2, 100, usize::MAX] {
        let mut forged = rows.clone();
        forged[1].row = index;
        assert!(resolve(&nav, &forged).is_err());
    }
    open(&mut nav);
    assert!(resolve(&nav, &rows).is_err());
}

#[test]
fn cancellation_and_reopening_revoke_a_pinned_union() {
    let mut nav = Navigation::default();
    let positions = positions(&open(&mut nav));
    let pending = Arc::default();
    let mut panel = Panel {
        snapshot: Some(Snapshot {
            ticket: "t".into(),
            positions: positions.clone(),
            digest: [11; 32],
            count: 1,
        }),
        ..Panel::default()
    };
    let diff = || Request::Diff {
        ticket: "t".into(),
        row: 0,
    };
    let mut task = panel.prepare(diff(), 1, &nav, &pending).unwrap().unwrap();
    assert_eq!(task.comparison.as_ref().unwrap().digest, [11; 32]);
    panel
        .prepare(Request::Cancel { dismiss: false }, 1, &nav, &pending)
        .unwrap();
    assert!(task.job.cancel.load(std::sync::atomic::Ordering::Acquire));
    assert!(panel.publish(&nav, task, Err("ignored".into())).is_err());
    assert!(panel.prepare(diff(), 1, &nav, &pending).is_err());
    task = panel.prepare(diff(), 2, &nav, &pending).unwrap().unwrap();
    panel
        .prepare(Request::Cancel { dismiss: true }, 1, &nav, &pending)
        .unwrap();
    assert!(!task.job.cancel.load(std::sync::atomic::Ordering::Acquire));
    panel
        .prepare(Request::Cancel { dismiss: true }, 2, &nav, &pending)
        .unwrap();
    assert!(panel.prepare(diff(), 3, &nav, &pending).is_err());
    let queued = panel
        .prepare(Request::Inspect { rows: positions }, 4, &nav, &pending)
        .unwrap()
        .unwrap();
    panel.revoke();
    assert!(queued.job.cancel.load(std::sync::atomic::Ordering::Acquire));
}
