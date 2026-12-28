use std::fs;
use std::os::unix::fs::symlink;
use std::time::Duration;

use super::*;

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::Builder::new()
        .prefix("sg-discovery-")
        .tempdir()
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    assert!(root.ancestors().all(|path| !path.join(".git").exists()));
    (temp, root)
}

// The OS temporary directory itself can be hidden. Exercise the descriptor
// walk below a private test folder without relaxing the real picker policy.
fn folder(root: &Path) -> Folder {
    let fd = open(root, directory_flags(), Mode::empty()).unwrap();
    Folder {
        path: root.to_owned(),
        info: fstat(&fd).unwrap(),
        fd,
    }
}

fn walk(root: &Path) -> Walk {
    let mut walk = Walk::default();
    walk.descend(folder(root), 0, Instant::now() + Duration::from_secs(15))
        .unwrap();
    walk
}

#[test]
fn skip_links_caches_and_nested_checkouts_even_below_broken_markers() {
    let (_temp, root) = fixture();
    for name in [
        ".private",
        "node_modules",
        "target",
        "Editor.app",
        "archive",
        "invalid",
        "alias-marker",
        "a/b/c/d/e/f",
    ] {
        fs::create_dir_all(root.join(name).join("nested/.git")).unwrap();
    }
    fs::create_dir_all(root.join("archive/objects")).unwrap();
    fs::write(root.join("archive/HEAD"), "ref: refs/heads/main").unwrap();
    fs::write(root.join("invalid/.git"), "not a valid pointer").unwrap();
    symlink(&root, root.join("cycle")).unwrap();
    symlink(&root, root.join("alias-marker/.git")).unwrap();
    fs::create_dir_all(root.join("별빛 정원/.git")).unwrap();
    let found = walk(&root);
    assert_eq!(found.markers.len(), 2);
    assert_eq!(found.markers[0].path, root.join("invalid"));
    assert_eq!(found.markers[1].path, root.join("별빛 정원"));
    assert_eq!(found.issues.count, 4);
    assert_eq!(
        found
            .issues
            .rows
            .iter()
            .filter(|row| row.reason == LINK)
            .count(),
        2
    );
    assert!(found.partial.is_none());
}

#[test]
fn a_saved_root_survives_additions_but_the_original_walk_does_not() {
    let (_temp, root) = fixture();
    let parent = root.join("projects");
    fs::create_dir_all(parent.join("empty")).unwrap();
    fs::create_dir_all(parent.join("linked")).unwrap();
    let marker = parent.join("linked/.git");
    fs::write(&marker, "gitdir: missing").unwrap();
    let id = folder(&parent).root_id();
    let original = walk(&parent).digest();
    assert_eq!(original, walk(&parent).digest());
    fs::write(&marker, "gitdir: changed-pointer").unwrap();
    let changed = walk(&parent).digest();
    assert_ne!(original, changed);
    fs::create_dir(parent.join("empty/child")).unwrap();
    assert_ne!(changed, walk(&parent).digest());
    assert_eq!(id, folder(&parent).root_id());
    fs::rename(&parent, root.join("retired")).unwrap();
    fs::create_dir(&parent).unwrap();
    assert_ne!(id, folder(&parent).root_id());
}

#[test]
fn limits_do_not_hide_skips_or_claim_an_exhaustive_search() {
    let (_temp, root) = fixture();
    fs::create_dir(root.join("a")).unwrap();
    for i in 0..105 {
        symlink(&root, root.join(format!("x-{i}"))).unwrap();
    }
    let found = walk(&root);
    assert_eq!(found.issues.count, 105);
    assert_eq!(found.issues.rows.len(), 100);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut full = Walk {
        directories: DIRECTORIES - 1,
        ..Default::default()
    };
    full.descend(folder(&root), 0, deadline).unwrap();
    assert_eq!(full.directories, DIRECTORIES);
    assert!(full.partial.unwrap().contains("2,000"));
    let mut crowded = Walk {
        listed: ENTRIES,
        ..Default::default()
    };
    crowded.descend(folder(&root), 0, deadline).unwrap();
    assert!(crowded.partial.unwrap().contains("20,000"));
    assert_eq!(
        Walk::default().descend(folder(&root), 0, Instant::now()),
        Err(TIMEOUT)
    );
}

#[test]
fn broad_or_nonliteral_roots_are_rejected_before_search() {
    for path in [
        "/",
        "/Users",
        "/Users/sample",
        "/Volumes/example",
        "/private/tmp",
        "/project//folder",
        "/project/./folder",
        "/project/../folder",
        "relative",
    ] {
        assert!(Folder::root(Path::new(path)).is_err());
    }
}

#[test]
fn earlier_member_approval_detects_pointer_head_and_shared_settings_drift() {
    let (_temp, root) = fixture();
    let primary = root.join("project");
    let common = primary.join(".git");
    let admin = common.join("worktrees/side");
    let linked = root.join("side");
    fs::create_dir_all(&admin).unwrap();
    fs::create_dir(&linked).unwrap();
    for (path, text) in [
        (common.join("HEAD"), "ref: refs/heads/main"),
        (common.join("config"), "[core]\nbare = false"),
        (
            linked.join(".git"),
            "gitdir: ../project/.git/worktrees/side",
        ),
        (admin.join("gitdir"), "../../../side/.git"),
        (admin.join("commondir"), "../.."),
        (admin.join("HEAD"), "ref: refs/heads/side"),
    ] {
        fs::write(path, text).unwrap();
    }

    let parent = folder(&root);
    let side = || approval::witness(&parent, &linked, &admin, false).unwrap();
    let main = || approval::witness(&parent, &primary, &common, true).unwrap();
    let mut last = side();
    assert_eq!(last, side());
    let saved_main = main();
    for path in [
        admin.join("HEAD"),
        admin.join("gitdir"),
        admin.join("commondir"),
        admin.join("config.worktree"),
        linked.join(".git"),
        common.join("config"),
        common.join("config.worktree"),
    ] {
        fs::write(path, "changed").unwrap();
        let after = side();
        assert_ne!(after, last);
        last = after;
    }
    assert_ne!(main(), saved_main);
    assert!(approval::witness(&parent, &linked, &root.join("../outside/.git"), false).is_err());
    assert!(approval::witness(&parent, &linked, &admin, true).is_err());
    fs::rename(admin.join("HEAD"), admin.join("old")).unwrap();
    symlink(common.join("HEAD"), admin.join("HEAD")).unwrap();
    assert!(approval::witness(&parent, &linked, &admin, false).is_err());
    fs::rename(&admin, common.join("moved")).unwrap();
    symlink(common.join("moved"), &admin).unwrap();
    assert!(approval::witness(&parent, &linked, &admin, false).is_err());
}
