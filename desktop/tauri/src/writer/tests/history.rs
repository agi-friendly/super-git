//! Exercise the read-only evidence path against the writer's own receipts.
use super::super::history::{inspect_record, Evidence, Request as HistoryRequest};
use super::*;
use serde_json::Value;
use std::os::unix::fs::DirBuilderExt;

#[test]
fn recorded_evidence_cannot_resolve_or_replay_an_attempt() {
    if let Some(profile) = env::var_os("SG_WRITER_HISTORY_CHILD") {
        let run = env::current_dir().unwrap();
        assert_eq!(run.file_name().unwrap(), "run-history");
        let base = run.parent().unwrap();
        assert_eq!(PathBuf::from(profile), base.join("profile"));
        assert!(fs::read_dir(base.join("profile")).unwrap().next().is_none());
        prepare(&base.join("profile"), false).unwrap();
        exercise(base);
        return;
    }
    let sandbox = tempfile::Builder::new()
        .prefix("writer-history-")
        .tempdir()
        .unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    let setup = Command::new("/usr/bin/python3")
        .args(["-I", "-B", "writer_lab.py", "--fresh", "--setup-only"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", &root)
        .env("SUPER_GIT_DOGFOOD_ROOT", &root)
        .output()
        .unwrap();
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let profile = PathBuf::from(String::from_utf8(setup.stdout).unwrap().trim());
    assert!(profile.starts_with(&root));
    let base = profile.parent().unwrap();
    let scratch = base.join("run-history");
    fs::DirBuilder::new().mode(0o700).create(&scratch).unwrap();
    let result = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "writer::tests::history::recorded_evidence_cannot_resolve_or_replay_an_attempt",
            "--nocapture",
        ])
        .current_dir(&scratch)
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", base.join("home"))
        .env("SG_CHANGES_MODE", "native")
        .env("SG_CHANGES_HOME", base.join("home"))
        .env("SG_CHANGES_XDG", base.join("xdg"))
        .env("XDG_CONFIG_HOME", base.join("xdg"))
        .env("TMPDIR", &scratch)
        .env("CFFIXED_USER_HOME", &scratch)
        .env("SG_WRITER_HISTORY_CHILD", &profile)
        .output()
        .unwrap();
    eprint!("{}", String::from_utf8_lossy(&result.stderr));
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed")
    );
}

fn inspect(lab: &Lab, attempt: &Attempt, cancelled: bool) -> Result<Evidence, String> {
    // Include both checkouts, the draft and the journal seals, even for refusals.
    let base = lab.writer.profile.parent().unwrap();
    let before = files(base);
    let result = inspect_record(
        &lab.writer,
        &lab.manager,
        attempt,
        &AtomicBool::new(cancelled),
    );
    assert_eq!(files(base), before);
    result
}

fn read(lab: &Lab, generation: u64, request: HistoryRequest) -> Result<Value, String> {
    let base = lab.writer.profile.parent().unwrap();
    let before = files(base);
    let reply = lab
        .writer
        .read_history(&lab.manager, &lab.view, &lab.key, generation, request);
    // Publication must release its guard even on a refused or cancelled read.
    assert!(lab.writer.journal.try_lock().is_ok());
    assert_eq!(files(base), before);
    reply.map(|result| serde_json::to_value(result).unwrap())
}

fn newest(page: &Value) -> HistoryRequest {
    HistoryRequest::Inspect {
        ticket: page["ticket"].as_str().unwrap().to_owned(),
        row: 0,
    }
}

fn exercise(base: &Path) {
    let profile = base.join("profile");
    let path = base.join("repos/Atlas");
    let sibling = base.join("repos/Garden");
    let untouched = files(&sibling);
    let lab = Lab::open(&profile);
    let workspace = fs::read(profile.join("workspace.json")).unwrap();
    // A different blob of exactly the same length as the committed file
    // will later stand in for it under the expected loose-object name.
    fs::write(path.join("extra.txt"), b"other!\n").unwrap();
    let stage = lab.preview(Kind::Stage, "extra.txt");
    assert!(matches!(
        lab.ask(request(&stage), |kind, overwrite, _, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(!overwrite);
            true
        }),
        Ok(Reply::Record {
            outcome: "verified",
            index: Some(_),
            ..
        })
    ));
    let latest = || {
        lab.writer
            .journal
            .lock()
            .unwrap()
            .latest()
            .unwrap()
            .unwrap()
    };
    let staged = latest();
    assert!(matches!(inspect(&lab, &staged, false), Ok(Evidence::Stage)));
    assert!(inspect(&lab, &staged, true).is_err());
    let mut wrong = staged.clone();
    wrong.intent.paths = vec!["guide.md".into()];
    assert!(inspect(&lab, &wrong, false).is_err());

    let preview = lab.preview(Kind::Commit, "map.txt");
    lab.writer
        .interrupt_after_git
        .store(true, Ordering::Release);
    assert!(matches!(
        lab.ask(request(&preview), |kind, overwrite, text, _| {
            assert_eq!(kind, Kind::Commit);
            assert!(text.contains(MESSAGE) && !overwrite);
            true
        }),
        Ok(Reply::Unknown { .. })
    ));
    let pending = latest();
    assert!(pending.outcome.is_none());
    assert!(inspect(&lab, &pending, false).is_err());
    let page = read(&lab, 1, HistoryRequest::List { offset: 0 }).unwrap();
    assert_eq!(page["total"], 2);
    assert_eq!(page["rows"][0]["outcome"], "pending");
    assert_eq!(page["rows"][1]["outcome"], "staged");
    let detail = read(&lab, 2, newest(&page)).unwrap();
    assert_eq!(detail["row"]["id"], pending.intent.id);
    assert_eq!(detail["verified"], "recorded");
    assert!(detail["patch"].is_null() && detail["message"].is_null());
    assert!(latest().outcome.is_none());
    // Only the existing Check Record flow may complete the interrupted write.
    let committed = files(&path);
    let Reply::Record {
        outcome: "verified",
        commit: Some(sha),
        ..
    } = lab.verify("unknown")
    else {
        panic!("missing recovered receipt")
    };
    assert_eq!(files(&path), committed);
    assert_eq!(
        git(&path, &["rev-parse", "HEAD"]),
        format!("{sha}\n").as_bytes()
    );
    assert_eq!(git(&path, &["rev-list", "--count", "HEAD"]), b"2\n");
    assert_eq!(git(&path, &["show", "HEAD:map.txt"]), b"staged\n");
    assert_eq!(fs::read(path.join("map.txt")).unwrap(), b"working\n");
    let recorded = latest();
    assert_eq!(recorded.intent.id, pending.intent.id);
    assert!(read(&lab, 3, newest(&page)).is_err());
    let page = read(&lab, 4, HistoryRequest::List { offset: 0 }).unwrap();
    assert_eq!(page["total"], 2);
    let detail = read(&lab, 5, newest(&page)).unwrap();
    assert_eq!(detail["verified"], "commit");
    assert_eq!(detail["row"]["id"], pending.intent.id);
    assert_eq!(detail["row"]["recovered"], true);
    assert_eq!(detail["row"]["commit"], sha);
    assert_eq!(detail["paths"], serde_json::json!(["map.txt"]));
    assert!(read(&lab, 5, newest(&page)).is_err());
    read(&lab, 6, HistoryRequest::Cancel { dismiss: true }).unwrap();
    assert!(read(&lab, 7, newest(&page)).is_err());
    drop(lab);
    let lab = Lab::open(&profile);
    check_commit(&lab, &recorded, &staged);
    assert_eq!(files(&sibling), untouched);
    assert_eq!(fs::read(profile.join("workspace.json")).unwrap(), workspace);
}

fn check_commit(lab: &Lab, recorded: &Attempt, staged: &Attempt) {
    let Evidence::Commit { message, patch, .. } = inspect(lab, recorded, false).unwrap() else {
        panic!("missing commit evidence")
    };
    assert_eq!(message.trim_end(), MESSAGE);
    assert!(patch.contains("-base\n+staged\n"));
    assert!(!patch.contains("+working") && !patch.contains("extra.txt"));
    let denied = |attempt| assert!(inspect(lab, attempt, false).is_err());
    assert!(inspect(lab, recorded, true).is_err());
    let mut wrong = recorded.clone();
    wrong.intent.plan.clone_from(&staged.intent.plan);
    denied(&wrong);
    let mut wrong = recorded.clone();
    wrong.intent.id.clone_from(&staged.intent.id);
    wrong
        .outcome
        .as_mut()
        .unwrap()
        .id
        .clone_from(&staged.intent.id);
    denied(&wrong);
    let mut wrong = recorded.clone();
    wrong.intent.paths = vec!["guide.md".into()];
    denied(&wrong);
    let mut wrong = recorded.clone();
    wrong.outcome.clone_from(&staged.outcome);
    denied(&wrong);
    let mut wrong = recorded.clone();
    wrong.intent.checkout.member_id = "0".repeat(64);
    denied(&wrong);

    let c = &recorded.intent.checkout;
    let base = lab.writer.profile.parent().unwrap();
    let held = base.join("held");
    for lock in [
        "HEAD.lock",
        "index.lock",
        "refs/heads/main.lock",
        "packed-refs.lock",
    ] {
        let path = c.git_dir.join(lock);
        fs::File::create_new(&path).unwrap();
        denied(recorded);
        fs::rename(path, base.join(Uuid::new_v4().to_string())).unwrap();
    }
    let binding = c
        .git_dir
        .join("super-git-commits")
        .join(format!("{}.binding", recorded.intent.plan));
    fs::rename(&binding, &held).unwrap();
    denied(recorded);
    fs::rename(&held, binding).unwrap();
    let head = c.git_dir.join("HEAD");
    fs::rename(&head, &held).unwrap();
    denied(recorded);
    fs::rename(&held, head).unwrap();
    inspect(lab, recorded, false).unwrap();

    let object = |spec: &str| {
        let oid = String::from_utf8(git(&c.path, &["rev-parse", spec])).unwrap();
        let oid = oid.trim();
        c.git_dir.join("objects").join(&oid[..2]).join(&oid[2..])
    };
    assert_eq!(git(&c.path, &["show", ":extra.txt"]), b"other!\n");
    let blob = object("HEAD:map.txt");
    let alternate = object(":extra.txt");
    assert_ne!(blob, alternate);
    fs::rename(&blob, &held).unwrap();
    fs::copy(alternate, &blob).unwrap();
    guard::capture(c).unwrap();
    assert!(environment::verify_objects(&c.path, &AtomicBool::new(false)).is_err());
    denied(recorded);
    let page = read(lab, 1, HistoryRequest::List { offset: 0 }).unwrap();
    // The v1 journal cannot prove that an earlier process recovered this row.
    assert_eq!(page["rows"][0]["recovered"], false);
    let detail = read(lab, 2, newest(&page)).unwrap();
    assert_eq!(detail["verified"], "unavailable");
    assert!(detail["patch"].is_null() && detail["message"].is_null());
    fs::rename(&blob, base.join("mismatched-blob")).unwrap();
    fs::rename(held, blob).unwrap();
    inspect(lab, recorded, false).unwrap();
}
