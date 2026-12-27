use std::os::unix::fs::{symlink, PermissionsExt};

use super::*;

fn target() -> Target {
    Target {
        path: "/fixture".into(),
        git_dir: "/fixture/.git".into(),
        family: "family".into(),
        instance: "instance".into(),
        member_id: "member".into(),
        branch: "main".into(),
        head: "a".repeat(40),
        upstream: "refs/remotes/origin/main".into(),
        upstream_tip: Some("b".repeat(40)),
    }
}

#[test]
fn only_the_same_destination_checkout_family_and_tracking_tip_match() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("fetch-bases");
    fs::create_dir(&folder).unwrap();
    let dir = folder.as_path();
    let item = target();
    assert!(matches(dir, "origin", &item).is_none());
    save(dir, "origin", &item).unwrap();
    assert_eq!(matches(dir, "origin", &item), item.upstream_tip);
    assert!(matches(dir, "other", &item).is_none());
    for other in [
        Target {
            family: "clone".into(),
            ..target()
        },
        Target {
            instance: "replaced".into(),
            ..target()
        },
        Target {
            upstream: "refs/remotes/origin/topic".into(),
            ..target()
        },
        Target {
            upstream_tip: Some(item.head.clone()),
            ..target()
        },
        Target {
            upstream_tip: None,
            ..target()
        },
    ] {
        assert!(matches(dir, "origin", &other).is_none());
    }
    // Private local tips are independent of the origin's tracking history.
    let other = Target {
        head: "c".repeat(40),
        branch: "personal".into(),
        ..target()
    };
    assert_eq!(matches(dir, "origin", &other), item.upstream_tip);
    let (file, _) = record(dir, "origin", &item, &profile(dir, false).unwrap()).unwrap();
    let saved = fs::read_to_string(file).unwrap();
    for secret in [
        "origin",
        "family",
        "instance",
        &item.head,
        item.upstream_tip.as_ref().unwrap(),
    ] {
        assert!(!saved.contains(secret));
    }
}

#[test]
fn corrupt_or_redirected_receipts_never_supply_an_object_id() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("fetch-bases");
    fs::create_dir(&folder).unwrap();
    let dir = folder.as_path();
    let item = target();
    let (file, data) = record(dir, "source", &item, &profile(dir, true).unwrap()).unwrap();
    save(dir, "source", &item).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches(dir, "source", &item).is_none());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&file, vec![b'0'; data.len()]).unwrap();
    assert!(matches(dir, "source", &item).is_none());
    let other = dir.join("elsewhere");
    fs::write(&file, &data).unwrap();
    fs::rename(&file, &other).unwrap();
    symlink(&other, &file).unwrap();
    assert!(matches(dir, "source", &item).is_none());
    assert!(save(dir, "source", &item).is_none());
    assert_eq!(fs::read(other).unwrap(), data);
}
