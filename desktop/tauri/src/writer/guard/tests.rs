use super::*;
use std::fs::{self, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
use tempfile::TempDir;

const SIMPLE: &str = "[core]
    repositoryformatversion = 0
    filemode = true
    bare = false
    logallrefupdates = true
    ignorecase = true
    precomposeunicode = true
[user]
    name = Local Test
    email = user@example.invalid
";

// Filesystem-only controls: the core separately verifies index bytes,
// commit objects and the registered member before planning a write.
fn fixture() -> (TempDir, Checkout) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("Example");
    let git_dir = path.join(".git");
    for name in [
        "objects/info",
        "objects/pack",
        "refs/heads",
        "refs/tags",
        "logs/refs/heads",
    ] {
        fs::create_dir_all(git_dir.join(name)).unwrap();
    }
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(git_dir.join("config"), SIMPLE).unwrap();
    fs::write(
        git_dir.join("refs/heads/main"),
        format!("{}\n", "a".repeat(40)),
    )
    .unwrap();
    fs::write(git_dir.join("index"), "placeholder").unwrap();
    fs::write(path.join("notes.txt"), "draft").unwrap();
    (
        temp,
        Checkout {
            path,
            git_dir,
            family: "family".into(),
            instance: "repo".into(),
            member_id: "member".into(),
            identity: "id".into(),
            name: "Example".into(),
            branch: "main".into(),
            main: true,
            scope: None,
        },
    )
}

#[test]
fn ordinary_loose_checkout_and_completed_records_are_eligible() {
    let (_temp, checkout) = fixture();
    let original = capture(&checkout).unwrap();
    original.recheck(&checkout).unwrap();
    let admin = &checkout.git_dir;
    for name in ["objects/09", "super-git-stage", "super-git-commits"] {
        fs::create_dir(admin.join(name)).unwrap();
    }
    fs::write(admin.join("objects/09").join("a".repeat(38)), []).unwrap();
    let attempt = uuid::Uuid::new_v4();
    for name in [
        "before-abc123.index".to_owned(),
        "before-abc123.json".to_owned(),
        format!("attempt-{attempt}.issued"),
        format!("attempt-{attempt}.json"),
    ] {
        fs::write(admin.join("super-git-stage").join(name), []).unwrap();
    }
    for ext in ["json", "binding"] {
        fs::write(
            admin.join(format!("super-git-commits/{}.{ext}", "1".repeat(64))),
            [],
        )
        .unwrap();
    }
    capture(&checkout).unwrap();
}

#[test]
fn residual_authority_and_inflight_operations_fail_closed() {
    for name in [
        "hooks/pre-commit",
        "hooks/reference-transaction",
        "config.worktree",
        "commondir",
        "worktrees/other/gitdir",
        "objects/info/alternates",
        "objects/pack/example.pack",
        "refs/replace/deadbeef",
        "packed-refs",
        "shallow",
        "ORIG_HEAD",
        "HEAD.lock",
        "index.lock",
        "logs/refs/heads/main.lock",
        "MERGE_HEAD",
        "rebase-merge/head-name",
        "SHAREDINDEX.invalid",
        "super-git-stage/pending.json",
        "super-git-commits/pending.json",
        "super-git-stage/attempt-x.issued",
    ] {
        let (_temp, checkout) = fixture();
        let file = checkout.git_dir.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "unused").unwrap();
        assert!(capture(&checkout).is_err(), "{name}");
    }
}

#[test]
fn links_and_shared_write_access_cannot_redirect_publication() {
    for name in [
        ".git/config",
        ".git/HEAD",
        ".git/index",
        ".git/refs/heads/main",
        ".git/logs/refs/heads/main",
        ".git/super-git-stage/before-123456.index",
        ".git/super-git-commits/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.binding",
        ".git/objects/0a/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "notes.txt",
    ] {
        let (temp, checkout) = fixture();
        let path = checkout.path.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let other = temp.path().join("other");
        fs::write(&other, fs::read(&path).unwrap_or_default()).unwrap();
        if path.exists() {
            fs::remove_file(&path).unwrap();
        }
        fs::hard_link(&other, &path).unwrap();
        assert!(capture(&checkout).is_err(), "{name}");
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(capture(&checkout).is_err(), "{name}");
    }
    let (temp, checkout) = fixture();
    let receipt = checkout.git_dir.join("super-git-commits");
    symlink(temp.path(), &receipt).unwrap();
    assert!(capture(&checkout).is_err());
    fs::remove_file(receipt).unwrap();
    fs::set_permissions(&checkout.git_dir, Permissions::from_mode(0o770)).unwrap();
    assert!(capture(&checkout).is_err());
}

#[test]
fn a_replaced_parent_or_same_name_ancestor_cannot_inherit_approval() {
    let (temp, checkout) = fixture();
    let guard = capture(&checkout).unwrap();
    let parent = checkout.git_dir.join("refs/heads");
    let old = temp.path().join("old");
    fs::rename(&parent, &old).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::copy(old.join("main"), parent.join("main")).unwrap();
    assert!(capture(&checkout).is_ok());
    assert!(guard.recheck(&checkout).is_err());
    let alias = temp.path().join("alias");
    symlink(&checkout.path, &alias).unwrap();
    let redirected = Checkout {
        git_dir: alias.join(".git"),
        path: alias,
        ..checkout
    };
    assert!(capture(&redirected).is_err());
}

#[test]
fn plain_local_settings_are_bound_even_when_an_edit_remains_supported() {
    let (_temp, checkout) = fixture();
    let guard = capture(&checkout).unwrap();
    let config = checkout.git_dir.join("config");
    for extra in [
        "[include]\npath = extra",
        "[alias]\nx = !echo",
        "[core]\nhooksPath = tools",
        "[filter \"test\"]\nprocess = tool",
        "[core]\nfsmonitor = command",
        "[core]\nbare = true",
        "[user]\nname = Changed",
        "[core]\nfilemode = true",
        "[remote \"origin\"]\nurl = local",
    ] {
        fs::write(&config, format!("{SIMPLE}{extra}\n")).unwrap();
        assert!(capture(&checkout).is_err(), "{extra}");
    }
    fs::write(config, SIMPLE.replace("Local Test", "Other Person")).unwrap();
    assert!(capture(&checkout).is_ok());
    assert!(guard.recheck(&checkout).is_err());
}

#[test]
fn reject_symbolic_branch_aliases_and_mismatched_checkouts() {
    let (_temp, mut checkout) = fixture();
    checkout.main = false;
    assert!(capture(&checkout).is_err());
    checkout.main = true;
    checkout.branch = "other".into();
    assert!(capture(&checkout).is_err());
    checkout.branch = "main".into();
    fs::write(
        checkout.git_dir.join("refs/heads/main"),
        "ref: refs/heads/other\n",
    )
    .unwrap();
    assert!(capture(&checkout).is_err());
}

#[test]
fn a_valid_new_head_does_not_reuse_the_previous_guard() {
    let (_temp, mut checkout) = fixture();
    let before = capture(&checkout).unwrap();
    let heads = checkout.git_dir.join("refs/heads");
    fs::rename(heads.join("main"), heads.join("topic")).unwrap();
    fs::write(checkout.git_dir.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
    checkout.branch = "topic".into();
    assert!(capture(&checkout).is_ok());
    assert!(before.recheck(&checkout).is_err());
}

#[test]
fn nested_markers_and_redirected_or_oversized_trees_fail_closed() {
    for name in ["inner/.git", ".gitmodules", "sub/.gitattributes"] {
        let (_temp, checkout) = fixture();
        let path = checkout.path.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "unused").unwrap();
        assert!(capture(&checkout).is_err());
    }
    let (_temp, checkout) = fixture();
    fs::create_dir_all(checkout.path.join("nested/".repeat(17))).unwrap();
    assert!(matches!(Guard::inspect(&checkout), Err(LIMIT)));
}
