//! Exercise paired admission through the native writer, including the gap
//! after a real synthetic installation but before the owner's final save.
//! No test calls the shared slot directly or opens a physical sheet.
use super::*;
use std::os::unix::fs::DirBuilderExt;

const TEST: &str = "writer::tests::paired::paired_approval_path";
const PHASE: &str = "SG_WRITER_PAIRED_TEST";

fn child(base: &Path, phase: &str) {
    let scratch = base.join("run-approval");
    let result = Command::new(env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .current_dir(&scratch)
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", base.join("home"))
        .env("XDG_CONFIG_HOME", base.join("xdg"))
        .env("SG_CHANGES_MODE", "native")
        .env("SG_CHANGES_HOME", base.join("home"))
        .env("SG_CHANGES_XDG", base.join("xdg"))
        .env("TMPDIR", &scratch)
        .env("CFFIXED_USER_HOME", &scratch)
        .env(PHASE, phase)
        .output()
        .unwrap();
    eprint!("{}", String::from_utf8_lossy(&result.stderr));
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{phase}"
    );
}

fn workspace_bytes(base: &Path) -> [Vec<u8>; 2] {
    ["profile", "peer"].map(|name| {
        let bytes = fs::read(base.join(name).join("workspace.json")).unwrap();
        let layout: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(layout["tabs"], serde_json::json!([0, 1]));
        assert_eq!(layout["viewing"], 1);
        assert_eq!(layout["target"], 0);
        let drafts = layout["drafts"]["records"].as_array().unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["target"], 0);
        assert_eq!(drafts[0]["message"], MESSAGE);
        bytes
    })
}

#[test]
fn paired_approval_path() {
    if let Ok(phase) = env::var(PHASE) {
        let scratch = env::current_dir().unwrap();
        assert!(scratch.ends_with("run-approval"));
        let base = scratch.parent().unwrap();
        assert!(base.parent().unwrap().ends_with("writer-lab/organizer/v1"));
        let suffix = base
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("local-writer-paired-")
            .unwrap();
        assert_eq!(suffix.len(), 8);
        assert!(suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        let root = base.ancestors().nth(4).unwrap();
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("writer-gate-"));
        prepare(&base.join("profile"), false).unwrap();
        match phase.as_str() {
            "interrupt" => interrupt(base),
            "recover" => resume(base),
            "release-gap" => release_gap(base),
            "check-gap" => check_gap(base),
            _ => panic!("unexpected phase"),
        }
        return;
    }

    run_pair("interrupt", "recover");
}

#[test]
fn missing_release_does_not_authorize_a_retry() {
    run_pair("release-gap", "check-gap");
}

fn run_pair(first: &str, restart: &str) {
    let sandbox = tempfile::Builder::new()
        .prefix("writer-gate-")
        .tempdir()
        .unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    let output = Command::new("/usr/bin/python3")
        .args([
            "-IB",
            "-c",
            concat!(
                "import sys\n",
                "sys.path[:0] = ['tests', '.']\n",
                "import practice\n",
                "from paired_fixture import prepare\n",
                "print(prepare(practice.dogfood_root(), check=False))\n"
            ),
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", &root)
        .env("TMPDIR", &root)
        .env("SUPER_GIT_DOGFOOD_ROOT", &root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let profile = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    let base = profile.parent().unwrap();
    assert!(profile.ends_with("profile"));
    assert_eq!(base.parent().unwrap(), root.join("writer-lab/organizer/v1"));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(base.join("run-approval"))
        .unwrap();
    let garden = base.join("repos/Garden");
    let before = files(&garden);
    child(base, first);
    let saved = workspace_bytes(base);
    assert_eq!(files(&garden), before);
    child(base, restart);
    assert_eq!(files(&garden), before);
    assert_eq!(workspace_bytes(base), saved);
    if env::var_os("SG_KEEP_WRITER_TESTS").as_deref() == Some("1".as_ref()) {
        eprintln!("Synthetic evidence: {}", sandbox.keep().display());
    }
}

// A denial must use a current, otherwise eligible row. A fake snapshot or
// stale row would let a broken scope or peer check pass unnoticed.
fn preview_request(lab: &Lab, action: Kind, name: &str) -> Request {
    let (id, checkout) = lab
        .manager
        .with_write_pin(|m| {
            let id = m.snapshot().target.unwrap();
            Ok((id, m.entry(id).unwrap().clone()))
        })
        .unwrap();
    let changes::Reply::List { rows, snapshot, .. } = changes::workspace(
        &checkout,
        id,
        changes::Request::List {},
        checkout.path.parent(),
    )
    .unwrap() else {
        panic!("missing list")
    };
    let row = rows.iter().position(|row| row.path == name).unwrap();
    Request::Preview {
        action,
        snapshot,
        rows: vec![row],
    }
}

fn blocked(peer: &Lab) {
    assert!(matches!(
        peer.read(Request::State {}),
        Ok(Reply::Blocked { .. })
    ));
    assert!(peer
        .read(preview_request(peer, Kind::Stage, "map.txt"))
        .is_err());
    assert!(peer
        .writer
        .journal
        .lock()
        .unwrap()
        .latest()
        .unwrap()
        .is_none());
}

fn before_approval(base: &Path, owner: &Lab, peer: &Lab) {
    let pin = |repo| {
        owner
            .manager
            .with_write_pin(|model| model.apply(model.snapshot().revision, Action::Pin { repo }))
            .unwrap()
    };
    pin(1);
    assert!(owner
        .read(preview_request(owner, Kind::Stage, "extra.txt"))
        .is_err());
    pin(0);
    assert!(owner
        .read(preview_request(owner, Kind::Commit, "map.txt"))
        .is_err());

    let before = files(base);
    // Contention must fail before prompting, never as a single-profile retry.
    let lock = fs::File::open(base.join("shared/writer-v1.jsonl")).unwrap();
    lock.try_lock().unwrap();
    assert!(peer
        .read(preview_request(peer, Kind::Stage, "map.txt"))
        .is_err());
    drop(lock);
    let review = owner.preview(Kind::Stage, "extra.txt");
    let foreign = peer.preview(Kind::Stage, "extra.txt");
    assert!(peer.read(request(&review)).is_err());
    assert!(peer.read(request(&foreign)).is_err());
    assert!(matches!(
        owner.ask(request(&review), |kind, replace, _, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(!replace);
            false
        }),
        Ok(Reply::Cancelled)
    ));
    assert!(owner.read(request(&review)).is_err());
    assert_eq!(files(base), before);
}

fn approve_extra(kind: Kind, replace: bool, text: String, _stop: Arc<AtomicBool>) -> bool {
    assert_eq!(kind, Kind::Stage);
    assert!(!replace && text.contains("-old\n+new\n"));
    true
}

fn interrupt(base: &Path) {
    let profile = base.join("profile");
    let peer_path = base.join("peer");
    assert!(fs::read_dir(&profile).unwrap().next().is_none());
    assert!(fs::read_dir(&peer_path).unwrap().next().is_none());
    let owner = Lab::open(&profile);
    let peer = Lab::open(&peer_path);
    let atlas = base.join("repos/Atlas");
    let original = files(&atlas);
    before_approval(base, &owner, &peer);

    // While B is deciding, A enters and leaves a reservation without
    // dispatching Git. Only the epoch distinguishes B's stale approval.
    let untouched = files(&peer_path);
    let a = owner.preview(Kind::Stage, "extra.txt");
    let b = peer.preview(Kind::Stage, "extra.txt");
    owner
        .writer
        .cancel_after_intent
        .store(true, Ordering::Release);
    assert!(peer
        .ask(request(&b), |kind, replace, _, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(!replace);
            assert!(matches!(
                owner.ask(request(&a), approve_extra),
                Ok(Reply::Record {
                    outcome: "notApplied",
                    token: None,
                    ..
                })
            ));
            true
        })
        .is_err());
    assert!(peer.read(request(&b)).is_err());
    assert!(owner.read(request(&a)).is_err());
    let attempt = owner
        .writer
        .journal
        .lock()
        .unwrap()
        .latest()
        .unwrap()
        .unwrap();
    assert!(matches!(attempt.outcome.unwrap().proof, Proof::NotApplied));
    assert_eq!(files(&atlas), original);
    assert_eq!(files(&peer_path), untouched);

    eprintln!("Paired approval: stale epoch refused after non-dispatch.");
    let pending = peer.preview(Kind::Stage, "map.txt");
    let stage = owner.preview(Kind::Stage, "extra.txt");
    owner
        .writer
        .interrupt_after_git
        .store(true, Ordering::Release);
    assert!(matches!(
        owner.ask(request(&stage), approve_extra),
        Ok(Reply::Unknown { .. })
    ));
    assert_eq!(git(&atlas, &["show", ":extra.txt"]), b"new\n");
    assert_eq!(git(&atlas, &["show", ":map.txt"]), b"staged\n");
    assert!(owner.read(request(&stage)).is_err());
    assert!(peer.read(request(&pending)).is_err());
    blocked(&peer);
    assert_eq!(files(&peer_path), untouched);
    assert!(owner
        .writer
        .journal
        .lock()
        .unwrap()
        .latest()
        .unwrap()
        .unwrap()
        .outcome
        .is_none());
    eprintln!("Paired approval: owner interrupted after Git, peer blocked.");
}

fn resume(base: &Path) {
    let atlas = base.join("repos/Atlas");
    let installed = files(&atlas);
    let peer_path = base.join("peer");
    let untouched = files(&peer_path);
    let peer = Lab::open(&peer_path);
    blocked(&peer);
    let owner = Lab::open(&base.join("profile"));
    // Without the original completion, identical installed content cannot
    // settle the other profile's hold. Restore only this fixture's receipt.
    let receipt = owner
        .writer
        .journal
        .try_lock()
        .unwrap()
        .latest()
        .unwrap()
        .unwrap()
        .intent
        .id;
    let record = atlas
        .join(".git/super-git-stage")
        .join(format!("attempt-{receipt}.json"));
    let saved = base.join("held-receipt");
    fs::rename(&record, &saved).unwrap();
    let history = files(&base.join("profile"));
    assert!(matches!(
        owner.verify("unknown"),
        Reply::Record {
            outcome: "unknown",
            token: None,
            index: None,
            commit: None,
            tree: None,
            ..
        }
    ));
    blocked(&peer);
    assert_eq!(files(&base.join("profile")), history);
    fs::rename(saved, record).unwrap();
    assert!(matches!(
        owner.verify("unknown"),
        Reply::Record {
            outcome: "verified",
            index: Some(_),
            ..
        }
    ));
    assert_eq!(files(&atlas), installed);
    assert_eq!(files(&peer_path), untouched);
    assert!(matches!(peer.read(Request::State {}), Ok(Reply::Ready)));

    let approved = peer.preview(Kind::Stage, "map.txt");
    assert_eq!(approved.overwrites, ["map.txt"]);
    assert!(matches!(
        peer.ask(request(&approved), |kind, replace, text, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(replace && text.contains("-staged\n+working\n"));
            true
        }),
        Ok(Reply::Record {
            outcome: "verified",
            index: Some(_),
            ..
        })
    ));
    assert!(peer.read(request(&approved)).is_err());
    let (a, attempts, _) = owner.writer.journal.lock().unwrap().page(0, 2).unwrap();
    let (b, peers, _) = peer.writer.journal.lock().unwrap().page(0, 1).unwrap();
    assert_eq!((a, b), (2, 1));
    assert_eq!(attempts[1].intent.paths, ["extra.txt"]);
    assert_eq!(attempts[0].intent.paths, ["extra.txt"]);
    assert_eq!(peers[0].intent.paths, ["map.txt"]);
    assert!(matches!(
        attempts[1].outcome.as_ref().unwrap().proof,
        Proof::NotApplied
    ));
    for attempt in [&attempts[0], &peers[0]] {
        assert!(matches!(
            attempt.outcome.as_ref().unwrap().proof,
            Proof::Staged { .. }
        ));
    }
    for (name, bytes) in [
        ("extra.txt", "new\n"),
        ("map.txt", "working\n"),
        ("guide.md", "guide\n"),
    ] {
        assert_eq!(
            git(&atlas, &["show", &format!(":{name}")]),
            bytes.as_bytes()
        );
        assert_eq!(fs::read(atlas.join(name)).unwrap(), bytes.as_bytes());
    }
    assert_eq!(git(&atlas, &["rev-list", "--count", "HEAD"]), b"1\n");
    assert_eq!(fs::read(atlas.join("메모.txt")).unwrap(), b"note\n");
    eprintln!("Paired approval: recovered without replay, peer staged map.txt.");
}

// The original writer knows that Git did not run, but a restarted process
// cannot complete the shared release by guessing from its local outcome.
fn release_gap(base: &Path) {
    let a = Lab::open(&base.join("profile"));
    let b = Lab::open(&base.join("peer"));
    let before = files(&base.join("repos"));
    let review = a.preview(Kind::Stage, "extra.txt");
    a.writer.cancel_after_intent.store(true, Ordering::Release);
    a.writer
        .interrupt_after_finish
        .store(true, Ordering::Release);
    assert!(matches!(
        a.ask(request(&review), approve_extra),
        Ok(Reply::Unknown { .. })
    ));
    assert!(matches!(
        a.read(Request::State {}),
        Ok(Reply::Blocked { .. })
    ));
    blocked(&b);
    assert_eq!(files(&base.join("repos")), before);
}

fn check_gap(base: &Path) {
    let a = Lab::open(&base.join("profile"));
    let b = Lab::open(&base.join("peer"));
    let before = files(base);
    let last = a
        .writer
        .journal
        .try_lock()
        .unwrap()
        .latest()
        .unwrap()
        .unwrap();
    assert!(matches!(last.outcome.unwrap().proof, Proof::NotApplied));
    assert!(matches!(
        a.read(Request::State {}),
        Ok(Reply::Blocked { .. })
    ));
    assert!(a
        .read(preview_request(&a, Kind::Stage, "extra.txt"))
        .is_err());
    blocked(&b);
    assert_eq!(files(base), before);
}
