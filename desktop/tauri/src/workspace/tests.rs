use std::fs;

use serde_json::json;
use tempfile::{tempdir, TempDir};

use super::{Action::*, *};
use crate::reader::Scope;

#[cfg(target_os = "macos")]
mod direct;
#[cfg(target_os = "macos")]
mod handoff;

fn fixture() -> (TempDir, PathBuf, Workspace) {
    let tmp = tempdir().unwrap();
    let profile = tmp.path().canonicalize().unwrap().join("profile");
    let ws = Workspace::open(&profile).unwrap();
    (tmp, profile, ws)
}

fn checkout(root: &Path, family: usize, linked: bool) -> Checkout {
    let path =
        root.join(format!("set-{family}"))
            .join(if linked { "별빛 정원" } else { "main" });
    let git_dir = if linked {
        root.join(format!("set-{family}"))
            .join("main")
            .join(".git")
            .join("worktrees")
            .join("topic")
    } else {
        path.join(".git")
    };
    let id = family * 2 + usize::from(linked);
    Checkout {
        name: path.file_name().unwrap().to_str().unwrap().into(),
        path,
        git_dir,
        branch: if linked { "topic" } else { "main" }.into(),
        main: !linked,
        family: format!("sha256:{family:064x}"),
        instance: format!("sha256:{family:064x}"),
        member_id: format!("sha256:{id:064x}"),
        identity: format!("{id:064x}"),
        scope: None,
    }
}

fn reading() -> Reading {
    Reading {
        scope: "refs/heads/한글".into(),
        sha: "a".repeat(40),
        offset: 239,
        first: 232,
        pixel: 1.25,
    }
}

fn apply(ws: &mut Workspace, action: Action) {
    let now = ws.snapshot();
    let proposed = ws.preview(&action).unwrap();
    assert_eq!(ws.snapshot().viewing, now.viewing);
    ws.apply(now.revision, action).unwrap();
    assert_eq!(ws.snapshot().viewing, proposed.viewing);
    assert_eq!(ws.snapshot().target, proposed.target);
}

#[test]
fn two_spaces_share_a_checkout_without_moving_the_pin_or_tabs_on_edit() {
    let (_tmp, profile, mut ws) = fixture();
    let rows = (0..6)
        .map(|i| checkout(&profile, i / 2, i % 2 != 0))
        .collect();
    assert_eq!(ws.register(0, rows).unwrap(), vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(ws.snapshot().target, None);
    for repo in 0..6 {
        apply(&mut ws, Open { repo });
    }
    apply(&mut ws, MoveTab { repo: 3, index: 0 });
    apply(
        &mut ws,
        SaveTabs {
            name: " 하나 ".into(),
        },
    );
    let first = ws.snapshot().active.unwrap();
    apply(&mut ws, Select { repo: 1 });
    let revision = ws.snapshot().revision;
    ws.remember(1, reading()).unwrap();
    assert_eq!(ws.snapshot().revision, revision);
    apply(
        &mut ws,
        CreateSpace {
            name: "Two".into(),
            members: vec![2, 1],
        },
    );
    let second = ws.snapshot().spaces[1].id.clone();
    apply(&mut ws, OpenSpace { id: second.clone() });
    assert!(ws.remember(1, reading()).is_err());
    apply(
        &mut ws,
        EditSpace {
            id: second.clone(),
            name: "Two".into(),
            members: vec![1, 4],
        },
    );
    let s = ws.snapshot();
    assert_eq!(s.tabs, vec![2, 1]);
    assert_eq!((s.viewing, s.target), (Some(2), Some(0)));
    assert_eq!(s.spaces[0].members, vec![3, 0, 1, 2, 4, 5]);
    assert_eq!(s.spaces[0].last_viewed, Some(1));
    assert_eq!(s.spaces[1].last_viewed, None);
    apply(
        &mut ws,
        MoveSpace {
            id: second.clone(),
            index: 0,
        },
    );
    drop(ws);
    let mut ws = Workspace::open(&profile).unwrap();
    assert_eq!(ws.snapshot().spaces[0].id, second);
    assert_eq!(ws.snapshot().tabs, vec![2, 1]);
    apply(&mut ws, OpenSpace { id: first.clone() });
    assert_eq!(ws.snapshot().viewing, Some(1));
    assert_eq!(ws.snapshot().entries[1].reading, Some(reading()));
    apply(&mut ws, Pin { repo: 3 });
    apply(&mut ws, Close { repo: 3 });
    assert_eq!(ws.snapshot().target, Some(3));
    assert_eq!(ws.snapshot().viewing, Some(1));
    apply(&mut ws, UpdateSpace { id: first.clone() });
    assert_eq!(ws.snapshot().spaces[1].members, vec![0, 1, 2, 4, 5]);
    apply(&mut ws, DeleteSpace { id: first });
    assert_eq!(ws.snapshot().tabs, vec![0, 1, 2, 4, 5]);
    assert_eq!(ws.snapshot().active, None);
    assert_eq!(ws.snapshot().target, Some(3));
    assert_eq!(ws.snapshot().spaces[0].members, vec![1, 4]);
}

#[test]
fn tab_close_uses_the_correct_neighbor_and_only_reopens_in_this_layout() {
    let (_tmp, profile, mut ws) = fixture();
    ws.register(0, (0..4).map(|f| checkout(&profile, f, false)).collect())
        .unwrap();
    for repo in 0..4 {
        apply(&mut ws, Open { repo });
    }
    apply(&mut ws, SaveTabs { name: "Set".into() });
    apply(&mut ws, Select { repo: 1 });
    apply(&mut ws, Close { repo: 1 });
    assert_eq!(ws.snapshot().viewing, Some(2));
    apply(&mut ws, Close { repo: 0 });
    assert_eq!(ws.snapshot().viewing, Some(2));
    apply(&mut ws, Reopen {});
    apply(&mut ws, Reopen {});
    assert_eq!(ws.snapshot().tabs, vec![0, 1, 2, 3]);
    assert_eq!(ws.snapshot().viewing, Some(1));
    for repo in [0, 1, 3, 2] {
        apply(&mut ws, Close { repo });
    }
    assert_eq!(ws.snapshot().viewing, None);
    assert_eq!(ws.snapshot().target, Some(0));
    let id = ws.snapshot().active.unwrap();
    apply(&mut ws, OpenSpace { id });
    assert!(ws.preview(&Reopen {}).is_err());
    apply(&mut ws, Close { repo: 2 });
    drop(ws);
    let ws = Workspace::open(&profile).unwrap();
    assert_eq!(ws.snapshot().reopen, None);
    assert_eq!(ws.snapshot().tabs, vec![0, 1, 3]);
}

#[test]
fn favorites_aliases_sort_and_forgetting_respect_family_instance_and_stable_slots() {
    let (_tmp, profile, mut ws) = fixture();
    let a = checkout(&profile, 1, false);
    let b = checkout(&profile, 0, false);
    let c = checkout(&profile, 1, true);
    ws.register(0, vec![c.clone(), b.clone(), a.clone()])
        .unwrap();
    apply(
        &mut ws,
        Alias {
            repo: 0,
            name: "🔖 이름".into(),
        },
    );
    apply(&mut ws, Star { repo: 2 });
    let entries = ws.snapshot().entries;
    assert_eq!(entries.iter().map(|e| e.id).collect::<Vec<_>>(), [2, 0, 1]);
    assert!(entries[..2]
        .iter()
        .all(|e| e.starred && e.alias.as_deref() == Some("🔖 이름")));
    assert!(!entries[2].starred);
    assert!(ws
        .preview(&Forget {
            members: vec![1, 0]
        })
        .is_err());
    assert!(ws.entry(1).is_some());
    apply(&mut ws, Sort { path_order: true });
    assert_eq!(ws.snapshot().entries[0].id, 1);
    assert!(ws.preview(&MoveFamily { repo: 1, index: 1 }).is_err());
    apply(&mut ws, Sort { path_order: false });
    assert_eq!(ws.snapshot().entries[0].id, 2);
    apply(&mut ws, MoveFamily { repo: 1, index: 0 });
    assert_eq!(ws.snapshot().entries[0].id, 1);
    apply(&mut ws, Star { repo: 0 });
    apply(&mut ws, Open { repo: 0 });
    apply(&mut ws, Close { repo: 0 });
    assert!(ws.preview(&Forget { members: vec![0] }).is_err());
    apply(&mut ws, Open { repo: 1 });
    apply(&mut ws, Pin { repo: 1 });
    apply(
        &mut ws,
        Forget {
            members: vec![0, 2],
        },
    );
    assert_eq!(ws.snapshot().reopen, None);
    assert!(ws.entry(0).is_none());
    assert_eq!(
        ws.register(ws.snapshot().revision, vec![c]).unwrap(),
        vec![3]
    );
    let mut replacement = a;
    replacement.instance = format!("sha256:{}", "a".repeat(64));
    ws.register(ws.snapshot().revision, vec![replacement])
        .unwrap();
    let s = ws.snapshot();
    assert_eq!(s.entries[1].alias.as_deref(), Some("🔖 이름"));
    assert!(s.entries[2].alias.is_none());
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("sha256:"));
    assert!(!text.contains("git_dir"));
    assert!(!text.contains("member_id"));
    assert!(s.entries.iter().all(|entry| !entry.available));
}

#[test]
fn scoped_registration_preserves_root_proof_and_rejects_partial_or_stale_batches() {
    let (_tmp, profile, mut ws) = fixture();
    let scope = Scope {
        root: profile.clone(),
        proof: format!("v1:{}", "4".repeat(64)),
    };
    let mut c = checkout(&profile, 0, false);
    c.scope = Some(scope.clone());
    let digest = "5".repeat(64);
    assert!(ws.register(0, vec![c.clone()]).is_err());
    ws.register_scoped(0, vec![c.clone()], profile.clone(), digest.clone())
        .unwrap();
    let saved = fs::read(profile.join("workspace.json")).unwrap();
    assert!(ws
        .register_scoped(1, vec![c.clone()], profile.clone(), "6".repeat(64))
        .is_err());
    assert!(ws
        .register_scoped(1, vec![c.clone()], profile.join("other"), digest.clone())
        .is_err());
    let direct = checkout(&profile, 0, false);
    assert!(ws
        .register(1, vec![checkout(&profile, 1, false), direct])
        .is_err());
    let mut replacement = c.clone();
    replacement.member_id = format!("sha256:{}", "a".repeat(64));
    assert!(ws
        .register_scoped(1, vec![replacement], profile.clone(), digest.clone())
        .is_err());
    assert!(ws.apply(0, Open { repo: 0 }).is_err());
    assert_eq!(ws.snapshot().entries.len(), 1);
    assert_eq!(saved, fs::read(profile.join("workspace.json")).unwrap());
    drop(ws);
    let ws = Workspace::open(&profile).unwrap();
    assert_eq!(ws.root(0), Some((profile.as_path(), digest.as_str())));
    assert_eq!(ws.entry(0), Some(&c));
    assert!(!serde_json::to_string(&ws.snapshot())
        .unwrap()
        .contains(&scope.proof));
}

#[test]
fn bounds_reject_invalid_commands_without_mutating_the_profile() {
    let (_tmp, profile, mut ws) = fixture();
    let many = || (0..101).map(|i| checkout(&profile, i, false));
    assert!(ws.register(0, many().collect()).is_err());
    ws.register(0, many().take(33).collect()).unwrap();
    for repo in 0..32 {
        apply(&mut ws, Open { repo });
    }
    let before = fs::read(profile.join("workspace.json")).unwrap();
    for command in [
        Open { repo: 32 },
        Select { repo: 32 },
        Pin { repo: 32 },
        Close { repo: 32 },
        CreateSpace {
            name: "Empty".into(),
            members: vec![],
        },
        CreateSpace {
            name: "Duplicate".into(),
            members: vec![0, 0],
        },
        CreateSpace {
            name: "Over".into(),
            members: (0..33).collect(),
        },
        SaveTabs {
            name: " \n ".into(),
        },
        Alias {
            repo: 1,
            name: "x".repeat(65),
        },
        MoveTab {
            repo: 0,
            index: usize::MAX,
        },
    ] {
        assert!(ws.apply(ws.snapshot().revision, command).is_err());
    }
    assert!(ws
        .remember(
            31,
            Reading {
                first: 200_000,
                ..reading()
            }
        )
        .is_err());
    assert!(ws
        .remember(
            31,
            Reading {
                sha: "abcd".into(),
                ..reading()
            }
        )
        .is_err());
    assert!(ws
        .remember(
            31,
            Reading {
                pixel: f64::NAN,
                ..reading()
            }
        )
        .is_err());
    assert!(ws
        .remember(
            31,
            Reading {
                scope: "HEAD~1".into(),
                ..reading()
            }
        )
        .is_err());
    assert_eq!(fs::read(profile.join("workspace.json")).unwrap(), before);
    assert!(
        serde_json::from_value::<Action>(json!({"kind":"open","repo":0,"path":"elsewhere"}))
            .is_err()
    );
    assert!(matches!(
        serde_json::from_value::<Action>(json!({"kind":"sort","pathOrder":true})).unwrap(),
        Sort { path_order: true }
    ));
}

#[test]
fn lock_contention_lost_lock_and_concurrent_state_change_preserve_disk_and_memory() {
    let (_tmp, profile, mut ws) = fixture();
    assert!(Workspace::open(&profile).is_err());
    ws.register(0, vec![checkout(&profile, 1, false)]).unwrap();
    let path = profile.join("workspace.json");
    fs::write(&path, b"unrelated update").unwrap();
    assert!(ws.apply(1, Open { repo: 0 }).is_err());
    assert_eq!(ws.snapshot().viewing, None);
    assert_eq!(fs::read(&path).unwrap(), b"unrelated update");
    drop(ws);
    assert!(Workspace::open(&profile).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"unrelated update");

    let (_tmp, profile, mut ws) = fixture();
    ws.register(0, vec![checkout(&profile, 1, false)]).unwrap();
    let path = profile.join("workspace.json");
    let before = fs::read(&path).unwrap();
    let lock = profile.join("workspace.lock");
    // Some Windows filesystems disallow moving a live locked file entirely.
    let moved = fs::rename(&lock, profile.join("other.lock"));
    #[cfg(unix)]
    moved.as_ref().expect("move a synthetic advisory lock");
    if moved.is_ok() {
        assert!(ws.apply(1, Open { repo: 0 }).is_err());
        assert!(!lock.exists());
        assert_eq!(ws.snapshot().viewing, None);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn corrupt_or_future_profile_is_never_rewritten_or_silently_reset() {
    let (_tmp, profile, mut ws) = fixture();
    ws.register(0, vec![checkout(&profile, 0, false)]).unwrap();
    drop(ws);
    let path = profile.join("workspace.json");
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (pointer, bad) in [
        ("/version", json!(2)),
        ("/tabs", json!([123456])),
        ("/members/0/checkout/identity", json!("")),
        ("/members/0/checkout/git_dir", json!("relative")),
        (
            "/members/0/checkout/scope",
            json!({"root":profile,"proof":"broken"}),
        ),
        ("/members/0/family", json!(8)),
        ("/target", json!(17)),
    ] {
        let mut value = original.clone();
        *value.pointer_mut(pointer).unwrap() = bad;
        let data = serde_json::to_vec(&value).unwrap();
        fs::write(&path, &data).unwrap();
        assert!(Workspace::open(&profile).is_err(), "{pointer}");
        assert_eq!(fs::read(&path).unwrap(), data);
    }
    let mut value = original;
    value["future"] = json!(true);
    let data = serde_json::to_vec(&value).unwrap();
    fs::write(&path, &data).unwrap();
    assert!(Workspace::open(&profile).is_err());
    assert_eq!(fs::read(&path).unwrap(), data);
}

#[test]
fn profile_cannot_create_files_in_a_checkout_or_follow_a_hardlink() {
    let (tmp, profile, mut ws) = fixture();
    let folder = tmp.path().canonicalize().unwrap().join("local");
    fs::create_dir(&folder).unwrap();
    assert!(Workspace::open(&folder.join(".git")).is_err());
    assert!(!folder.join(".git").exists());
    fs::create_dir(folder.join(".git")).unwrap();
    assert!(Workspace::open(&folder.join("state")).is_err());
    assert!(!folder.join("state").exists());
    ws.register(0, vec![checkout(&profile, 0, false)]).unwrap();
    let path = profile.join("workspace.json");
    let before = fs::read(&path).unwrap();
    fs::hard_link(&path, profile.join("alias")).unwrap();
    assert!(ws.apply(1, Open { repo: 0 }).is_err());
    drop(ws);
    assert!(Workspace::open(&profile).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn symlink_and_shared_permissions_are_rejected_without_chmod_or_touching_the_destination() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let (tmp, profile, mut ws) = fixture();
    ws.register(0, vec![checkout(&profile, 0, false)]).unwrap();
    drop(ws);
    let file = profile.join("workspace.json");
    let elsewhere = profile.join("kept");
    fs::rename(&file, &elsewhere).unwrap();
    symlink(&elsewhere, &file).unwrap();
    let target = fs::read(&elsewhere).unwrap();
    assert!(Workspace::open(&profile).is_err());
    assert_eq!(fs::read(&elsewhere).unwrap(), target);
    let shortcut = tmp.path().canonicalize().unwrap().join("shortcut");
    symlink(&profile, &shortcut).unwrap();
    assert!(Workspace::open(&shortcut).is_err());
    let shared = tmp.path().canonicalize().unwrap().join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(Workspace::open(&shared).is_err());
    assert_eq!(
        fs::metadata(&shared).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert!(!shared.join("workspace.lock").exists());
}

#[test]
fn reopening_accepts_no_override_for_the_saved_checkout() {
    assert!(matches!(
        serde_json::from_value::<Action>(json!({"kind":"reopen"})).unwrap(),
        Reopen {}
    ));
    assert!(serde_json::from_value::<Action>(json!({"kind":"reopen","repo":5})).is_err());
}

#[test]
fn explicit_reapproval_binds_generation_without_transferring_to_another_checkout() {
    let (_tmp, profile, mut ws) = fixture();
    let old = checkout(&profile, 4, true);
    let other = checkout(&profile, 1, false);
    ws.register(0, vec![old.clone(), other.clone()]).unwrap();
    apply(&mut ws, Open { repo: 0 });
    ws.remember(0, reading()).unwrap();
    let revision = ws.snapshot().revision;
    let mut fresh = old.clone();
    fresh.identity = "c".repeat(64);
    fresh.branch = "renamed-topic".into();
    assert!(!ws.can_refresh(0, &old, None));
    assert!(ws.can_refresh(0, &fresh, None));
    assert!(!ws.can_refresh(1, &fresh, None));
    assert!(!ws.can_refresh(0, &fresh, Some((&profile, "different"))));
    for mismatch in [
        Checkout {
            instance: other.instance.clone(),
            ..fresh.clone()
        },
        Checkout {
            family: other.family.clone(),
            ..fresh.clone()
        },
        Checkout {
            member_id: other.member_id.clone(),
            ..fresh.clone()
        },
        Checkout {
            git_dir: other.git_dir.clone(),
            ..fresh.clone()
        },
        Checkout {
            main: true,
            ..fresh.clone()
        },
    ] {
        assert!(!ws.can_refresh(0, &mismatch, None));
        assert!(ws.register(revision, vec![mismatch]).is_err());
    }
    let replacement = Checkout {
        instance: old.instance.clone(),
        ..other
    };
    assert!(ws
        .register(revision, vec![fresh.clone(), replacement])
        .is_err());
    assert_eq!(ws.entry(0), Some(&old));
    assert_eq!(ws.register(revision, vec![fresh.clone()]).unwrap(), vec![0]);
    drop(ws);
    let ws = Workspace::open(&profile).unwrap();
    assert_eq!(ws.entry(0), Some(&fresh));
    assert!(!ws.can_refresh(0, &fresh, None));
    let snapshot = ws.snapshot();
    assert_eq!(snapshot.entries[0].reading, Some(reading()));
    assert_eq!(snapshot.target, Some(0));
    assert_eq!(snapshot.tabs, vec![0]);
    assert_eq!(snapshot.revision, revision + 1);
    assert!(!snapshot.entries[0].available);
}

#[test]
fn scoped_reapproval_requires_the_original_root_path_and_directory_generation() {
    let (_tmp, profile, mut ws) = fixture();
    let path = profile.join("collection");
    let digest = "6".repeat(64);
    let mut cached = checkout(&path, 0, false);
    cached.scope = Some(Scope {
        root: path.clone(),
        proof: format!("v1:{}", "a".repeat(64)),
    });
    ws.register_scoped(0, vec![cached.clone()], path.clone(), digest.clone())
        .unwrap();
    let mut updated = cached.clone();
    updated.scope.as_mut().unwrap().proof = format!("v1:{}", "b".repeat(64));
    assert!(ws.can_refresh(0, &updated, Some((&path, &digest))));
    assert!(!ws.can_refresh(0, &updated, Some((&path, &"c".repeat(64)))));
    assert!(!ws.can_refresh(0, &updated, None));
    let mut broader = updated.clone();
    broader.scope.as_mut().unwrap().root = profile.clone();
    assert!(!ws.can_refresh(0, &broader, Some((&profile, &digest))));
    assert!(ws
        .register_scoped(1, vec![broader], profile.clone(), digest.clone())
        .is_err());
    let direct = Checkout {
        scope: None,
        ..updated.clone()
    };
    assert!(!ws.can_refresh(0, &direct, None));
    assert!(ws.register(1, vec![direct]).is_err());
    assert!(ws
        .register_scoped(1, vec![updated.clone()], path.clone(), "c".repeat(64))
        .is_err());
    assert_eq!(ws.entry(0), Some(&cached));
    assert_eq!(ws.snapshot().roots.len(), 1);
    updated.identity = "b".repeat(64);
    assert_eq!(
        ws.register_scoped(1, vec![updated.clone()], path.clone(), digest.clone())
            .unwrap(),
        vec![0]
    );
    assert_eq!(ws.entry(0), Some(&updated));
    assert_eq!(ws.root(0), Some((path.as_path(), digest.as_str())));
}

#[test]
fn column_changes_only_publish_after_a_valid_save() {
    let (_temp, profile, mut ws) = fixture();
    let order = [
        "Graph",
        "Author",
        "Subject",
        "Commit",
        "Date",
        "Committer",
        "AuthorTime",
        "CommitTime",
        "Source",
        "Refs",
        "FullSha",
    ];
    let mut data =
        json!({"version":1,"order":order,"visible":["Author","Subject"],"widths":{"Commit":120}});
    ws.columns(Some(serde_json::from_value(data.clone()).unwrap()))
        .unwrap();
    let saved = fs::read(profile.join("workspace.json")).unwrap();
    drop(ws);
    let mut ws = Workspace::open(&profile).unwrap();
    assert_eq!(serde_json::to_value(ws.snapshot().columns).unwrap(), data);
    data["visible"] = json!(["Graph"]);
    assert!(ws
        .columns(Some(serde_json::from_value(data).unwrap()))
        .is_err());
    assert_eq!(fs::read(profile.join("workspace.json")).unwrap(), saved);
    ws.columns(None).unwrap();
    drop(ws);
    let reopened = Workspace::open(&profile).unwrap();
    assert!(reopened.snapshot().columns.is_none());
    assert_eq!(reopened.snapshot().revision, 0);
}

#[test]
fn ref_positions_survive_restart_are_case_sensitive_and_bounded() {
    let (_temp, profile, mut ws) = fixture();
    let row = checkout(&profile, 1, false);
    ws.register(0, vec![row]).unwrap();
    apply(&mut ws, Open { repo: 0 });
    for n in 0..40 {
        let mut hint = reading();
        hint.scope = format!("refs/heads/review-{n}");
        ws.remember(0, hint).unwrap();
    }
    for name in ["Main", "main", "Main"] {
        let mut hint = reading();
        hint.scope = format!("refs/heads/{name}");
        ws.remember(0, hint).unwrap();
    }
    drop(ws);
    let state = Workspace::open(&profile).unwrap().snapshot();
    let row = &state.entries[0];
    assert_eq!(row.reading.as_ref().unwrap().scope, "refs/heads/Main");
    assert_eq!(row.other_scopes[0].scope, "refs/heads/main");
    assert_eq!(row.other_scopes.len(), 31);
}
