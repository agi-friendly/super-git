//! Use the actual sealed writer once, then restart in another process.
//! The peer has a separate Workspace and empty journal. It is never a writer.
use super::*;
use crate::writer::journal::shared::{Slot, State};
use std::os::unix::fs::DirBuilderExt;

const TEST: &str = "writer::tests::profiles::paired_stage_recovery";
const CHILD: &str = "SG_STAGE_PAIR_TEST";

fn child(base: &Path, phase: &str) {
    let scratch = base.join("run-pair");
    let out = Command::new(env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env_clear()
        .current_dir(&scratch)
        .env("PATH", "/usr/bin")
        .env("HOME", base.join("home"))
        .env("SG_CHANGES_HOME", base.join("home"))
        .env("XDG_CONFIG_HOME", base.join("xdg"))
        .env("SG_CHANGES_XDG", base.join("xdg"))
        .env("TMPDIR", &scratch)
        .env("CFFIXED_USER_HOME", &scratch)
        .env("SG_CHANGES_MODE", "native")
        .env(CHILD, phase)
        .output()
        .unwrap();
    eprint!("{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{phase}"
    );
}

#[test]
fn paired_stage_recovery() {
    if let Ok(phase) = env::var(CHILD) {
        let scratch = env::current_dir().unwrap();
        assert!(scratch.ends_with("run-pair"));
        let base = scratch.parent().unwrap();
        assert!(base.parent().unwrap().ends_with("writer-lab/organizer/v1"));
        assert!(base
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("local-writer-"));
        let profile = base.join("profile");
        prepare(&profile, false).unwrap();
        match phase.as_str() {
            "reserve" => {
                assert!(fs::read_dir(&profile).unwrap().next().is_none());
                interrupt(base);
            }
            "peer" => {
                let (model, journal) = peer(base);
                let gate = Slot::acquire(&base.join("shared"), model.entry(0).unwrap()).unwrap();
                assert_eq!(gate.state(&model, &journal).unwrap(), State::PeerPending);
                assert!(journal.latest().unwrap().is_none());
                eprintln!("A fresh peer sees the unfinished transaction without reading the owner journal.");
            }
            "recover" => recover_once(base),
            "locked" => {
                let file = fs::File::open(base.join("shared/writer-v1.jsonl")).unwrap();
                assert!(matches!(
                    file.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                eprintln!("A second process refused the held reservation lock.");
            }
            _ => panic!("unknown phase"),
        }
        return;
    }

    let sandbox = tempfile::Builder::new()
        .prefix("writer-gate-")
        .tempdir()
        .unwrap();
    let root = sandbox.path().canonicalize().unwrap();
    let profile = fresh_profile(&root);
    let base = profile.parent().unwrap();
    fs::DirBuilder::new()
        .mode(0o700)
        .create(base.join("run-pair"))
        .unwrap();
    let other = base.join("repos/Garden");
    let sibling = files(&other);
    child(base, "reserve");
    let a = files(&profile);
    let b = files(&base.join("peer"));
    let repositories = files(&base.join("repos"));
    let shared = files(&base.join("shared"));
    child(base, "peer");
    assert_eq!(a, files(&profile));
    assert_eq!(b, files(&base.join("peer")));
    assert_eq!(shared, files(&base.join("shared")));
    child(base, "recover");
    assert_eq!(b, files(&base.join("peer")));
    assert_eq!(sibling, files(&other));
    assert_eq!(repositories, files(&base.join("repos")));
    if env::var_os("SG_KEEP_WRITER_TESTS").as_deref() == Some("1".as_ref()) {
        eprintln!("Synthetic evidence: {}", sandbox.keep().display());
    }
}

fn peer(base: &Path) -> (Workspace, Journal) {
    let path = base.join("peer");
    let model = Workspace::open(&path).unwrap();
    let journal = Journal::open(&path, false).unwrap();
    (model, journal)
}

fn interrupt(base: &Path) {
    let lab = Lab::open(&base.join("profile"));
    let path = base.join("peer");
    let mut other = Workspace::open(&path).unwrap();
    let peer_log = Journal::open(&path, true).unwrap();
    let pair = lab
        .manager
        .with_write_pin(|m| {
            Ok(vec![
                m.entry(0).unwrap().clone(),
                m.entry(1).unwrap().clone(),
            ])
        })
        .unwrap();
    let target = pair[0].clone();
    other.register(0, pair).unwrap();
    for repo in [0, 1] {
        other
            .apply(other.snapshot().revision, Action::Open { repo })
            .unwrap();
    }
    observation::save(&mut other, "Peer keeps its own draft").unwrap();
    let shared = base.join("shared");
    assert!(Slot::acquire(&shared, &target).is_err());
    assert!(!shared.exists());
    Slot::provision(&shared, &target).unwrap();
    assert!(Slot::acquire(&shared, other.entry(1).unwrap()).is_err());
    assert!(Slot::acquire(&base.join("peer"), &target).is_err());
    let mut replacement = target.clone();
    replacement.member_id = "0".repeat(64);
    assert!(Slot::acquire(&shared, &replacement).is_err());
    assert!(Slot::provision(&shared, &target).is_err());
    let mut gate = Slot::acquire(&shared, &target).unwrap();
    child(base, "locked");
    assert_eq!(gate.state(&other, &peer_log).unwrap(), State::Empty);
    let preview = lab.preview(Kind::Stage, "extra.txt");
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
    assert_eq!(intent.paths, ["extra.txt"]);
    assert_eq!(intent.checkout, target);
    // Only this generated case uses an affirmative test decision. Reserve
    // before the local Begin. The normal lab still revalidates and locks.
    gate.reserve(&lab.writer, &lab.manager, &intent).unwrap();
    {
        let journal = lab.writer.journal.try_lock().unwrap();
        lab.manager
            .with_write_pin(|model| {
                assert!(gate.state(model, &journal).is_err());
                Ok(())
            })
            .unwrap();
    }
    assert_eq!(gate.state(&other, &peer_log).unwrap(), State::PeerPending);
    assert!(gate.reserve(&lab.writer, &lab.manager, &intent).is_err());
    let cancel = AtomicBool::new(false);
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || panic!("no intent"))
        .is_err());
    lab.writer
        .interrupt_after_git
        .store(true, Ordering::Release);
    assert!(matches!(
        lab.ask(request(&preview), |kind, replace, text, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(!replace && text.contains("-old\n+new"));
            true
        }),
        Ok(Reply::Unknown { .. })
    ));
    assert!(lab.read(request(&preview)).is_err());
    assert_eq!(git(&target.path, &["show", ":extra.txt"]), b"new\n");
    assert!(!target.git_dir.join("super-git-stage/pending.json").exists());
    let attempt = lab
        .writer
        .journal
        .lock()
        .unwrap()
        .latest()
        .unwrap()
        .unwrap();
    assert!(attempt.intent == intent && attempt.outcome.is_none());
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || panic!("no finish"))
        .is_err());
    assert_eq!(gate.state(&other, &peer_log).unwrap(), State::PeerPending);
    eprintln!("Verified the gap after Git receipt and before profile completion.");
}

fn recover_once(base: &Path) {
    let profile = base.join("profile");
    let lab = Lab::open(&profile);
    let (peer, other_log) = peer(base);
    let target = peer.entry(0).unwrap();
    let shared = base.join("shared");
    let mut gate = Slot::acquire(&shared, target).unwrap();
    let pending = files(&shared);
    // A missing or byte-identical replacement ledger is never a new
    // empty slot. Restore the controlled test file, not a Git file.
    let live = shared.join("writer-v1.sha256");
    let held = base.join("saved-seals");
    fs::rename(&live, &held).unwrap();
    assert!(gate.state(&peer, &other_log).is_err());
    assert!(Slot::acquire(&shared, target).is_err());
    fs::copy(&held, &live).unwrap();
    assert!(gate.state(&peer, &other_log).is_err());
    fs::rename(&held, &live).unwrap();
    assert_eq!(gate.state(&peer, &other_log).unwrap(), State::PeerPending);
    {
        let journal = lab.writer.journal.try_lock().unwrap();
        lab.manager
            .with_write_pin(|m| {
                assert_eq!(gate.state(m, &journal)?, State::OwnerPending);
                assert!(gate.state(m, &other_log).is_err());
                observation::save(m, "Preserved newer draft")
            })
            .unwrap();
        assert!(gate.state(&peer, &journal).is_err());
        assert!(gate
            .settle(
                &lab.writer,
                &lab.manager,
                &AtomicBool::new(false),
                || panic!("busy")
            )
            .is_err());
    }
    let message = fs::read(profile.join("workspace.json")).unwrap();
    assert!(matches!(
        lab.verify("unknown"),
        Reply::Record {
            outcome: "verified",
            index: Some(_),
            ..
        }
    ));
    assert_eq!(message, fs::read(profile.join("workspace.json")).unwrap());
    assert_eq!(gate.state(&peer, &other_log).unwrap(), State::PeerPending);
    let cancel = AtomicBool::new(false);
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || cancel
            .store(true, Ordering::Release))
        .is_err());
    cancel.store(false, Ordering::Release);
    // Target A → B → A during inspection is still a stale publication.
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || {
            lab.manager
                .with_write_pin(|m| {
                    for repo in [1, 0] {
                        m.apply(m.snapshot().revision, Action::Pin { repo })?;
                    }
                    Ok(())
                })
                .unwrap();
        })
        .is_err());
    let journal = lab.writer.journal.try_lock().unwrap();
    let id = journal.latest().unwrap().unwrap().intent.id;
    drop(journal);
    let receipt = target
        .git_dir
        .join("super-git-stage")
        .join(format!("attempt-{id}.json"));
    let saved_receipt = base.join("withheld-receipt");
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || {
            fs::rename(&receipt, &saved_receipt).unwrap();
        })
        .is_err());
    assert!(saved_receipt.is_file());
    fs::rename(saved_receipt, receipt).unwrap();

    let lock = target.git_dir.join("index.lock");
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || {
            fs::File::create_new(&lock).unwrap();
        })
        .is_err());
    assert!(fs::read(&lock).unwrap().is_empty());
    fs::remove_file(lock).unwrap();
    assert_eq!(files(&shared), pending);
    let saved = files(&profile);
    gate.settle(&lab.writer, &lab.manager, &cancel, || {})
        .unwrap();
    assert_eq!(gate.state(&peer, &other_log).unwrap(), State::Spent);
    assert!(gate
        .settle(&lab.writer, &lab.manager, &cancel, || panic!("replay"))
        .is_err());
    drop(gate);
    let gate = Slot::acquire(&shared, target).unwrap();
    assert_eq!(gate.state(&peer, &other_log).unwrap(), State::Spent);
    assert_eq!(files(&profile), saved);
    eprintln!("Recovered one receipt across restart. No replay, no peer journal edit, newer draft preserved.");
}
