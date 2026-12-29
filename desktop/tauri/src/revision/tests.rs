use super::*;
use serde_json::{json, Value};

fn source() -> Anchor {
    Anchor {
        repo: 3,
        identity: "private identity".into(),
        scope: "refs/heads/other".into(),
        snapshot: "b".repeat(64),
        offset: 100,
        selection: "a".repeat(40),
        branch: Some("main".into()),
        head: Some("c".repeat(40)),
    }
}

fn open(mode: Mode) -> Request {
    Request::Open {
        ticket: "log ticket".into(),
        row: 7,
        mode,
    }
}

fn output(plan: &Plan, files: Value) -> Output {
    let files = serde_json::from_value(files).unwrap();
    Output {
        anchor: plan.anchor.clone(),
        action: plan.action.clone(),
        source: "Example".into(),
        snapshot: source().snapshot,
        body: Body::Files(files),
    }
}

fn respond(viewer: &mut Viewer, plan: Plan, files: Value) -> Result<Reply, String> {
    let result = output(&plan, files);
    viewer.publish(plan, result)
}

fn directory() -> Value {
    json!({
        "selection":source().selection, "token":"", "label":"",
        "entries":[
            {"name":"<script>", "token":"3c7363726970743e", "kind":"blob", "mode":"100644", "oid":"d".repeat(40)},
            {"name":"폴더", "token":"ed8fb4eb8d94", "kind":"tree", "mode":"040000", "oid":"e".repeat(40)}
        ],
        "history":[], "text":null, "notice":null, "size":null, "partial":false
    })
}

fn start(viewer: &mut Viewer) -> String {
    let plan = viewer.plan(&open(Mode::Files), Some(source())).unwrap();
    let reply = respond(viewer, plan, directory()).unwrap();
    let display = serde_json::to_value(reply).unwrap();
    assert_eq!(display["entries"][0]["name"], "<script>");
    for private in ["3c7363726970743e", "ed8fb4eb8d94", "private identity"] {
        assert!(!display.to_string().contains(private));
    }
    display["ticket"].as_str().unwrap().to_owned()
}

#[test]
fn renderer_cannot_supply_a_git_path_object_or_comparison() {
    for value in [
        json!({"kind":"open","mode":"files","ticket":"a","row":0,"selection":"HEAD"}),
        json!({"kind":"browse","ticket":"a","index":0,"token":"61"}),
        json!({"kind":"history","ticket":"a","index":0,"path":"file"}),
        json!({"kind":"compare","ticket":"a","index":0,"parent":"b"}),
        json!({"kind":"compare","ticket":"a","index":0,"revision":"HEAD~"}),
        json!({"kind":"shell","args":[]}),
    ] {
        assert!(serde_json::from_value::<Request>(value).is_err());
    }
}

#[test]
fn raw_tokens_and_parent_edges_stay_attached_to_the_displayed_list() {
    let mut viewer = Viewer::default();
    assert!(viewer.plan(&open(Mode::Files), None).is_err());
    let ticket = start(&mut viewer);
    let browse = |index| Request::Browse {
        ticket: ticket.clone(),
        index,
    };
    assert!(Viewer::default().plan(&browse(0), None).is_err());
    assert!(viewer.plan(&browse(2), None).is_err());
    let stale = viewer.plan(&browse(1), None).unwrap();
    assert!(matches!(&stale.action, Action::Tree(token) if token == "ed8fb4eb8d94"));
    assert!(matches!(viewer.plan(&browse(0), None).unwrap().action,
        Action::Blob(token) if token == "3c7363726970743e"));
    let request = Request::History {
        ticket,
        index: Some(0),
    };
    let plan = viewer.plan(&request, None).unwrap();
    let row = |i, parent| {
        json!({
            "revision": source().selection, "parent": parent, "parent_number":i,
            "parent_count":2, "label":"<script>", "subject":"Merge", "status":"M",
            "previous_label":null
        })
    };
    let mut history = directory();
    history["entries"] = json!([]);
    history["token"] = "3c7363726970743e".into();
    history["history"] = json!([row(1, "b".repeat(40)), row(2, "c".repeat(40))]);
    let result = respond(&mut viewer, plan, history).unwrap();
    let ticket = serde_json::to_value(result).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    let compare = |index| Request::Compare {
        ticket: ticket.clone(),
        index,
    };
    assert!(viewer.plan(&request, None).is_err());
    let mut tree = directory();
    tree["token"] = "ed8fb4eb8d94".into();
    assert!(respond(&mut viewer, stale, tree).is_err());
    assert!(viewer.plan(&compare(2), None).is_err());
    assert!(matches!(viewer.plan(&compare(1), None).unwrap().action,
        Action::Diff { token, revision, parent: Some(parent) }
        if token == "3c7363726970743e" && revision == source().selection && parent == "c".repeat(40)));
}

#[test]
fn viewed_head_uses_a_separate_source_and_rejects_a_substituted_reply() {
    let mut viewer = Viewer::default();
    let ticket = start(&mut viewer);
    let head = || open(Mode::Head);
    let plan = viewer.plan(&head(), Some(source())).unwrap();
    let mut bad = output(&plan, directory());
    bad.snapshot = "d".repeat(64);
    assert!(viewer.publish(plan, bad).is_err());
    assert!(viewer
        .plan(&Request::Browse { ticket, index: 0 }, None)
        .is_ok());
    let mut root = directory();
    root["selection"] = source().head.into();
    let plan = viewer.plan(&head(), Some(source())).unwrap();
    let mut good = output(&plan, root);
    good.snapshot = "f".repeat(64);
    let result = viewer.publish(plan, good).unwrap();
    let display = serde_json::to_value(result).unwrap();
    assert_eq!(display["scope"], "HEAD");
    let ticket = display["ticket"].as_str().unwrap().to_owned();
    let follow = viewer
        .plan(&Request::Browse { ticket, index: 0 }, None)
        .unwrap();
    assert_eq!(follow.anchor.selection, source().head.unwrap());
    assert_eq!(follow.anchor.offset, 0);
    assert_eq!(follow.anchor.snapshot, "f".repeat(64));
}

#[test]
fn breadcrumb_splits_only_on_the_slash_byte() {
    // 0x32 0xf0 contains the string "2f", but not a slash.
    let mut viewer = Viewer::default();
    let mut root = directory();
    root["entries"][1]["token"] = "32f0".into();
    let plan = viewer.plan(&open(Mode::Files), Some(source())).unwrap();
    let initial = respond(&mut viewer, plan, root).unwrap();
    let ticket = serde_json::to_value(initial).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut tree = directory();
    tree["entries"][1]["token"] = "32f02f62".into();
    tree["token"] = "32f0".into();
    let plan = viewer
        .plan(&Request::Browse { ticket, index: 1 }, None)
        .unwrap();
    let reply = respond(&mut viewer, plan, tree).unwrap();
    let ticket = serde_json::to_value(reply).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    let plan = viewer
        .plan(&Request::Browse { ticket, index: 1 }, None)
        .unwrap();
    let mut child = directory();
    child["token"] = "32f02f62".into();
    let result = respond(&mut viewer, plan, child).unwrap();
    let ticket = serde_json::to_value(result).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    let ancestor = |depth| Request::Ancestor {
        ticket: ticket.clone(),
        depth,
    };
    assert_eq!(viewer.plan(&ancestor(0), None).unwrap().action.token(), "");
    assert_eq!(
        viewer.plan(&ancestor(1), None).unwrap().action.token(),
        "32f0"
    );
    assert!(viewer.plan(&ancestor(2), None).is_err());
}

#[test]
fn worker_cannot_substitute_the_same_sha_in_another_member_or_another_read() {
    let mut viewer = Viewer::default();
    let plan = viewer.plan(&open(Mode::Files), Some(source())).unwrap();
    let mut other = output(&plan, directory());
    other.anchor.identity = "different checkout".into();
    assert!(viewer.publish(plan, other).is_err());
    let ticket = start(&mut viewer);
    let plan = viewer
        .plan(&Request::Browse { ticket, index: 0 }, None)
        .unwrap();
    let mut file = directory();
    let token = plan.action.token().to_owned();
    file["token"] = token.clone().into();
    let mut mismatch = output(&plan, file);
    mismatch.action = Action::History(token);
    assert!(viewer.publish(plan, mismatch).is_err());
}

fn show_blob(viewer: &mut Viewer, kind: &str, available: bool) -> String {
    show_blob_with_trace(viewer, kind, available, false)
}

fn show_blob_with_trace(viewer: &mut Viewer, kind: &str, available: bool, trace: bool) -> String {
    let mut root = directory();
    root["entries"][0]["kind"] = kind.into();
    let plan = viewer.plan(&open(Mode::Files), Some(source())).unwrap();
    let tree = respond(viewer, plan, root).unwrap();
    let ticket = serde_json::to_value(tree).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(viewer
        .plan(
            &Request::Blame {
                ticket: ticket.clone(),
                range: None
            },
            None
        )
        .is_err());
    let plan = viewer
        .plan(&Request::Browse { ticket, index: 0 }, None)
        .unwrap();
    let blob = json!({"selection":source().selection,"token":plan.action.token(),"label":"file","blame_available":available,
        "trace_available":trace,
        "entries":[],"history":[],"text":"First\nsecond\n","notice":null,"size":13,"partial":false});
    let reply = respond(viewer, plan, blob).unwrap();
    serde_json::to_value(reply).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn trace_requires_an_example_blob_ticket_and_explicit_bounds() {
    let mut viewer = Viewer::default();
    let range = LineRange { first: 2, last: 2 };
    for (kind, available, trace) in [
        ("symlink", true, true),
        ("blob", false, true),
        ("blob", true, false),
    ] {
        let ticket = show_blob_with_trace(&mut viewer, kind, available, trace);
        assert!(viewer
            .plan(&Request::Trace { ticket, range }, None)
            .is_err());
    }
    let ticket = show_blob_with_trace(&mut viewer, "blob", true, true);
    for (first, last) in [(0, 1), (1, 3), (2, 1)] {
        let request = Request::Trace {
            ticket: ticket.clone(),
            range: LineRange { first, last },
        };
        assert!(viewer.plan(&request, None).is_err());
    }
    for invalid in [
        json!({"kind":"trace","ticket":ticket,"range":range,"path":"file"}),
        json!({"kind":"trace","ticket":ticket,"range":range,"token":"41"}),
        json!({"kind":"trace","ticket":ticket,"range":range,"selection":source().selection}),
        json!({"kind":"trace","ticket":ticket,"range":{"first":1,"last":2,"parent":"HEAD"}}),
        json!({"kind":"trace","ticket":ticket,"range":null}),
        json!({"kind":"trace","ticket":ticket}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
}

#[test]
fn trace_binds_the_whole_displayed_text_then_rotates_without_granting_navigation() {
    use sha2::{Digest, Sha256};
    let mut viewer = Viewer::default();
    let ticket = show_blob_with_trace(&mut viewer, "blob", true, true);
    let range = LineRange { first: 2, last: 2 };
    let request = Request::Trace { ticket, range };
    let make = |viewer: &Viewer| {
        let plan = viewer.plan(&request, None).unwrap();
        let trace = range_trace::Trace {
            selection: source().selection,
            token: plan.action.token().into(),
            label: "file".into(),
            range,
            total_lines: 2,
            text_sha256: Some(Sha256::digest(b"First\nsecond\n").into()),
            changes: vec![range_trace::Edge {
                revision: "d".repeat(40),
                parent: None,
            }],
            boundary: Some(range_trace::Boundary::RootCommit),
            available: true,
            notice: "Same path only.".into(),
        };
        let output = Output {
            anchor: source(),
            action: plan.action.clone(),
            source: "Example".into(),
            snapshot: source().snapshot,
            body: Body::Trace(Box::new(trace)),
        };
        (plan, output)
    };
    for bad in 0..12 {
        let (plan, mut out) = make(&viewer);
        let Body::Trace(ref mut result) = out.body else {
            unreachable!()
        };
        match bad {
            0 => result.token = "another".into(),
            1 => result.selection = "b".repeat(40),
            2 => result.total_lines = 3,
            3 => result.range.first = 1,
            4 => result.text_sha256 = Some(Sha256::digest(b"Other\nsecond\n").into()),
            5 => result.changes[0].revision = "0".repeat(40),
            6 => result.boundary = None,
            7 => result.changes[0].parent = Some("d".repeat(40)),
            8 => result.available = false,
            9 => result.label = "elsewhere".into(),
            10 => out.anchor.identity = "another".into(),
            _ => out.snapshot = "stale".into(),
        }
        assert!(viewer.publish(plan, out).is_err());
    }
    let (late, expired) = make(&viewer);
    let (plan, output) = make(&viewer);
    let wire = serde_json::to_value(viewer.publish(plan, output).unwrap()).unwrap();
    assert_eq!(wire["boundary"], "root_commit");
    assert_eq!(wire["changes"][0]["revision"], "d".repeat(40));
    for private in [
        "token",
        "3c7363726970743e",
        "text_sha256",
        "private identity",
        "member_id",
    ] {
        assert!(!wire.to_string().contains(private));
    }
    assert!(viewer.publish(late, expired).is_err());
    assert!(viewer.plan(&request, None).is_err());
    let ticket = wire["ticket"].as_str().unwrap().to_owned();
    assert!(viewer
        .plan(
            &Request::Compare {
                ticket: ticket.clone(),
                index: 0
            },
            None
        )
        .is_err());
    assert!(viewer
        .plan(
            &Request::Blame {
                ticket,
                range: None
            },
            None
        )
        .is_ok());
}

#[test]
fn blame_accepts_only_the_current_regular_blob_and_explicit_bounds() {
    let mut viewer = Viewer::default();
    let linked = show_blob(&mut viewer, "blob", false);
    assert!(viewer
        .plan(
            &Request::Blame {
                ticket: linked,
                range: None
            },
            None
        )
        .is_err());
    let symlink = show_blob(&mut viewer, "symlink", true);
    assert!(viewer
        .plan(
            &Request::Blame {
                ticket: symlink,
                range: None
            },
            None
        )
        .is_err());
    let ticket = show_blob(&mut viewer, "blob", true);
    for bad in [
        json!({"kind":"blame","ticket":ticket,"token":"61","range":null}),
        json!({"kind":"blame","ticket":ticket,"path":"README","range":null}),
        json!({"kind":"blame","ticket":ticket,"selection":source().selection,"range":null}),
        json!({"kind":"blame","ticket":ticket,"range":{"first":1,"last":2,"parent":0}}),
        json!({"kind":"blame","ticket":ticket}),
    ] {
        assert!(serde_json::from_value::<Request>(bad).is_err());
    }
    for (first, last) in [(0, 1), (1, 3), (2, 1)] {
        assert!(viewer
            .plan(
                &Request::Blame {
                    ticket: ticket.clone(),
                    range: Some(LineRange { first, last })
                },
                None
            )
            .is_err());
    }
    assert!(Viewer::default()
        .plan(
            &Request::Blame {
                ticket,
                range: None
            },
            None
        )
        .is_err());
}

#[test]
fn blame_rechecks_visible_text_source_and_range_then_rotates_the_ticket() {
    let mut viewer = Viewer::default();
    let ticket = show_blob(&mut viewer, "blob", true);
    let range = LineRange { first: 2, last: 2 };
    let request = Request::Blame {
        ticket: ticket.clone(),
        range: Some(range),
    };
    let make = |viewer: &Viewer| {
        let plan = viewer.plan(&request, None).unwrap();
        let body = blame::WorkerOutput {
            anchor: source(),
            result: files::blame::Blame {
                selection: source().selection,
                token: plan.action.token().into(),
                label: "file".into(),
                total_lines: Some(2),
                range: Some(range),
                notice: None,
                lines: vec![files::blame::Attribution {
                    line: 2,
                    origin_line: 7,
                    revision: "d".repeat(40),
                    origin_token: "deadbeef".into(),
                    origin_label: "before".into(),
                    author: "Writer".into(),
                    authored_at: 5,
                    text: "second".into(),
                }],
            },
        };
        let out = Output {
            anchor: source(),
            action: plan.action.clone(),
            source: "Example".into(),
            snapshot: source().snapshot,
            body: Body::Blame(Box::new(body)),
        };
        (plan, out)
    };
    for bad in 0..6 {
        let (plan, mut out) = make(&viewer);
        let Body::Blame(ref mut reply) = out.body else {
            unreachable!()
        };
        match bad {
            0 => reply.anchor.identity = "foreign".into(),
            1 => reply.result.token = "some other file".into(),
            2 => reply.result.range = None,
            3 => reply.result.lines[0].text = "working edit".into(),
            4 => reply.result.total_lines = Some(3),
            _ => reply.result.lines[0].revision = "0".repeat(40),
        }
        assert!(viewer.publish(plan, out).is_err());
    }
    let (late, old) = make(&viewer);
    let (plan, out) = make(&viewer);
    let wire = serde_json::to_value(viewer.publish(plan, out).unwrap()).unwrap();
    assert_eq!(wire["kind"], "blame");
    assert_eq!(wire["blame"]["lines"][0]["origin_line"], 7);
    for private in [
        "3c7363726970743e",
        "private identity",
        "deadbeef",
        "origin_token",
        "member_id",
    ] {
        assert!(!wire.to_string().contains(private));
    }
    assert!(viewer.publish(late, old).is_err());
    assert!(viewer.plan(&request, None).is_err());
    let repeat = Request::Blame {
        ticket: wire["ticket"].as_str().unwrap().to_owned(),
        range: None,
    };
    assert!(viewer.plan(&repeat, None).is_ok());
}

#[test]
fn lower_projection_does_not_mint_a_ticket_or_accept_receipt_metadata() {
    let plan = SingleFiles::plan(source(), false);
    let changed = json!({"sha":plan.anchor.selection,"parents":["d".repeat(40)],"files":[{"status":"M","path":"abc"}]});
    let out = Output {
        anchor: plan.anchor.clone(),
        action: Action::Paths,
        snapshot: plan.anchor.snapshot.clone(),
        source: "display".into(),
        body: Body::Paths(serde_json::from_value(changed.clone()).unwrap()),
    };
    let (paths, digest) = SingleFiles::project(&plan, out.clone()).unwrap();
    let mut shown = changed;
    shown["patch"] = Value::Null;
    assert_eq!(serde_json::to_value(paths).unwrap(), shown);
    let mut stale = out.clone();
    stale.anchor.identity = "other member".into();
    assert!(SingleFiles::project(&plan, stale).is_err());
    let mut stale = out.clone();
    stale.snapshot = "different".into();
    assert!(SingleFiles::project(&plan, stale).is_err());
    assert!(Viewer::default().publish(plan, out).is_err());

    let plan = SingleFiles::plan(source(), true);
    let details = |path: &str, verified: bool| Output {
        anchor: plan.anchor.clone(),
        snapshot: plan.anchor.snapshot.clone(),
        action: Action::Details,
        source: "example".into(),
        body: Body::Details(Details {
            sha: plan.anchor.selection.clone(),
            subject: "title".into(),
            tree: "a".repeat(40),
            message: "not sent".into(),
            author: "not sent".into(),
            date: String::new(),
            parents: vec!["d".repeat(40)],
            files: vec![ChangedFile {
                path: path.into(),
                status: "M".into(),
            }],
            patch: "test".into(),
            verified,
        }),
    };
    let (table, proof) = SingleFiles::project(&plan, details("abc", false)).unwrap();
    assert_eq!(digest, proof);
    shown["patch"] = json!("test");
    assert_eq!(serde_json::to_value(table).unwrap(), shown);
    assert_ne!(
        SingleFiles::project(&plan, details("ABC", false))
            .unwrap()
            .1,
        digest
    );
    assert!(SingleFiles::project(&plan, details("abc", true)).is_err());
}
