//! A native decision seam, never an automated click on a system dialog.
use super::*;
use preflight::policy::{Choice, Notice, Owner};

#[test]
fn policy_read_requires_an_exact_owner_decision() {
    if env::var_os("SG_PREFLIGHT_CHILD").is_none() {
        isolated(
            "policy::policy_read_requires_an_exact_owner_decision",
            &["policy"],
        );
        return;
    }
    assert_eq!(env::var("SG_PREFLIGHT_CHILD").unwrap(), "policy");
    let run = env::current_dir().unwrap();
    assert!(run.ends_with("organizer/v1/workspace-check-preflight/run-preflight"));
    environment::review_settings().unwrap();
    let base = run.parent().unwrap();
    let repos = base.join("repos");
    fs::create_dir(&repos).unwrap();
    let root = repos.join("Work Target");
    let pair = [direct(&root), direct(&repos.join("Viewing"))];
    let profile = base.join("profile");
    let manager = Organizer::open(&profile, false, true).unwrap();
    assert!(manager.with_write_pin(|_| Ok(())).is_err());
    manager.with_layout(0, |m| setup(m, &pair)).unwrap();
    let layout = manager.snapshot().unwrap();
    assert_eq!((layout.target, layout.viewing), (Some(0), Some(1)));
    let view = View::default();
    let key = view.begin().unwrap();
    let list = changes::workspace(&pair[0], 0, changes::Request::List {}, None).unwrap();
    let changes::Reply::List {
        rows,
        head: Some(head),
        ..
    } = &list
    else {
        panic!()
    };
    let row = rows.iter().position(|r| r.path == "map.txt").unwrap();
    let other = rows.iter().position(|r| r.path == "other.txt").unwrap();
    let selection = Cell::new((1, row));
    let cancel = AtomicBool::new(false);
    let lookups = Cell::new(0);
    let displayed = manager.with_review_pin(Pin::capture).unwrap();
    let owner = Owner {
        displayed: &displayed,
        lookups: &lookups,
        manager: &manager,
        view: &view,
        key: &key,
        selection: &selection,
        cancel: &cancel,
    };
    let allow = |notice: Notice<'_>| {
        assert!(notice.checkout == &pair[0] && notice.path == "map.txt" && notice.head == head);
        assert!(
            notice.reads.len() == 3
                && notice.reads[0].contains("emails")
                && notice.reads[1].contains("hook")
                && notice.reads[2].contains("tracked")
        );
        Choice::ReadOnce
    };
    let never = || panic!("must not reach publication");
    let before = files(base);
    assert!(owner.inspect(&list, |_| Choice::Cancel, never).is_err());
    assert_eq!(lookups.get(), 0);
    let start = Instant::now();
    let result = owner.inspect(&list, allow, || {}).unwrap();
    let elapsed = start.elapsed();
    for (key, value) in [
        ("GIT_AUTHOR_IDENT", result.author),
        ("GIT_COMMITTER_IDENT", result.committer),
    ] {
        let ident = git(&root, &["var", key]);
        assert!(
            value == "Reviewer <review@example.invalid>"
                && ident.starts_with(format!("{value} ").as_bytes())
        );
    }
    // A previous positive decision cannot carry into a later request.
    assert!(owner.inspect(&list, |_| Choice::Cancel, never).is_err());
    assert!(files(base) == before);
    // The report may retain aggregate fixture evidence, never an identity,
    // absolute directory, draft, or a per-setting digest.
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for (file, (data, _)) in &before {
        let relative = file
            .strip_prefix(base)
            .unwrap()
            .as_os_str()
            .as_encoded_bytes();
        for bytes in [relative, data.as_slice()] {
            hash.update((bytes.len() as u64).to_be_bytes());
            hash.update(bytes);
        }
    }
    eprintln!(
        "Compared both local identities to Git in {} ms, cancelled twice, preserved {} files and mtimes. Content SHA-256 {:x}",
        elapsed.as_millis(), before.len(), hash.finalize()
    );

    let wrong = View::default();
    let foreign = wrong.begin().unwrap();
    assert!(Owner {
        key: &foreign,
        ..owner
    }
    .inspect(&list, |_| panic!(), never)
    .is_err());
    selection.set((2, other));
    assert!(owner.inspect(&list, |_| panic!(), never).is_err());
    selection.set((3, row));
    assert!(owner
        .inspect(
            &list,
            |notice| {
                selection.set((4, other));
                allow(notice)
            },
            never
        )
        .is_err());
    assert_eq!(lookups.get(), 1);
    assert_eq!(selection.get(), (4, other));
    selection.set((5, row));
    assert!(owner
        .inspect(&list, allow, || {
            selection.set((6, other));
            selection.set((7, row));
        })
        .is_err());
    assert!(owner
        .inspect(&list, allow, || cancel.store(true, Ordering::Release))
        .is_err());
    assert_eq!(selection.get(), (7, row));
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(lookups.get(), 3);
    cancel.store(false, Ordering::Release);
    assert!(files(base) == before);
    eprintln!("Rejected foreign owner, addition, changed selection, returned selection and late cancellation.");

    // Mutations below are independent fixture events. Each case requires
    // reaching the intended seam and preserving the resulting external edit.
    let config = root.join(".git/config");
    let config_bytes = fs::read(&config).unwrap();
    let change_config = || {
        let value = String::from_utf8(config_bytes.clone())
            .unwrap()
            .replace("Reviewer", "New Name");
        assert_ne!(value.as_bytes(), config_bytes);
        fs::write(&config, value).unwrap();
    };
    assert!(owner
        .inspect(
            &list,
            |notice| {
                change_config();
                allow(notice)
            },
            never
        )
        .is_err());
    assert_eq!(lookups.get(), 3);
    assert_ne!(fs::read(&config).unwrap(), config_bytes);
    fs::write(&config, &config_bytes).unwrap();
    let refuse_late = |mutate: &dyn Fn()| {
        let mut changed = None;
        let result = owner.inspect(&list, allow, || {
            mutate();
            changed = Some(files(base));
        });
        assert!(result.is_err());
        assert!(files(base) == changed.expect("must reach publication"));
    };
    refuse_late(&change_config);
    fs::write(&config, &config_bytes).unwrap();
    let tip = root.join(".git/refs/heads/main");
    let current = fs::read(&tip).unwrap();
    let older = git(&root, &["rev-parse", "HEAD^"]);
    refuse_late(&|| fs::write(&tip, &older).unwrap());
    fs::write(&tip, current).unwrap();
    refuse_late(&|| fs::write(root.join("map.txt"), "changed\n").unwrap());
    fs::write(root.join("map.txt"), "working\n").unwrap();
    refuse_late(&|| {
        manager
            .with_layout(layout.revision, |m| save(m, "Different saved draft"))
            .unwrap()
    });
    assert!(owner.inspect(&list, |_| panic!(), never).is_err());
    let displayed = manager.with_review_pin(Pin::capture).unwrap();
    let owner = Owner {
        displayed: &displayed,
        ..owner
    };
    let mut reached = false;
    let stale = owner.inspect(&list, allow, || {
        reached = true;
        manager
            .with_layout(layout.revision, |m| {
                m.apply(layout.revision, Action::Pin { repo: 1 })
            })
            .unwrap();
    });
    assert!(reached && stale.is_err());
    assert_eq!(manager.snapshot().unwrap().target, Some(1));
    assert!(owner.inspect(&list, |_| panic!(), never).is_err());
    manager
        .with_layout(layout.revision + 1, |m| {
            m.apply(layout.revision + 1, Action::Pin { repo: 0 })
        })
        .unwrap();
    eprintln!("Rejected configuration changes at the prompt and after lookup, moved tip, working edit, saved draft and target changes.");

    // Capture a fresh positive control after restoring the original pin.
    // A broken fixture must not make every negative control appear to pass.
    assert!(owner.inspect(&list, |_| panic!(), never).is_err());
    let displayed = manager.with_review_pin(Pin::capture).unwrap();
    let owner = Owner {
        displayed: &displayed,
        ..owner
    };
    let list = changes::workspace(&pair[0], 0, changes::Request::List {}, None).unwrap();
    assert!(owner.inspect(&list, allow, || {}).is_ok());
    let count = lookups.get();
    let blocked = || {
        let prior = files(base);
        assert!(owner.inspect(&list, allow, never).is_err());
        assert_eq!(lookups.get(), count);
        assert!(files(base) == prior);
    };
    let global = base.join("home/.gitconfig");
    fs::write(&global, "[user]\n name = Alternate\n").unwrap();
    blocked();
    fs::remove_file(global).unwrap();
    for settings in [
        "[commit]\n gpgSign = true\n",
        "[core]\n hooksPath = .git/custom-hooks\n",
        "[author]\n name = Alternate\n",
        "[include]\n path = unsupported\n",
    ] {
        fs::write(
            &config,
            [config_bytes.as_slice(), settings.as_bytes()].concat(),
        )
        .unwrap();
        blocked();
    }
    fs::write(&config, &config_bytes).unwrap();
    // user.useConfigOnly plus a committer-only email can still give
    // Git a successful author lookup with no verified author source.
    let missing = std::str::from_utf8(&config_bytes)
        .unwrap()
        .lines()
        .filter(|s| !s.trim_start().starts_with("email ="))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!missing.contains("review@example.invalid"));
    fs::write(&config, format!("{missing}\n")).unwrap();
    blocked();
    fs::write(
        &config,
        format!("{missing}\n[committer]\n email = recorder@example.invalid\n"),
    )
    .unwrap();
    blocked();
    fs::write(&config, &config_bytes).unwrap();
    let hooks = root.join(".git/hooks");
    fs::create_dir(&hooks).unwrap();
    fs::write(hooks.join("pre-commit"), []).unwrap();
    blocked();
    assert!(!profile.join("writer-v1.jsonl").exists());
    eprintln!("Refused eight wider policy inputs before identity lookup. No writer journal.");
}
