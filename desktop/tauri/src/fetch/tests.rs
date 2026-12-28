use super::*;

#[test]
fn no_renderer_credentials_destination_or_decision() {
    for field in [
        "login",
        "token",
        "username",
        "password",
        "credential",
        "url",
        "path",
        "remote",
        "plan_id",
        "approved",
        "execute",
        "targets",
        "refspec",
    ] {
        let mut data = serde_json::json!({"kind":"review","revision":0});
        data[field] = serde_json::Value::Bool(true);
        assert!(serde_json::from_value::<Request>(data).is_err());
    }
    #[cfg(not(feature = "fetch-practice"))]
    assert!(
        serde_json::from_str::<Request>(r#"{"kind":"request","token":"test","group":0}"#).is_err()
    );
}

#[cfg(feature = "fetch-practice")]
#[test]
#[ignore = "requires tests/verify_fetch_transactions.py and disposable local services"]
fn approved_example() {
    use std::cell::Cell;
    use std::{
        env,
        io::{self, Write},
    };
    // This process is the isolated Rust test binary. Neither the shipping
    // executable nor its hidden probe can select the decision closure.
    let case = env::var("SG_FETCH_CASE").unwrap();
    let profile = env::current_dir()
        .unwrap()
        .parent()
        .unwrap()
        .join("profile");
    let (service, manager) = Service::open(&profile, false).expect("fresh practice");
    let view = View::default();
    let key = view.begin().unwrap();
    let counter = Cell::new(0);
    let next = || {
        let value = counter.get() + 1;
        counter.set(value);
        value
    };
    let (index, name) = match case.as_str() {
        "local" | "https" | "denied" => (0, "atlas"),
        "missing" | "redirect" => (2, "beacon"),
        "anonymous" => (1, "comet"),
        _ => panic!("unknown synthetic case"),
    };
    let snapshot = manager.snapshot().unwrap();
    assert_eq!(snapshot.tabs, [0, 1, 2, 3]);
    assert_eq!((snapshot.target, snapshot.viewing), (Some(0), Some(3)));
    let read = |request| {
        service.handle(&manager, &view, &key, next(), request, |_, _| {
            panic!("unapproved decision")
        })
    };
    let review = || {
        let reply = read(Request::Review {
            revision: snapshot.revision,
        })
        .expect("group review");
        let Reply::Review { token, groups, .. } = reply else {
            panic!()
        };
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].members.len(), 2);
        assert!(
            groups.iter().all(|group| group.blocked.is_none()),
            "expected eligible examples"
        );
        let serialized = serde_json::to_string(&groups).unwrap();
        assert!(!serialized.contains("https://") && !serialized.contains("remotes/atlas.git"));
        (token, groups)
    };
    let confirm = |token: String| Request::Confirm {
        token,
        group: index,
    };
    // Use the real owner state and a synthetic job without any transfer.
    // A close may cancel a preflight but must never report an already
    // dispatched update as cancelled.
    if case == "local" {
        let generation = next();
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut owner = service.owner.lock().unwrap();
            owner.key = key.clone();
            owner.generation = generation;
            owner.active = Some(cancel.clone());
        }
        let job = Job {
            service: &service,
            view: &view,
            key: &key,
            cancel: cancel.clone(),
            generation,
        };
        let now = std::time::Instant::now();
        assert!(job
            .dispatch(now - std::time::Duration::from_secs(301))
            .is_err());
        assert!(job.dispatch(now).is_ok());
        assert!(read(Request::Cancel {}).is_err());
        service.revoke();
        assert!(!cancel.load(Ordering::Acquire));
        assert!(job.dispatch(now).is_err());
        drop(job);
        let (old, _) = review();
        let late = service.handle(&manager, &view, &key, next(), confirm(old), |_, _| {
            assert!(matches!(read(Request::Cancel {}), Ok(Reply::Cancelled)));
            true
        });
        assert!(late.is_err());
    }
    let (stale, _) = review();
    assert!(read(Request::Cancel {}).is_ok() && read(confirm(stale)).is_err());
    let (stale, _) = review();
    assert!(read(Request::Confirm {
        token: stale.clone(),
        group: 99
    })
    .is_err());
    assert!(read(confirm(stale)).is_err());
    let (stale, _) = review();
    assert!(read(confirm("other".into())).is_err());
    assert!(read(confirm(stale)).is_err());
    let (stale, _) = review();
    let declined = service
        .handle(
            &manager,
            &view,
            &key,
            next(),
            confirm(stale.clone()),
            |_, _| false,
        )
        .unwrap();
    assert!(matches!(declined, Reply::Cancelled));
    assert!(read(confirm(stale)).is_err());

    let mut receipts = vec![];
    for attempt in 0..if name == "comet" { 2 } else { 1 } {
        let (token, groups) = review();
        assert_eq!(groups[index].previous.is_some(), attempt > 0);
        let reply = service
            .handle(
                &manager,
                &view,
                &key,
                next(),
                confirm(token.clone()),
                |text, stop| {
                    assert!(
                        !stop.load(Ordering::Acquire) && text.contains("refs/remotes/origin/main")
                    );
                    if index == 0 {
                        assert!(text.contains("refs/remotes/origin/review"));
                    }
                    println!("\nSG_FETCH_START {name}");
                    io::stdout().flush().unwrap();
                    true
                },
            )
            .expect("native synthetic approval");
        let Reply::Result { group, receipt } = reply else {
            panic!("result missing")
        };
        assert_eq!(group, index);
        receipts.push(receipt);
        assert!(read(confirm(token)).is_err());
        assert_eq!(manager.snapshot().unwrap().tabs, snapshot.tabs);
        assert_eq!(manager.snapshot().unwrap().target, snapshot.target);
        assert_eq!(manager.snapshot().unwrap().viewing, snapshot.viewing);
    }
    println!(
        "\nSG_FETCH_REPORT {}",
        serde_json::to_string(&receipts).unwrap()
    );
}
