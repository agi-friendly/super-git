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
    let approved = Feed::Pinned.resolve(&nav, &rows).unwrap();
    assert_eq!(approved[0].repo, 7);
    assert_eq!(approved[1].selection, "b".repeat(40));
    assert!(Feed::Pinned.resolve(&nav, &rows[..1]).is_err());
    assert!(Feed::Pinned
        .resolve(&nav, &vec![rows[0].clone(); 33])
        .is_err());
    assert!(Feed::Pinned
        .resolve(&nav, &[rows[0].clone(), rows[0].clone()])
        .is_err());
    let mut other = Navigation::default();
    open(&mut other);
    assert!(Feed::Pinned.resolve(&other, &rows).is_err());
    for index in [2, 100, usize::MAX] {
        let mut forged = rows.clone();
        forged[1].row = index;
        assert!(Feed::Pinned.resolve(&nav, &forged).is_err());
    }
    open(&mut nav);
    assert!(Feed::Pinned.resolve(&nav, &rows).is_err());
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
            single: None,
        }),
        ..Panel::default()
    };
    let diff = || Request::Diff {
        ticket: "t".into(),
        row: 0,
    };
    let mut task = panel.prepare(diff(), 1, &nav, &pending).unwrap().unwrap();
    assert!(matches!(&task.action, Action::Diff(c) if c.digest == [11; 32]));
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

#[test]
fn following_only_accepts_current_native_positions_and_numbered_choices() {
    for raw in [
        json!({"kind":"follow","rows":[{"ticket":"t","row":0,"commit":"abc"}]}),
        json!({"kind":"follow","rows":[],"repo":7}),
        json!({"kind":"followdiff","ticket":"t","row":0,"digest":[]}),
        json!({"kind":"followstats","ticket":"t"}),
        json!({"kind":"followstats","ticket":"t","parent":"HEAD"}),
        json!({"kind":"followstats","ticket":"t","parent":null,"token":"raw"}),
        json!({"kind":"followcancel","dismiss":false,"generation":10}),
    ] {
        assert!(serde_json::from_value::<Request>(raw).is_err());
    }
    for raw in [
        json!({"kind":"follow","rows":[{"ticket":"t","row":0}]}),
        json!({"kind":"followdiff","ticket":"t","row":0}),
        json!({"kind":"followstats","ticket":"t","parent":1}),
        json!({"kind":"followcancel","dismiss":true}),
    ] {
        assert!(serde_json::from_value::<Request>(raw).unwrap().feed() == Feed::Follow);
    }
    let mut nav = Navigation::default();
    let rows = positions(&open(&mut nav));
    assert!(Feed::Follow.resolve(&nav, &rows[..1]).is_ok());
    assert!(Feed::Follow.resolve(&nav, &[]).is_err());
    assert!(Feed::Follow
        .resolve(&nav, &vec![rows[0].clone(); 33])
        .is_err());
    assert!(Feed::Follow
        .resolve(&nav, &[rows[0].clone(), rows[0].clone()])
        .is_err());
    open(&mut nav);
    assert!(Feed::Follow.resolve(&nav, &rows[..1]).is_err());
}

fn files(task: &Task, parent_count: usize) -> Output {
    let commits: Vec<_> = task
        .anchors
        .iter()
        .map(|a| {
            json!({
                "commit": a.selection, "source": a.repo, "parent_count":parent_count,
                "parent":(parent_count != 0).then(|| "f".repeat(40)),
                "parent_number":(parent_count != 0).then_some(1),
            })
        })
        .collect();
    Output::Files {
        digest: [9; 32],
        report: serde_json::from_value(json!({
            "sources":[{"source":7,"name":"Example","path":"Example"}],
            "selected":commits,
            "rows":[{"source":7,"id":0,"label":"file","parts":["file"],
                "changes":[{"selected":0,"kind":"modified","counterpart":null}]}]
        }))
        .unwrap(),
    }
}

fn show(panel: &mut Panel, nav: &Navigation, task: Task, parent_count: usize) -> String {
    let output = files(&task, parent_count);
    let Reply::Files { ticket, .. } = panel.publish(nav, task, Ok(output)).unwrap() else {
        panic!("expected a file list")
    };
    ticket
}

#[test]
fn tracking_a_different_row_cannot_revoke_or_borrow_a_pin() {
    let mut nav = Navigation::default();
    let rows = positions(&open(&mut nav));
    let pending = Arc::default();
    let mut reviews = crate::session::reviews::Reviews::default();
    let prepare = |r: &mut crate::session::reviews::Reviews, req: Request, generation| {
        req.feed().panel(r).prepare(req, generation, &nav, &pending)
    };
    let pin = prepare(&mut reviews, Request::Inspect { rows: rows.clone() }, 1)
        .unwrap()
        .unwrap();
    let follow = |index: usize| Request::Follow {
        rows: vec![rows[index].clone()],
    };
    let old = prepare(&mut reviews, follow(0), 1).unwrap().unwrap();
    let new = prepare(&mut reviews, follow(1), 2).unwrap().unwrap();
    assert_eq!(pending.load(Ordering::Acquire), 3);
    assert!(old.job.cancel.load(Ordering::Acquire));
    assert!(!pin.job.cancel.load(Ordering::Acquire));
    let a = show(&mut reviews.selected, &nav, pin, 1);
    let b = show(&mut reviews.follow, &nav, new, 1);
    let late = files(&old, 1);
    assert!(reviews.follow.publish(&nav, old, Ok(late)).is_err());
    assert_eq!(pending.load(Ordering::Acquire), 0);
    let diff = |ticket: String| Request::FollowDiff { ticket, row: 0 };
    let pinned = |ticket: String| Request::Diff { ticket, row: 0 };
    assert!(prepare(&mut reviews, diff(a.clone()), 3).is_err());
    assert!(prepare(&mut reviews, pinned(b.clone()), 2).is_err());
    let left = prepare(&mut reviews, pinned(a.clone()), 2)
        .unwrap()
        .unwrap();
    let right = prepare(&mut reviews, diff(b.clone()), 3).unwrap().unwrap();
    prepare(&mut reviews, Request::FollowCancel { dismiss: true }, 3).unwrap();
    assert!(right.job.cancel.load(Ordering::Acquire));
    assert!(!left.job.cancel.load(Ordering::Acquire));
    assert!(prepare(&mut reviews, diff(b), 4).is_err());
    assert!(prepare(&mut reviews, pinned(a.clone()), 3).is_ok());
    reviews.invalidate();
    assert!(prepare(&mut reviews, pinned(a), 4).is_err());
}

#[test]
fn counts_are_single_only_and_validate_parent_commit_ids_and_row_order() {
    let mut nav = Navigation::default();
    let rows = positions(&open(&mut nav));
    let pending = Arc::default();
    let mut panel = Panel::default();
    let mut next = 2;
    let mut queue = |p: &mut Panel, request| {
        next += 1;
        p.prepare(request, next, &nav, &pending)
    };
    let list = |p: &mut Panel, n: usize, parents, generation| {
        let task = p
            .prepare(
                Request::Follow {
                    rows: rows[..n].to_vec(),
                },
                generation,
                &nav,
                &pending,
            )
            .unwrap()
            .unwrap();
        show(p, &nav, task, parents)
    };
    let both = list(&mut panel, 2, 1, 1);
    let stats = |s: &str, parent| Request::FollowStats {
        ticket: s.to_owned(),
        parent,
    };
    assert!(queue(&mut panel, stats(&both, None)).is_err());
    let one = list(&mut panel, 1, 2, 2);
    assert!(queue(&mut panel, stats(&one, None)).is_err());
    assert!(queue(&mut panel, stats(&one, Some(2))).is_err());
    let read = || stats(&one, Some(1));
    let valid = json!({"commit":"a".repeat(40),"parent":"f".repeat(40),
        "rows":[{"id":0,"added":1,"removed":0}]});
    for wrong in [
        json!({"commit":"b".repeat(40), "parent":valid["parent"], "rows":valid["rows"]}),
        json!({"commit":valid["commit"], "parent":null, "rows":valid["rows"]}),
        json!({"commit":valid["commit"], "parent":valid["parent"], "rows":[]}),
        json!({"commit":valid["commit"], "parent":valid["parent"], "rows":[{"id":1,"added":1,"removed":0}]}),
        json!({"commit":valid["commit"], "parent":valid["parent"], "rows":[{"id":0,"added":null,"removed":0}]}),
    ] {
        let task = queue(&mut panel, read()).unwrap().unwrap();
        let data = Output::Stats(serde_json::from_value(wrong).unwrap());
        assert!(panel.publish(&nav, task, Ok(data)).is_err());
    }
    let task = queue(&mut panel, read()).unwrap().unwrap();
    let raw = Output::Stats(serde_json::from_value(valid.clone()).unwrap());
    let reply = serde_json::to_value(panel.publish(&nav, task, Ok(raw)).unwrap()).unwrap();
    assert_eq!(reply["kind"], "stats");
    assert_eq!(reply["rows"], valid["rows"]);
    assert!(reply.get("digest").is_none());
    let task = queue(&mut panel, read()).unwrap().unwrap();
    let raw = Output::Stats(serde_json::from_value(valid).unwrap());
    open(&mut nav);
    assert!(panel.publish(&nav, task, Ok(raw)).is_err());
}

#[test]
fn standard_union_requires_multiple_native_positions_and_cannot_borrow_stats() {
    use crate::inspection::InspectionRequest;
    let row = json!({"ticket":"window","row":0});
    let other = json!({"ticket":"window","row":1});
    for kind in ["follow", "inspect"] {
        let valid = json!({"kind":"union","selection":{"kind":kind,"rows":[row,other]}});
        let InspectionRequest::Multi(request) = serde_json::from_value(valid.clone()).unwrap()
        else {
            panic!("wrong routing")
        };
        assert!(request.checked().is_ok());
        for key in [
            "args", "owner", "sha", "path", "ref", "digest", "identity", "mode",
        ] {
            let mut forged = valid.clone();
            forged["selection"]["rows"][0][key] = json!("untrusted");
            assert!(serde_json::from_value::<InspectionRequest>(forged).is_err());
        }
        for size in [0, 1, 33] {
            let mut invalid = valid.clone();
            invalid["selection"]["rows"] = json!(vec![row.clone(); size]);
            let request: MultiRequest = serde_json::from_value(invalid).unwrap();
            assert!(request.checked().is_err());
        }
    }
    let forbidden: MultiRequest = serde_json::from_value(json!({
        "kind":"union","selection":{"kind":"followstats","ticket":"not-a-grant","parent":null}
    }))
    .unwrap();
    assert!(forbidden.checked().is_err());
}

#[test]
fn multi_union_follow_and_pin_reject_mixed_or_obsolete_comparisons() {
    let mut nav = Navigation::default();
    let positions = positions(&open(&mut nav));
    let mut reviews = super::super::reviews::Reviews::default();
    let pending = Arc::default();
    let pin = reviews
        .selected
        .prepare(
            Request::Inspect {
                rows: positions.clone(),
            },
            1,
            &nav,
            &pending,
        )
        .unwrap()
        .unwrap();
    let follow = reviews
        .follow
        .prepare(Request::Follow { rows: positions }, 1, &nav, &pending)
        .unwrap()
        .unwrap();
    let left = show(&mut reviews.selected, &nav, pin, 0);
    let right = show(&mut reviews.follow, &nav, follow, 0);
    assert_ne!(left, right);
    assert!(reviews
        .follow
        .prepare(
            Request::FollowDiff {
                ticket: left.clone(),
                row: 0
            },
            2,
            &nav,
            &pending
        )
        .is_err());
    assert!(reviews
        .selected
        .prepare(
            Request::Diff {
                ticket: right.clone(),
                row: 0
            },
            2,
            &nav,
            &pending
        )
        .is_err());
    let diff = reviews
        .selected
        .prepare(
            Request::Diff {
                ticket: left,
                row: 0,
            },
            2,
            &nav,
            &pending,
        )
        .unwrap()
        .unwrap();
    reviews
        .follow
        .prepare(Request::FollowCancel { dismiss: true }, 2, &nav, &pending)
        .unwrap();
    assert!(!diff.job.cancel.load(Ordering::Acquire));
    assert!(reviews
        .follow
        .prepare(
            Request::FollowDiff {
                ticket: right,
                row: 0
            },
            3,
            &nav,
            &pending
        )
        .is_err());
    // The same SHA in a reopened log is owned by a different page grant.
    open(&mut nav);
    let answer = Output::Diff(Diff::Separate {
        reason: "old".into(),
        edges: vec![],
    });
    assert!(reviews.selected.publish(&nav, diff, Ok(answer)).is_err());
}
