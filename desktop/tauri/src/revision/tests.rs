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
        "entries":[],"history":[],"text":"First\nsecond\n","notice":null,"size":13,"partial":false});
    let reply = respond(viewer, plan, blob).unwrap();
    serde_json::to_value(reply).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned()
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
