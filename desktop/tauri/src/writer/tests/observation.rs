//! Exercise the native planner on an ordinary Organizer model without
//! creating a Writer Lab grant, journal or execution token.
mod policy;

use super::*;
use crate::preview::{Request as Selection, Version};
use crate::worker;
use preflight::{Comparison, Observation, Pin};
use std::os::unix::fs::DirBuilderExt;

fn direct(folder: &Path) -> Checkout {
    fs::create_dir(folder).unwrap();
    git(folder, &["init", "-q", "-b", "main", "--template="]);
    git(folder, &["config", "user.name", "Reviewer"]);
    git(folder, &["config", "user.email", "review@example.invalid"]);
    fs::write(folder.join("map.txt"), "base\n").unwrap();
    git(folder, &["add", "map.txt"]);
    git(folder, &["commit", "-qm", "Initial"]);
    git(folder, &["commit", "--allow-empty", "-qm", "Current"]);
    fs::write(folder.join("map.txt"), "staged\n").unwrap();
    fs::write(folder.join("other.txt"), "separate\n").unwrap();
    git(folder, &["add", "map.txt", "other.txt"]);
    fs::write(folder.join("map.txt"), "working\n").unwrap();
    fs::write(folder.join("private.txt"), "excluded content\n").unwrap();
    Library::preview_family(folder, None).unwrap().remove(0)
}

pub(super) fn save(model: &mut Workspace, message: &str) -> Result<(), String> {
    let repo = Library::checkout_bound(model.entry(0).unwrap(), 0, None)?
        .catalog()
        .remove(0);
    let open = model.draft(Some(&repo), DraftRequest::Open {})?;
    let token = serde_json::to_value(open).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_owned();
    model.draft(
        Some(&repo),
        DraftRequest::Save {
            token,
            message: message.to_owned(),
        },
    )?;
    Ok(())
}

fn setup(model: &mut Workspace, pair: &[Checkout]) -> Result<(), String> {
    model.register(0, pair.to_vec())?;
    model.apply(1, Action::Open { repo: 0 })?;
    model.apply(2, Action::Open { repo: 1 })?;
    save(model, MESSAGE)
}

fn exercise(base: &Path) {
    let repos = base.join("repos");
    fs::create_dir(&repos).unwrap();
    let root = repos.join("Work Target");
    let pair = [direct(&root), direct(&repos.join("Viewing"))];
    let profile = base.join("profile");
    let manager = Organizer::open(&profile, false, true).unwrap();
    assert!(Writer::open(&manager, true).is_err());
    assert!(manager.with_write_pin(|_| Ok(())).is_err());
    manager.with_layout(0, |m| setup(m, &pair)).unwrap();
    let mut peer = Workspace::open(&base.join("peer")).unwrap();
    setup(&mut peer, &pair).unwrap();
    let snap = manager.snapshot().unwrap();
    assert_eq!((snap.target, snap.viewing), (Some(0), Some(1)));
    let before = files(&repos);
    let stored = files(&profile);
    let changes::Reply::List { snapshot, rows, .. } =
        changes::workspace(&pair[0], 0, changes::Request::List {}, None).unwrap()
    else {
        panic!()
    };
    let row = rows.iter().position(|r| r.path == "map.txt").unwrap();
    let cancel = AtomicBool::new(false);
    let observe = |version| {
        let pin = manager.with_review_pin(Pin::capture)?;
        Observation::read(
            pin,
            Selection {
                snapshot: snapshot.clone(),
                rows: vec![row],
                version,
            },
            &cancel,
        )
    };
    let staged = observe(Version::Staged).unwrap();
    // An identical catalog and draft in another profile cannot publish
    // the first profile's selection or replace the message it observed.
    assert!(staged.bind(&mut peer).is_err());
    let Comparison::Commit(commit, message) = staged.compare(&manager, None, &cancel).unwrap()
    else {
        panic!()
    };
    assert_eq!(message, MESSAGE);
    assert_eq!(commit.review.staged_paths, ["map.txt"]);
    assert_eq!(commit.review.remaining_staged, ["other.txt"]);
    assert!(commit.review.staged_diff.contains("-base\n+staged"));
    assert!(commit.review.unstaged_diff.contains("-staged\n+working"));
    assert!(!commit.review.unstaged_diff.contains("excluded content"));
    assert_eq!(commit.review.author, "Reviewer <review@example.invalid>");
    assert_eq!(commit.review.committer, commit.review.author);

    // Only this sealed fixture may run both readers. The ordinary app
    // has no policy or identity grant and must not call the plan builder.
    let page = super_git_core::git::log::read_desktop_log_at(
        super_git_core::git::log::LogRequest {
            path: root.clone(),
            family: Some(pair[0].family.clone()),
            git_dir: Some(pair[0].git_dir.clone()),
            cursor: None,
            selection: None,
            metadata_only: true,
            include_changes: true,
        },
        &root,
    )
    .unwrap();
    assert_eq!(page.head.as_ref(), Some(&commit.review.head));
    assert_eq!(page.changes.as_ref(), Some(&rows));
    let index = changes::settings::preflight(&pair[0]).unwrap().unwrap();
    let changes::candidate::Assessment::Limited {
        blob,
        patch,
        excluded_patch,
        remaining,
        excluded,
        ..
    } = changes::candidate::observe(&pair[0], &page, &rows, row, &index).unwrap()
    else {
        panic!("expected a bounded content comparison")
    };
    assert_eq!(
        format!("{blob}\n").as_bytes(),
        git(&root, &["rev-parse", ":map.txt"])
    );
    assert_eq!(remaining, commit.review.remaining_staged);
    assert_eq!(excluded, commit.review.excluded);
    assert!(patch.contains("-base\n+staged\n"));
    assert!(excluded_patch.contains("-staged\n+working\n"));
    assert!(!patch.contains("working"));
    assert!(matches!(
        changes::candidate::observe(&pair[0], &page, &rows, row, &[0; 32]).unwrap(),
        changes::candidate::Assessment::Unknown { .. }
    ));
    eprintln!("Content-only review matches parent, staged blob and exclusions of the sealed policy oracle.");
    let working = observe(Version::Working).unwrap();
    let Comparison::Stage(stage) = working.compare(&manager, None, &cancel).unwrap() else {
        panic!()
    };
    assert_eq!(stage.review.overwrites, ["map.txt"]);
    assert_eq!(stage.review.remaining_staged, ["other.txt"]);
    assert!(stage.review.patch.contains("-staged\n+working"));
    assert!(stage.review.matches_source_index(working.index_hash()));
    let mut edits = changes::working_edits(&page, &rows, &[row], &index).unwrap();
    assert_eq!(edits.len(), 1);
    let edit = edits.pop().unwrap();
    assert_eq!(edit.path, stage.review.paths[0]);
    assert_eq!(edit.index_blob, blob);
    assert_eq!(edit.staged_patch.as_ref(), Some(&patch));
    assert_eq!(edit.patch, excluded_patch);
    // The private tree diff abbreviates IDs. Compare the complete hunks
    // and independently require the Git ID of the actual working bytes.
    assert_eq!(
        edit.patch.split_once("\n@@ ").unwrap().1,
        stage.review.patch.split_once("\n@@ ").unwrap().1
    );
    assert_eq!(
        format!("{}\n", edit.working_blob).as_bytes(),
        git(&root, &["hash-object", "--no-filters", "--", "map.txt"])
    );
    assert!(changes::working_edits(&page, &rows, &[row], &[0; 32]).is_err());
    eprintln!("Working selection matches the staged base and sealed Stage hunks. No write grant.");
    assert_eq!(files(&repos), before);
    assert_eq!(files(&profile), stored);
    assert!(!profile.join("writer-v1.jsonl").exists());
    eprintln!("Ordinary profile: two exact versions, unchanged repositories and draft, no writer.");

    let denied = |review: &Observation| {
        let current = files(&repos);
        let profile_state = files(&profile);
        assert!(review.compare(&manager, None, &cancel).is_err());
        assert_eq!(files(&repos), current);
        assert_eq!(files(&profile), profile_state);
    };
    cancel.store(true, Ordering::Release);
    denied(&working);
    cancel.store(false, Ordering::Release);
    let lock = root.join(".git/index.lock");
    fs::write(&lock, []).unwrap();
    denied(&staged);
    fs::remove_file(lock).unwrap();
    let global = base.join("home/.gitconfig");
    fs::write(&global, "[commit]\n gpgSign = true\n").unwrap();
    denied(&staged);
    fs::remove_file(global).unwrap();
    let tip = root.join(".git/refs/heads/main");
    let original = fs::read(&tip).unwrap();
    // An older valid tip has the same tree and branch name.
    fs::write(&tip, git(&root, &["rev-parse", "HEAD^"])).unwrap();
    assert!(working.verify_target().is_err());
    denied(&working);
    fs::write(&tip, original).unwrap();
    fs::write(root.join("map.txt"), "changed\n").unwrap();
    denied(&working);
    denied(&staged);
    fs::write(root.join("map.txt"), "working\n").unwrap();
    // A new untracked path changes exclusions without changing index bytes.
    let extra = root.join("new.txt");
    fs::write(&extra, "new\n").unwrap();
    denied(&staged);
    fs::remove_file(extra).unwrap();
    // Another profile replaces the index while the visible MM row stays put.
    fs::write(root.join("map.txt"), "update\n").unwrap();
    git(&peer.entry(0).unwrap().path, &["add", "--", "map.txt"]);
    fs::write(root.join("map.txt"), "working\n").unwrap();
    let changes::Reply::List {
        rows: newer,
        snapshot: new_snapshot,
        ..
    } = changes::workspace(&pair[0], 0, changes::Request::List {}, None).unwrap()
    else {
        panic!()
    };
    assert_eq!(rows, newer);
    assert_ne!(snapshot, new_snapshot);
    denied(&working);
    denied(&staged);
    assert_eq!(files(&profile), stored);
    assert_eq!(git(&root, &["show", ":map.txt"]), b"update\n");
    eprintln!("Refused cancellation, lock, policy, branch, same-size edit, exclusion and peer index drift.");

    manager
        .with_layout(snap.revision, |m| save(m, "Revised"))
        .unwrap();
    assert!(manager.with_review_pin(|m| staged.bind(m)).is_err());
    assert_eq!(manager.snapshot().unwrap().revision, snap.revision);
    // The Git admin, tree, branch and working bytes can all survive a
    // checkout directory replacement. Its original generation cannot.
    let old = repos.join("retired");
    fs::rename(&root, &old).unwrap();
    fs::create_dir(&root).unwrap();
    for child in fs::read_dir(&old).unwrap() {
        let child = child.unwrap();
        fs::rename(child.path(), root.join(child.file_name())).unwrap();
    }
    assert!(changes::settings::verify_member(&pair[0]).is_err());
    assert!(observe(Version::Staged).is_err());
    assert!(working.verify_target().is_err());
    let file = profile.join("workspace.json");
    fs::rename(&file, profile.join("previous")).unwrap();
    fs::copy(profile.join("previous"), &file).unwrap();
    assert!(manager.with_review_pin(Pin::capture).is_err());
    eprintln!("Refused a changed draft, checkout directory generation and replaced profile file.");
}

#[test]
fn ordinary_profile_is_review_only() {
    if env::var_os("SG_PREFLIGHT_CHILD").is_some() {
        let run = env::current_dir().unwrap();
        assert_eq!(run.file_name().unwrap(), "run-preflight");
        if env::var_os("SG_PREFLIGHT_CHILD").as_deref() == Some("wrong-home".as_ref()) {
            assert!(environment::review_settings().is_err());
            return;
        }
        exercise(run.parent().unwrap());
        return;
    }
    isolated("ordinary_profile_is_review_only", &["review", "wrong-home"]);
}

fn isolated(test: &str, phases: &[&str]) {
    let tmp = tempfile::Builder::new()
        .prefix("review-only-")
        .tempdir()
        .unwrap();
    let base = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("organizer/v1/workspace-check-preflight");
    let scratch = base.join("run-preflight");
    for dir in [base.join("home"), base.join("xdg"), scratch.clone()] {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(dir)
            .unwrap();
    }
    let mut child = Command::new(env::current_exe().unwrap());
    child
        .args([
            "--exact",
            &format!("writer::tests::observation::{test}"),
            "--nocapture",
        ])
        .current_dir(&scratch)
        .env_clear()
        .envs(worker::OFFLINE.iter().copied())
        .env("PATH", "/usr/bin")
        .env("HOME", base.join("home"))
        .env("XDG_CONFIG_HOME", base.join("xdg"))
        .env("SG_CHANGES_HOME", base.join("home"))
        .env("SG_CHANGES_XDG", base.join("xdg"))
        .env("SG_CHANGES_MODE", "fixture")
        .env("TMPDIR", &scratch);
    for &phase in phases {
        child.env("SG_PREFLIGHT_CHILD", phase);
        if phase == "wrong-home" {
            child.env("SG_CHANGES_HOME", base.join("xdg"));
        }
        let result = child.output().unwrap();
        eprint!("{}", String::from_utf8_lossy(&result.stderr));
        // An outdated --exact filter exits successfully with zero tests.
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed")
        );
    }
}
