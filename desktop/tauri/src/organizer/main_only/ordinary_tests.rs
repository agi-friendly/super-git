//! Exercise publication and session lifetime after a verified read. No test
//! substitutes for the native folder selection, window or user decision.
use super::*;
use crate::{
    discovery,
    organizer::Request,
    reader::{Library, Repository},
    session::View,
    workspace::{Action as Edit, DraftRequest, Reading},
};
use serde_json::json;
use std::{
    fs,
    process::{Command, Stdio},
};
use super_git_core::git::log::{catalog::inspect_primary, primary_page};

fn repository(path: &Path, title: &str, disconnect: bool) -> String {
    let base = path.parent().unwrap();
    fs::create_dir(path).unwrap();
    let git = |args: &[&str]| {
        let result = Command::new("/usr/bin/git")
            .current_dir(path)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .env("HOME", base)
            .env("XDG_CONFIG_HOME", base)
            .env("TMPDIR", base)
            .env("GIT_CEILING_DIRECTORIES", base)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_DATE", "1700100000 +0000")
            .env("GIT_COMMITTER_DATE", "1700100000 +0000")
            .args([
                "-c",
                "user.name=Builder",
                "-c",
                "user.email=builder@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
            ])
            .args([
                "-c",
                "core.untrackedCache=false",
                "-c",
                "core.fsmonitor=false",
            ])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{}",
            args[0]
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    git(&[
        "init",
        "-q",
        "--template=",
        "-b",
        "main",
        "--object-format=sha1",
    ]);
    git(&["commit", "-q", "--allow-empty", "-m", title]);
    let head = git(&["rev-parse", "HEAD"]);
    if disconnect {
        let link = path.with_extension("linked");
        git(&[
            "worktree",
            "add",
            "-q",
            "--detach",
            link.to_str().unwrap(),
            "HEAD",
        ]);
        fs::rename(link, path.with_extension("away")).unwrap();
    }
    head
}

fn populate(manager: &Organizer, root: &Path) -> Repository {
    let repos = root.join("ordinary");
    fs::create_dir(&repos).unwrap();
    let head = repository(&repos.join("Pinned"), "Pinned", false);
    let sha = repository(&repos.join("Viewing"), "Viewing", false);
    let mut batch = discovery::scan(&repos, None).unwrap();
    assert_eq!(batch.entries.len(), 2);
    batch.entries.sort_by(|a, b| a.name.cmp(&b.name));
    for row in &batch.entries {
        Library::verify_registration(row).unwrap();
    }
    let mut state = manager.lock().unwrap();
    let model = &mut state.model;
    let ids = model
        .register_scoped(0, batch.entries, batch.root, batch.root_id)
        .unwrap();
    assert_eq!(ids, [0, 1]);
    let pinned = model.entry(0).unwrap();
    assert_eq!(pinned.name, "Pinned");
    let target = Repository {
        id: 0,
        name: pinned.name.clone(),
        branch: Some(pinned.branch.clone()),
        head: Some(head),
        identity: pinned.identity.clone(),
        available: true,
        reason: None,
    };
    for action in [
        Edit::Open { repo: 0 },
        Edit::Pin { repo: 0 },
        Edit::Open { repo: 1 },
        Edit::SaveTabs {
            name: "Routes".into(),
        },
    ] {
        model.apply(model.snapshot().revision, action).unwrap();
    }
    model
        .remember(
            1,
            Reading {
                scope: "HEAD".into(),
                sha,
                offset: 0,
                first: 0,
                pixel: 2.5,
            },
        )
        .unwrap();
    let editor = model.draft(Some(&target), DraftRequest::Open {}).unwrap();
    model
        .draft(
            Some(&target),
            DraftRequest::Save {
                token: editor.revision_proof().into(),
                message: "Keep pinned draft".into(),
            },
        )
        .unwrap();
    target
}

#[test]
fn ordinary_once_publishes_only_the_chosen_main_and_keeps_the_saved_session() {
    if !crate::STANDARD_ORGANIZER {
        return;
    }
    let temp = tempfile::Builder::new()
        .prefix("ordinary-main-")
        .tempdir()
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("organizer/v1/local/profile");
    fs::create_dir_all(profile.parent().unwrap()).unwrap();
    let file = profile.join("workspace.json");
    let manager = Organizer::open(&profile, false, false).unwrap();
    let target = populate(&manager, &root);
    let view = View::default();
    let owner = view.begin().unwrap();
    let mode = manager.main_mode.as_ref();
    assert!(matches!(mode, Some(Mode::Ordinary)));

    // Identical Git history must not let B replace the receipt for A.
    let a = root.join("Saved");
    let b = root.join("Temporary");
    let head = repository(&a, "Shared", true);
    assert_eq!(repository(&b, "Shared", true), head);
    let saved = inspect_primary(&a).unwrap();
    let grant = inspect_primary(&b).unwrap();
    assert_eq!(grant.head, head);
    assert_ne!(grant.member_id, saved.member_id);
    assert_eq!(grant.slots.len(), 1);
    let total = primary_page::count(&grant).unwrap();
    assert_eq!(total, 1);
    let bytes = serde_json::to_vec(&primary_page::build_index(&grant).unwrap()).unwrap();
    let profile_id = manager
        .lock()
        .unwrap()
        .model
        .verified_generation()
        .unwrap()
        .to_owned();
    // Reuse the worker's serialized seed, never a cached authorization.
    let prepared = |revision| {
        let source = primary_page::observe(&grant).unwrap();
        let seed: primary_page::Seed = serde_json::from_slice(&bytes).unwrap();
        let index = seed.bind(&grant).unwrap();
        assert_eq!(index.len(), total);
        let page = index.page(&grant, 0, false).unwrap();
        validate_page(&page, &head, total, 0, false).unwrap();
        let expires = Instant::now() + TTL;
        PreparedRead::Open {
            session: Box::new(Session {
                scope: Scope::NativeOnce,
                owner: owner.clone(),
                profile: profile_id.clone(),
                revision,
                expires,
                token: String::new(),
                grant: grant.clone(),
                total,
                source,
                phase: Phase::Review,
                index: Some(Expiring::new(index, expires).unwrap()),
            }),
            save: false,
            page: Some(page),
        }
    };
    let prior = manager.snapshot().unwrap().revision;
    assert!(prior > 0);
    // Check before A is saved so a duplicate-record refusal cannot
    // substitute for refusing an attempt to register a one-time read.
    let deliver = |owner: &str, read| publish(&mut manager.lock().unwrap(), owner, read, mode);
    let mut escalation = prepared(prior);
    let PreparedRead::Open { save, .. } = &mut escalation else {
        unreachable!()
    };
    *save = true;
    assert!(matches!(deliver(&owner, escalation), Err(reason) if reason == STALE));
    assert!(manager
        .lock()
        .unwrap()
        .model
        .main_record()
        .unwrap()
        .is_none());
    let mut expired = prepared(prior);
    let PreparedRead::Open { session, .. } = &mut expired else {
        unreachable!()
    };
    assert!(!session.can_continue(
        &Action::Paged {
            token: "one".into()
        },
        None,
        Some(&Mode::Check(b.clone()))
    ));
    session.expires = Instant::now();
    assert!(matches!(deliver(&owner, expired), Err(reason) if reason == EXPIRED));
    assert!(manager.lock().unwrap().direct.is_none());
    let stale = prepared(prior);
    manager.lock().unwrap().model.save_main(&saved).unwrap();
    let snapshot = manager.snapshot().unwrap();
    let revision = snapshot.revision;
    assert_eq!(revision, prior + 1);
    assert_eq!((snapshot.target, snapshot.viewing), (Some(0), Some(1)));
    assert_eq!(snapshot.tabs, [0, 1]);
    assert_eq!(snapshot.spaces[0].members, [0, 1]);
    assert!(snapshot.entries[1].reading.is_some());
    let before = fs::read(&file).unwrap();
    let stamp = || {
        let m = fs::symlink_metadata(&file).unwrap();
        (
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    };
    let file_identity = stamp();
    let draft = |manager: &Organizer| {
        manager
            .lock()
            .unwrap()
            .model
            .draft(Some(&target), DraftRequest::Open {})
            .unwrap()
    };
    let original = draft(&manager);
    assert_eq!(
        original.review_message().unwrap(),
        Some("Keep pinned draft")
    );
    let unchanged = |manager: &Organizer| {
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(stamp(), file_identity);
        assert_eq!(json!(manager.snapshot().unwrap()), json!(&snapshot));
        assert!(original.same_revision(&draft(manager)));
        let state = manager.lock().unwrap();
        let record = state.model.main_record().unwrap().unwrap();
        assert!(record.matches(&saved) && !record.matches(&grant));
        assert!(state.model.entry(2).is_none());
    };

    assert!(matches!(deliver(&owner, stale), Err(reason) if reason == EXPIRED));
    let peer = View::default().begin().unwrap();
    assert!(matches!(deliver(&peer, prepared(revision)), Err(reason) if reason == EXPIRED));
    assert!(manager.lock().unwrap().direct.is_none());
    let cancelled = deliver(&owner, PreparedRead::OnceCancelled)
        .unwrap()
        .direct
        .unwrap();
    assert!(!cancelled.temporary && cancelled.saved.is_none() && cancelled.log.is_none());
    unchanged(&manager);

    let open = || {
        let reply = deliver(&owner, prepared(revision)).unwrap();
        assert_eq!(json!(reply.workspace), json!(&snapshot));
        let display = reply.direct.unwrap();
        assert!(display.temporary && display.saved.is_none());
        assert!(display.review.is_none() && display.offer.is_none());
        let log = display.log.unwrap();
        assert_eq!(log.item.path, b);
        assert_eq!(log.item.head, head);
        assert_eq!(log.commits[0].sha, head);
        assert_eq!(log.mode, "indexed");
        let state = manager.lock().unwrap();
        let session = state.direct.as_ref().unwrap();
        assert_eq!(session.token, log.ticket);
        let record = state.model.main_record().unwrap();
        assert!(session.can_continue(
            &Action::Page {
                ticket: log.ticket.clone(),
                direction: Direction::First
            },
            record,
            mode
        ));
        assert!(!session.can_continue(
            &Action::Register {
                token: log.ticket.clone()
            },
            record,
            mode
        ));
        log.ticket
    };
    let request = |generation, action| {
        manager.handle(
            &view,
            &owner,
            revision,
            generation,
            Request::MainOnly { action },
            None,
        )
    };
    assert!(matches!(request(1, Action::OpenOnce {}), Err(reason) if reason == INVALID));
    let ticket = open();
    unchanged(&manager);
    // Repeated invalid requests must not return the saved record or
    // retire the temporary permit and accidentally allow Forget.
    for (generation, action) in [
        (
            2,
            Action::Register {
                token: ticket.clone(),
            },
        ),
        (3, Action::Forget {}),
        (4, Action::Forget {}),
        (5, Action::List {}),
        (6, Action::Pick {}),
    ] {
        assert!(matches!(request(generation, action), Err(reason) if reason == INVALID));
        assert_eq!(
            manager.lock().unwrap().direct.as_ref().unwrap().token,
            ticket
        );
        unchanged(&manager);
    }
    assert!(request(
        7,
        Action::Page {
            ticket,
            direction: Direction::First
        }
    )
    .is_err());
    assert!(manager.lock().unwrap().direct.is_none());
    let ticket = open();
    manager.cancel(&view, &owner, 8).unwrap();
    assert!(manager.lock().unwrap().direct.is_none());
    assert!(request(
        9,
        Action::Page {
            ticket,
            direction: Direction::First
        }
    )
    .is_err());
    unchanged(&manager);

    let _ticket = open();
    drop(manager);
    let reopened = Organizer::open(&profile, false, false).unwrap();
    unchanged(&reopened);
    assert!(reopened.lock().unwrap().direct.is_none());

    // A new ref sharing the same tip between the two observations still
    // invalidates the old index. No page from that read reaches publication.
    let seed: primary_page::Seed = serde_json::from_slice(&bytes).unwrap();
    let index = seed.bind(&grant).unwrap();
    let mut calls = 0;
    let result = index.with_proofs(&grant, 0, false, || {
        calls += 1;
        if calls == 2 {
            fs::write(grant.git_dir.join("refs/heads/alias"), format!("{head}\n"))?;
        }
        primary_page::observe(&grant)
    });
    assert!(result.is_err() && calls == 2);
    let fresh = inspect_primary(&b).unwrap();
    assert_eq!(fresh.head, head);
    assert_ne!(fresh.proof, grant.proof);
    assert!(index.page(&fresh, 0, false).is_err());
    unchanged(&reopened);
}
