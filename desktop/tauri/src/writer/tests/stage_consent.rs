//! Exercise the real Stage transaction only in a newly issued synthetic pair.
//! The test replaces native sheet answers, never a checkout or journal check.
use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

const TEST: &str = "writer::tests::stage_consent::owner_stage_path";
const PHASE: &str = "SG_STAGE_CONSENT_CHILD";

fn fresh() -> (tempfile::TempDir, PathBuf) {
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
                "sys.path.insert(0, '.')\n",
                "import practice, stage_practice\n",
                "print(stage_practice.prepare(practice.dogfood_root() / 'stage-practice', check=False))\n"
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
    assert!(profile.ends_with("profile"));
    let base = profile.parent().unwrap().to_owned();
    assert_eq!(
        base.parent().unwrap(),
        root.join("stage-practice/writer-lab/organizer/v1")
    );
    fs::DirBuilder::new()
        .mode(0o700)
        .create(base.join("run-approval"))
        .unwrap();
    (sandbox, base)
}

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

fn layouts(base: &Path) -> [Vec<u8>; 2] {
    ["profile", "peer"].map(|name| {
        let bytes = fs::read(base.join(name).join("workspace.json")).unwrap();
        let state: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state["tabs"], serde_json::json!([0, 1]));
        assert_eq!(state["target"], 0);
        assert_eq!(state["viewing"], 1);
        assert!(state.get("drafts").is_none());
        bytes
    })
}

#[test]
fn owner_stage_path() {
    if let Ok(phase) = env::var(PHASE) {
        let scratch = env::current_dir().unwrap();
        assert!(scratch.ends_with("run-approval"));
        let base = scratch.parent().unwrap();
        let parent = base.parent().unwrap();
        assert!(parent.ends_with("stage-practice/writer-lab/organizer/v1"));
        assert!(parent
            .ancestors()
            .nth(4)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("writer-gate-"));
        let suffix = base
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .strip_prefix("local-writer-stage-")
            .unwrap();
        assert_eq!(suffix.len(), 8);
        assert!(suffix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
        let profile = base.join("profile");
        prepare(&profile, false).unwrap();
        if phase != "resume" {
            for dir in [&profile, &base.join("peer")] {
                assert!(fs::read_dir(dir).unwrap().next().is_none());
            }
        }
        let a = Lab::open(&profile);
        if phase == "approve" {
            // A holds the same nonblocking file lock as the dispatcher.
            // Rejection must precede B's workspace, marker and journal.
            let before = files(base);
            let lock = fs::File::open(base.join("shared/writer-v1.jsonl")).unwrap();
            lock.try_lock().unwrap();
            assert!(Writer::session(&base.join("peer"), false).is_err());
            assert_eq!(files(base), before);
            drop(lock);
            let git_lock = base.join("repos/Atlas/.git/index.lock");
            fs::File::create_new(&git_lock).unwrap();
            assert!(Writer::session(&base.join("peer"), false).is_err());
            assert!(fs::read(&git_lock).unwrap().is_empty());
            fs::remove_file(git_lock).unwrap();
            assert_eq!(files(base), before);
            assert!(matches!(a.read(Request::State {}), Ok(Reply::Ready)));
        }
        let b = Lab::open(&base.join("peer"));
        match phase.as_str() {
            "approve" => approve(base, &a, &b),
            "resume" => resume(base, &a, &b),
            "refuse" => refuse(base, a, &b),
            _ => panic!("unexpected phase"),
        }
        return;
    }

    let (sandbox, base) = fresh();
    let garden = base.join("repos/Garden");
    let before = files(&garden);
    child(&base, "approve");
    let saved = layouts(&base);
    assert_eq!(files(&garden), before);
    child(&base, "resume");
    assert_eq!(files(&garden), before);
    assert_eq!(layouts(&base), saved);
    if env::var_os("SG_KEEP_WRITER_TESTS").as_deref() == Some("1".as_ref()) {
        eprintln!("Synthetic evidence: {}", sandbox.keep().display());
    }
}

#[test]
fn invalidated_stage_reviews() {
    let (_sandbox, base) = fresh();
    child(&base, "refuse");
}

fn oid(path: &Path, args: &[&str]) -> String {
    String::from_utf8(git(path, args))
        .unwrap()
        .trim()
        .to_owned()
}

// Keep the writer's cancellation, deadline and revalidation callback.
// Only the answers to the native questions come from the test.
fn ask_stage(
    lab: &Lab,
    review: &Preview,
    decision: impl FnOnce(prompt::Decision<'_>) -> bool,
) -> Result<Reply, String> {
    let id = lab.sequence.get() + 1;
    lab.sequence.set(id);
    lab.writer.handle(
        &lab.manager,
        &lab.view,
        &lab.key,
        id,
        request(review),
        decision,
    )
}

// Bind the decision to the exact public review, private plan and independent
// Git observations. A replacement needs the old staged comparison as well.
fn decide(lab: &Lab, review: &Preview, answers: &[bool]) -> Reply {
    let intent = lab
        .writer
        .owner
        .lock()
        .unwrap()
        .review
        .as_ref()
        .unwrap()
        .intent
        .clone();
    let profile = if lab.writer.profile.ends_with("profile") {
        "A"
    } else {
        "B"
    };
    let name = if profile == "A" {
        "extra.txt"
    } else {
        "map.txt"
    };
    let tree = lab.writer.profile.parent().unwrap().join("repos/Atlas");
    assert_eq!(intent.checkout.path, tree);
    assert_eq!(intent.paths, [name]);
    let head = oid(&tree, &["rev-parse", "HEAD"]);
    let indexed = oid(&tree, &["rev-parse", &format!(":{name}")]);
    let working = oid(&tree, &["hash-object", "--no-filters", "--", name]);
    let index = Sha256::digest(fs::read(tree.join(".git/index")).unwrap());
    ask_stage(lab, review, |decision| {
        let text = &decision.text;
        let replace = decision.replace;
        assert_eq!(decision.action, Kind::Stage);
        assert_eq!(replace, profile == "B");
        for field in [
            format!("Stage Practice · {profile}"),
            tree.display().to_string(),
            format!("HEAD   {head}"),
            format!("Checkout   {}", intent.checkout.member_id),
            format!("Plan   {}", intent.plan),
            format!("Index   {index:x}"),
            "Mode   100644".to_owned(),
            format!("Index blob   {indexed}"),
            format!("Working blob   {working}"),
        ] {
            assert!(text.contains(&field), "missing approval field for {name}");
        }
        assert!(text.contains(&review.patch));
        assert_eq!(text.contains("Current staged changes"), replace);
        if replace {
            assert!(text.contains("-base\n+staged\n"));
            assert!(review.patch.contains("-staged\n+working\n"));
        } else {
            assert!(review.patch.contains("-old\n+new\n"));
        }
        let mut asked = 0;
        let accepted = decision.simulate_with(|final_replacement| {
            assert_eq!(final_replacement, asked == 1);
            let yes = answers[asked];
            asked += 1;
            yes
        });
        // A failed recheck is not evidence that the second question opened.
        assert_eq!(asked, answers.len());
        accepted
    })
    .unwrap()
}

fn approve(base: &Path, a: &Lab, b: &Lab) {
    for lab in [a, b] {
        assert!(matches!(lab.read(Request::State {}), Ok(Reply::Ready)));
    }
    let saved = layouts(base);
    let initial = files(base);
    let untouched = files(&base.join("peer"));
    let first = a.preview(Kind::Stage, "extra.txt");
    assert!(matches!(decide(a, &first, &[false]), Reply::Cancelled));
    assert!(a.read(request(&first)).is_err());
    assert_eq!(files(base), initial);
    eprintln!("Stage Practice: first decision canceled, no attempt.");

    let peer = b.preview(Kind::Stage, "map.txt");
    let review = a.preview(Kind::Stage, "extra.txt");
    a.writer.interrupt_after_git.store(true, Ordering::Release);
    assert!(matches!(decide(a, &review, &[true]), Reply::Unknown { .. }));
    assert!(!a.writer.interrupt_after_git.load(Ordering::Acquire));
    assert!(a.read(request(&review)).is_err());
    assert!(b.read(request(&peer)).is_err());
    assert!(matches!(
        b.read(Request::State {}),
        Ok(Reply::Blocked { .. })
    ));
    assert_eq!(
        git(&base.join("repos/Atlas"), &["show", ":extra.txt"]),
        b"new\n"
    );
    assert_eq!(files(&base.join("peer")), untouched);
    assert_eq!(layouts(base), saved);
}

fn resume(base: &Path, a: &Lab, b: &Lab) {
    let atlas = base.join("repos/Atlas");
    let installed = files(&atlas);
    let installed_index = || {
        let index = fs::read(atlas.join(".git/index")).unwrap();
        format!("{:x}", Sha256::digest(index))
    };
    assert!(matches!(
        b.read(Request::State {}),
        Ok(Reply::Blocked { .. })
    ));
    assert!(matches!(
        a.verify("unknown"),
        Reply::Record {
            outcome: "verified",
            index: Some(index),
            ..
        } if index == installed_index()
    ));
    assert_eq!(files(&atlas), installed);
    assert!(matches!(b.read(Request::State {}), Ok(Reply::Ready)));

    let before = files(base);
    let declined = b.preview(Kind::Stage, "map.txt");
    assert!(matches!(
        decide(b, &declined, &[true, false]),
        Reply::Cancelled
    ));
    assert!(b.read(request(&declined)).is_err());
    assert_eq!(files(base), before);
    eprintln!("Stage Practice: replacement decision canceled, no attempt.");

    let fresh = b.preview(Kind::Stage, "map.txt");
    assert!(matches!(
        decide(b, &fresh, &[true, true]),
        Reply::Record {
            outcome: "verified",
            index: Some(index),
            ..
        } if index == installed_index()
    ));
    let completed = files(base);
    assert!(b.read(request(&fresh)).is_err());
    assert!(matches!(
        b.verify("recorded"),
        Reply::Record {
            outcome: "verified",
            index: Some(index),
            ..
        } if index == installed_index()
    ));
    for (lab, path) in [(a, "extra.txt"), (b, "map.txt")] {
        let (total, attempts, _) = lab.writer.journal.lock().unwrap().page(0, 2).unwrap();
        assert_eq!(total, 1);
        assert_eq!(attempts[0].intent.paths, [path]);
        assert!(matches!(
            attempts[0].outcome.as_ref().unwrap().proof,
            Proof::Staged { .. }
        ));
    }
    assert_eq!(git(&atlas, &["show", ":map.txt"]), b"working\n");
    assert_eq!(git(&atlas, &["show", ":guide.md"]), b"guide\n");
    assert_eq!(git(&atlas, &["rev-list", "--count", "HEAD"]), b"1\n");
    assert_eq!(files(base), completed);
    eprintln!("Stage Practice: both reviewed installations verified, no replay.");
}

// A real, fresh Changes row is important here. A bad snapshot would mask
// missing checks on the operation, the target or the kind of change.
fn denied_preview(lab: &Lab, action: Kind, path: &str) {
    let (id, entry) = lab
        .manager
        .with_write_pin(|m| {
            let id = m.snapshot().target.unwrap();
            Ok((id, m.entry(id).unwrap().clone()))
        })
        .unwrap();
    let changes::Reply::List { rows, snapshot, .. } =
        changes::workspace(&entry, id, changes::Request::List {}, entry.path.parent()).unwrap()
    else {
        panic!("missing current Changes list")
    };
    let row = rows.iter().position(|r| r.path == path).unwrap();
    assert!(lab
        .read(Request::Preview {
            action,
            snapshot,
            rows: vec![row],
        })
        .is_err());
}

fn refuse(base: &Path, mut a: Lab, b: &Lab) {
    let atlas = base.join("repos/Atlas");
    let extra = atlas.join("extra.txt");
    let garden = base.join("repos/Garden");
    let peer = base.join("peer");
    let shared = base.join("shared");
    let (other, idle, ledger) = (files(&garden), files(&peer), files(&shared));
    let git_before = files(&atlas.join(".git"));

    denied_preview(&a, Kind::Commit, "map.txt");
    denied_preview(&a, Kind::Stage, "메모.txt");
    let prior = a.preview(Kind::Stage, "extra.txt");
    let pin = |repo| {
        a.manager
            .with_write_pin(|m| m.apply(m.snapshot().revision, Action::Pin { repo }))
            .unwrap();
    };
    pin(1);
    pin(0);
    assert!(a.read(request(&prior)).is_err());
    pin(1);
    denied_preview(&a, Kind::Stage, "extra.txt");
    pin(0);

    let foreign = a.preview(Kind::Stage, "extra.txt");
    assert!(b.read(request(&foreign)).is_err());
    let next = a.view.begin().unwrap();
    assert!(a.read(request(&foreign)).is_err());
    a.key = next;
    assert!(a.read(request(&foreign)).is_err());
    let old = a.preview(Kind::Stage, "extra.txt");
    let new = a.preview(Kind::Stage, "map.txt");
    assert!(a.read(request(&old)).is_err());
    assert!(a.read(request(&new)).is_err());
    let expired = a.preview(Kind::Stage, "extra.txt");
    a.writer
        .owner
        .lock()
        .unwrap()
        .review
        .as_mut()
        .unwrap()
        .expire();
    assert!(a.read(request(&expired)).is_err());

    let deleted = a.preview(Kind::Stage, "extra.txt");
    let held = base.join("held-extra");
    fs::rename(&extra, &held).unwrap();
    assert!(a.read(request(&deleted)).is_err());
    denied_preview(&a, Kind::Stage, "extra.txt");
    fs::rename(&held, &extra).unwrap();
    let mode = a.preview(Kind::Stage, "extra.txt");
    let original = fs::metadata(&extra).unwrap().permissions();
    fs::set_permissions(&extra, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(a.read(request(&mode)).is_err());
    fs::set_permissions(&extra, original).unwrap();

    // A same-length edit can land while the native decision is open.
    let edited = a.preview(Kind::Stage, "extra.txt");
    assert!(ask_stage(&a, &edited, |decision| {
        assert_eq!(decision.action, Kind::Stage);
        assert!(!decision.replace);
        let accepted = decision.simulate(&[true]);
        if accepted {
            fs::write(&extra, b"alt\n").unwrap();
        }
        accepted
    })
    .is_err());
    assert_eq!(fs::read(&extra).unwrap(), b"alt\n");
    assert!(a.read(request(&edited)).is_err());
    fs::write(&extra, b"new\n").unwrap();
    // An editor changing the mixed file after the first answer must
    // stop the second question itself, before final dispatch validation.
    let map = atlas.join("map.txt");
    let mixed = a.preview(Kind::Stage, "map.txt");
    let mut asked = 0;
    let stopped = ask_stage(&a, &mixed, |decision| {
        assert!(decision.replace);
        decision.simulate_with(|final_replacement| {
            assert!(!final_replacement);
            asked += 1;
            fs::write(&map, b"changed\n").unwrap();
            true
        })
    });
    assert_eq!(asked, 1);
    assert!(matches!(stopped, Err(reason) if reason == STALE));
    assert!(a.read(request(&mixed)).is_err());
    assert_eq!(fs::read(&map).unwrap(), b"changed\n");
    fs::write(&map, b"working\n").unwrap();
    assert_eq!(files(&atlas.join(".git")), git_before);

    // Byte-for-byte identical settings at the same path are not the
    // original profile. Put back the original file before the next review.
    let replaced = a.preview(Kind::Stage, "map.txt");
    let profile = base.join("profile/workspace.json");
    let held = base.join("held-workspace");
    fs::rename(&profile, &held).unwrap();
    fs::copy(&held, &profile).unwrap();
    assert!(a.read(request(&replaced)).is_err());
    fs::rename(&held, &profile).unwrap();

    // Only this disposable pair is disturbed by an outside Git writer.
    // The old map review must not replace that writer's index.
    let drift = a.preview(Kind::Stage, "map.txt");
    git(&atlas, &["add", "--", "extra.txt"]);
    let changed = files(&atlas);
    assert!(a.read(request(&drift)).is_err());
    assert_eq!(files(&atlas), changed);
    assert_eq!(files(&garden), other);
    assert_eq!(files(&shared), ledger);
    assert_eq!(files(&peer), idle);
    assert!(a.writer.journal.lock().unwrap().latest().unwrap().is_none());
}
