use super::*;
use crate::reader::Repository;
use super_git_core::git::log::catalog::{Primary, QuarantinedSlot, TagTip};

fn grant(root: &Path) -> Primary {
    // Deliberately absent on disk. Inspecting a saved receipt cannot depend
    // on reading either the main source or any linked worktree.
    let path = root.join("별빛 정원");
    Primary {
        git_dir: path.join(".git"),
        path,
        name: "별빛 정원".into(),
        family: format!("sha256:{:064x}", 3),
        instance: format!("sha256:{:064x}", 4),
        member_id: format!("sha256:{:064x}", 5),
        branch: "topic/초안".into(),
        head: "c".repeat(40),
        refs: vec!["c".repeat(40), "d".repeat(40)],
        tags: vec![TagTip {
            oid: "e".repeat(40),
            peeled: None,
            packed: false,
        }],
        proof: format!("v3:{:064x}", 6),
        slots: vec![QuarantinedSlot {
            name: "other".into(),
            locked: true,
        }],
    }
}

fn profile(root: &Path, role: &str) -> PathBuf {
    let dir = root.join("organizer/v1").join(role);
    fs::create_dir_all(&dir).unwrap();
    dir.join("profile")
}

#[test]
fn main_record_cannot_cross_roles_or_legacy_copy_names() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for role in ["local", "local-test_1", "main-check-test_2"] {
        let path = profile(&root, role);
        let mut ws = Workspace::open(&path).unwrap();
        assert_eq!(main_profile(&path), crate::STANDARD_ORGANIZER);
        assert_eq!(
            ws.save_main(&grant(&root)).is_ok(),
            crate::STANDARD_ORGANIZER
        );
        assert_eq!(
            path.join("workspace.json").exists(),
            crate::STANDARD_ORGANIZER
        );
    }
    for role in [
        "practice-v1",
        "practice-check-run",
        "workspace-check-run",
        "local-copy-123",
        "local-",
        "main-check-",
    ] {
        let path = profile(&root, role);
        assert!(!main_profile(&path));
    }
    for lab in [
        "writer-lab",
        "fetch-lab",
        "primary-refs",
        "primary-refs-large",
        "work-changes",
        "selection-preview",
        "branch-manager",
    ] {
        let path = profile(&root.join(lab), "local");
        assert!(!main_profile(&path));
        let mut ws = Workspace::open(&path).unwrap();
        assert!(ws.save_main(&grant(&root)).is_err());
        assert!(!path.join("workspace.json").exists());
    }
}

#[test]
fn the_receipt_is_bound_to_every_observed_field() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = profile(&root, "local");
    let mut ws = Workspace::open(&path).unwrap();
    let observed = grant(&root);
    if !crate::STANDARD_ORGANIZER {
        assert!(ws.save_main(&observed).is_err());
        assert!(ws.main_record().is_err());
        return;
    }
    ws.save_main(&observed).unwrap();
    let record = ws.main_record().unwrap().unwrap();
    assert!(record.matches(&observed));
    for (key, value) in [
        ("/path", json!(root.join("other/별빛 정원"))),
        ("/name", json!("different")),
        ("/git_dir", json!(root.join(".git"))),
        ("/branch", json!("topic/other")),
        ("/head", json!("a".repeat(40))),
        ("/family", json!(format!("sha256:{:064x}", 8))),
        ("/instance", json!(format!("sha256:{:064x}", 8))),
        ("/member_id", json!(format!("sha256:{:064x}", 8))),
        ("/proof", json!(format!("v3:{:064x}", 9))),
        ("/refs/1", json!("e".repeat(40))),
        ("/tags/0/packed", json!(true)),
        ("/slots/0/locked", json!(false)),
    ] {
        let mut changed = json!(&observed);
        *changed.pointer_mut(key).unwrap() = value;
        assert!(
            !record.matches(&serde_json::from_value(changed).unwrap()),
            "{key}"
        );
    }
    let before = fs::read(path.join("workspace.json")).unwrap();
    assert!(ws.save_main(&observed).is_err());
    assert!(ws.entry(0).is_none());
    assert_eq!(ws.snapshot().revision, 1);
    assert_eq!(fs::read(path.join("workspace.json")).unwrap(), before);
    let saved: serde_json::Value = serde_json::from_slice(&before).unwrap();
    for field in [
        "refs",
        "tags",
        "family",
        "git_dir",
        "instance",
        "member_id",
        "proof",
    ] {
        assert!(saved["main_record"].get(field).is_none());
    }
    let file = path.join("workspace.json");
    fs::write(&file, b"{}").unwrap();
    assert!(ws.main_record().is_err());
    assert!(ws.forget_main().is_err());
    assert_eq!(fs::read(file).unwrap(), b"{}");
    assert!(!observed.path.exists());
}

#[test]
fn confirmation_paths_require_the_exact_local_spelling() {
    assert!(valid_main_path(Path::new("/sample/별빛 정원")));
    for path in [
        "relative",
        "/sample/./root",
        "/sample//root",
        "/sample/../root",
        "/sample/root/",
        "/sample/.GiT/root",
        "/sample/root:tail",
        "/sample/\u{202e}root",
        "/sample/root\u{200b}",
        "/sample/root\n",
    ] {
        assert!(!valid_main_path(Path::new(path)));
    }
    assert!(!valid_main_path(Path::new(&format!(
        "/{}",
        "x".repeat(1023)
    ))));
}

#[test]
fn invalid_display_fields_cannot_be_saved() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = profile(&root, "local");
    let mut ws = Workspace::open(&path).unwrap();
    let observed = grant(&root);
    for (key, value) in [
        ("/path", json!("relative/별빛 정원")),
        ("/path", json!(root.join("../별빛 정원"))),
        ("/path", json!(root.join("a\u{202e}/별빛 정원"))),
        ("/name", json!("another")),
        ("/head", json!("0".repeat(40))),
        ("/branch", json!("\nmain")),
        ("/slots/0/name", json!("../path")),
        (
            "/slots",
            json!([{"name":"other","locked":true},{"name":"Other","locked":false}]),
        ),
    ] {
        let mut changed = json!(&observed);
        *changed.pointer_mut(key).unwrap() = value;
        assert!(
            ws.save_main(&serde_json::from_value(changed).unwrap())
                .is_err(),
            "{key}"
        );
    }
    assert!(!path.join("workspace.json").exists());
    assert_eq!(ws.snapshot().revision, 0);
}

#[test]
fn receipt_lifecycle_keeps_tabs_space_reading_target_and_draft() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = profile(&root, "local");
    let file = path.join("workspace.json");
    let mut ws = Workspace::open(&path).unwrap();
    let rows = vec![checkout(&root, 0, false), checkout(&root, 1, false)];
    let repo = Repository {
        id: 0,
        name: rows[0].name.clone(),
        branch: Some(rows[0].branch.clone()),
        head: Some("a".repeat(40)),
        identity: rows[0].identity.clone(),
        available: true,
        reason: None,
    };
    ws.register(0, rows).unwrap();
    apply(&mut ws, Open { repo: 0 });
    apply(&mut ws, Pin { repo: 0 });
    apply(&mut ws, Open { repo: 1 });
    apply(&mut ws, SaveTabs { name: "two".into() });
    ws.remember(1, reading()).unwrap();
    let draft = ws.draft(Some(&repo), DraftRequest::Open {}).unwrap();
    ws.draft(
        Some(&repo),
        DraftRequest::Save {
            token: draft.token,
            message: "초안 A".into(),
        },
    )
    .unwrap();
    let old = fs::read(&file).unwrap();
    let mut expected: serde_json::Value = serde_json::from_slice(&old).unwrap();
    assert!(expected.get("main_record").is_none());
    let mut before = json!(ws.snapshot());
    drop(ws);
    let mut ws = Workspace::open(&path).unwrap();
    let observed = grant(&root);
    if !crate::STANDARD_ORGANIZER {
        assert!(ws.save_main(&observed).is_err());
        assert_eq!(fs::read(&file).unwrap(), old);
        return;
    }
    assert!(ws.main_record().unwrap().is_none());
    ws.save_main(&observed).unwrap();
    let saved = fs::read(&file).unwrap();
    drop(ws);

    // A copied profile cannot recover the inspection receipt, but the user
    // can still view the previous draft without touching the saved path.
    let peer = profile(&root, "local-copytest");
    drop(Workspace::open(&peer).unwrap());
    let copied = peer.join("workspace.json");
    fs::copy(&file, &copied).unwrap();
    let mut other = Workspace::open(&peer).unwrap();
    assert!(other.main_record().is_err());
    assert!(other.forget_main().is_err());
    assert_eq!(
        other
            .draft(Some(&repo), DraftRequest::Open {})
            .unwrap()
            .review_message()
            .unwrap(),
        Some("초안 A")
    );
    assert_eq!(fs::read(&copied).unwrap(), saved);

    let mut reopened = Workspace::open(&path).unwrap();
    assert!(reopened.main_record().unwrap().unwrap().matches(&observed));
    before["revision"] = json!(before["revision"].as_u64().unwrap() + 1);
    assert_eq!(before, json!(reopened.snapshot()));
    reopened.forget_main().unwrap();
    assert!(reopened.main_record().unwrap().is_none());
    assert!(reopened.forget_main().is_err());
    expected["revision"] = json!(expected["revision"].as_u64().unwrap() + 2);
    assert_eq!(
        expected,
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap()
    );
}
