use super::*;
use serde_json::{json, Value};

fn anchor() -> Anchor {
    Anchor {
        row: revision::Anchor {
            repo: 1,
            identity: "checkout-1".into(),
            scope: "HEAD".into(),
            head: Some("1".repeat(40)),
            branch: Some("main".into()),
            selection: "1".repeat(40),
            snapshot: "a".repeat(64),
            offset: 0,
        },
        rows: vec!["1".repeat(40), "2".repeat(40)],
    }
}

fn first_review() -> Request {
    Request::Compare {
        ticket: "page".into(),
    }
}

fn mark(token: &str) -> Request {
    Request::Mark {
        ticket: "page".into(),
        review: token.into(),
    }
}

fn comparison(plan: &Plan, state: &str) -> Output {
    Output {
        query: digest((&plan.anchor, &plan.action)).unwrap(),
        evidence: Evidence::Compare(Comparison {
            current: Some(Stamp {
                version: 1,
                key: "private key".into(),
                witness: "private witness".into(),
                roots: vec![checkpoint::Root {
                    name: "HEAD".into(),
                    object: "1".repeat(40),
                    tip: "1".repeat(40),
                    symbolic: Some("refs/heads/main".into()),
                }],
            }),
            state: state.into(),
            reason: None,
            new_ids: vec![],
        }),
    }
}

fn review(viewer: &mut Viewer, saved: &State) -> String {
    let plan = viewer.plan(&first_review(), anchor(), saved).unwrap();
    let output = comparison(
        &plan,
        if *saved == State::default() {
            "unset"
        } else {
            "current"
        },
    );
    let (reply, next) = viewer.publish(plan, output, saved).unwrap();
    assert!(next.is_none());
    let web = serde_json::to_value(reply).unwrap();
    for field in ["private key", "private witness", "checkout-1"] {
        assert!(!web.to_string().contains(field));
    }
    web["review"].as_str().unwrap().to_owned()
}

#[test]
fn renderer_cannot_supply_history_checkout_saved_proof_or_commands() {
    for extra in [
        "sha",
        "scope",
        "rows",
        "member_id",
        "path",
        "cursor",
        "baseline",
        "witness",
        "args",
    ] {
        let mut value = json!({"kind":"compare","ticket":"page"});
        value[extra] = "test".into();
        assert!(serde_json::from_value::<Request>(value).is_err());
    }
    let raw = json!({"kind":"paths","ticket":"page","prefixes":["src","한 글"]});
    assert!(serde_json::from_value::<Request>(raw).unwrap().is_paths());
}

#[test]
fn only_fresh_confirmation_returns_a_new_local_record() {
    let state = State::default();
    let mut viewer = Viewer::default();
    let token = review(&mut viewer, &state);
    assert!(Viewer::default()
        .plan(&mark(&token), anchor(), &state)
        .is_err());
    let plan = viewer.plan(&mark(&token), anchor(), &state).unwrap();
    let output = comparison(&plan, "unset");
    let (reply, next) = viewer.publish(plan, output, &state).unwrap();
    let next = next.unwrap();
    assert_ne!(next, state);
    next.validate().unwrap();
    let web = serde_json::to_value(reply).unwrap();
    assert_eq!(web["state"], "current");
    assert_eq!(web["review"], Value::Null);
    assert!(viewer.plan(&mark(&token), anchor(), &state).is_err());
    let token = review(&mut viewer, &next);
    let request = Request::Forget {
        ticket: "page".into(),
        review: token,
    };
    let plan = viewer.plan(&request, anchor(), &next).unwrap();
    let output = comparison(&plan, "current");
    let (reply, cleared) = viewer.publish(plan, output, &next).unwrap();
    assert_eq!(serde_json::to_value(reply).unwrap()["state"], "unset");
    assert_eq!(cleared.unwrap(), state);

    let mut data = serde_json::to_value(&next).unwrap();
    data["entries"][0]["stamp"]["key"] = "different".into();
    assert!(serde_json::from_value::<State>(data)
        .unwrap()
        .validate()
        .is_err());
}

#[test]
fn recheck_refuses_slot_ticket_and_reachability_changes() {
    let state = State::default();
    let mut viewer = Viewer::default();
    for field in ["identity", "scope", "branch", "head", "snapshot"] {
        let token = review(&mut viewer, &state);
        let mut data = serde_json::to_value(anchor()).unwrap();
        data["row"][field] = "replaced".into();
        assert!(viewer
            .plan(&mark(&token), serde_json::from_value(data).unwrap(), &state)
            .is_err());
    }
    let token = review(&mut viewer, &state);
    let wrong = Request::Mark {
        ticket: "different".into(),
        review: token.clone(),
    };
    assert!(viewer.plan(&wrong, anchor(), &state).is_err());
    assert!(viewer.plan(&mark(&token), anchor(), &state).is_err());
    let token = review(&mut viewer, &state);
    let plan = viewer.plan(&mark(&token), anchor(), &state).unwrap();
    let mut output = comparison(&plan, "unset");
    let Evidence::Compare(result) = &mut output.evidence else {
        unreachable!()
    };
    result.current.as_mut().unwrap().roots[0].tip = "3".repeat(40);
    assert!(viewer.publish(plan, output, &state).is_err());
}

#[test]
fn wrong_order_or_query_cannot_be_attached_to_a_page() {
    let mut viewer = Viewer::default();
    let state = State::default();
    let request = Request::Paths {
        ticket: "page".into(),
        prefixes: vec!["src".into()],
    };
    let plan = viewer.plan(&request, anchor(), &state).unwrap();
    let output = Output {
        query: digest((&plan.anchor, &plan.action)).unwrap(),
        evidence: Evidence::Paths(
            anchor()
                .rows
                .into_iter()
                .rev()
                .map(|sha| Match {
                    sha,
                    matches: vec![],
                    matched_count: 0,
                    error: None,
                })
                .collect(),
        ),
    };
    assert!(viewer.publish(plan, output, &state).is_err());
    let plan = viewer.plan(&first_review(), anchor(), &state).unwrap();
    let mut output = comparison(&plan, "unset");
    output.query = "other page".into();
    assert!(viewer.publish(plan, output, &state).is_err());
}

#[test]
fn two_reviews_cannot_silently_overwrite_one_another() {
    let old = State::default();
    let mut one = Viewer::default();
    let mut two = Viewer::default();
    let a = mark(&review(&mut one, &old));
    let b = mark(&review(&mut two, &old));
    let plan = one.plan(&a, anchor(), &old).unwrap();
    let output = comparison(&plan, "unset");
    let stale = two.plan(&b, anchor(), &old).unwrap();
    let stale_output = comparison(&stale, "unset");
    let (_, new) = one.publish(plan, output, &old).unwrap();
    assert!(two.publish(stale, stale_output, &new.unwrap()).is_err());
}

#[test]
fn the_compare_worker_answer_cannot_double_as_a_save_recheck() {
    let state = State::default();
    let mut viewer = Viewer::default();
    let plan = viewer.plan(&first_review(), anchor(), &state).unwrap();
    let preview = comparison(&plan, "unset");
    let (reply, _) = viewer.publish(plan, preview.clone(), &state).unwrap();
    let web = serde_json::to_value(reply).unwrap();
    let plan = viewer
        .plan(&mark(web["review"].as_str().unwrap()), anchor(), &state)
        .unwrap();
    assert!(viewer.publish(plan, preview, &state).is_err());
}
