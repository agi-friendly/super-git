use std::os::unix::fs::symlink;
use std::process::Command;

use super::*;
use crate::git::log::overview::{inspect_history, OverviewRequest};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_AUTHOR_NAME", "Example")
        .env("GIT_AUTHOR_EMAIL", "demo@example.invalid")
        .env("GIT_COMMITTER_NAME", "Example")
        .env("GIT_COMMITTER_EMAIL", "demo@example.invalid")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn target(path: &Path) -> Target {
    let page = inspect_history(OverviewRequest {
        path: fs::canonicalize(path).unwrap(),
        git_dir: None,
        family: None,
        instance: None,
    })
    .unwrap();
    Target {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        head: page.head.unwrap(),
        branch: page.branch.unwrap(),
        upstream: page.upstream.unwrap(),
        upstream_tip: page.upstream_tip,
    }
}

fn setup() -> (tempfile::TempDir, Target) {
    let temp = tempfile::tempdir().unwrap();
    let path = fs::canonicalize(temp.path()).unwrap();
    let source = path.join("remote origin.git");
    git(
        &path,
        &[
            "init",
            "-q",
            "--object-format=sha1",
            "--bare",
            "-b",
            "main",
            source.to_str().unwrap(),
        ],
    );
    let repo = path.join("client");
    git(
        &path,
        &["init", "-q", "--object-format=sha1", "-b", "main", "client"],
    );
    git(&repo, &["commit", "-qm", "Base", "--allow-empty"]);
    git(
        &repo,
        &["remote", "add", "origin", source.to_str().unwrap()],
    );
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&repo, &["branch", "--set-upstream-to=origin/main"]);
    (temp, target(&repo))
}

#[test]
fn exact_mapping_supports_main_linked_and_missing_tracking_refs() {
    let (temp, main) = setup();
    let linked = temp.path().join("review tree");
    git(
        &main.path,
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    git(&linked, &["config", "branch.review.remote", "origin"]);
    git(
        &linked,
        &["config", "branch.review.merge", "refs/heads/other/topic"],
    );
    let review = target(&linked);
    let first = inspect(&main).unwrap();
    let second = inspect(&review).unwrap();
    assert_eq!(first.common, second.common);
    assert_eq!(first.source, second.source);
    assert_eq!(first.config_id, second.config_id);
    assert_eq!(first.branch, "main");
    assert_eq!(second.branch, "other/topic");
    assert!(review.upstream_tip.is_none());
    git(&main.path, &["config", "user.name", "New User"]);
    assert_ne!(inspect(&main).unwrap().config_id, first.config_id);
}

#[test]
fn stale_checkout_branch_and_tips_are_rejected_before_writing() {
    let (_temp, main) = setup();
    let index = fs::read(main.git_dir.join("index")).unwrap();
    let refs = git(&main.path, &["for-each-ref"]);
    let mut stale = main.clone();
    stale.family = "wrong".into();
    assert!(inspect(&stale).is_err());
    let mut stale = main.clone();
    stale.instance = "wrong".into();
    assert!(inspect(&stale).is_err());
    let mut stale = main.clone();
    stale.head = "a".repeat(40);
    assert!(inspect(&stale).is_err());
    let mut stale = main.clone();
    stale.branch = "other".into();
    assert!(inspect(&stale).is_err());
    let mut stale = main.clone();
    stale.upstream_tip = None;
    assert!(inspect(&stale).is_err());
    let mut stale = main.clone();
    stale.upstream = "refs/remotes/origin/other".into();
    assert!(inspect(&stale).is_err());
    fs::write(main.git_dir.join("MERGE_HEAD"), &main.head).unwrap();
    assert!(inspect(&main).is_err());
    assert_eq!(refs, git(&main.path, &["for-each-ref"]));
    assert_eq!(index, fs::read(main.git_dir.join("index")).unwrap());
}

#[test]
fn unsupported_settings_and_duplicate_refspecs_do_not_expose_config_values() {
    let (_temp, main) = setup();
    let config = main.git_dir.join("config");
    let base = fs::read_to_string(&config).unwrap();
    for extra in [
        "[include]\n path = private",
        "[includeIf \"gitdir:*/\"]\n path = private",
        "[url \"private\"]\n insteadOf = /",
        "[remote \"origin\"]\n fetch = +refs/heads/*:refs/remotes/origin/*",
        "[remote \"origin\"]\n mirror = true",
        "[remote \"origin\"]\n uploadpack = private",
        "[remote \"origin\"]\n promisor = true",
        "[remote \"origin\"]\n url = private",
        "[core]\n hooksPath = private",
        "[core]\n fsmonitor = private",
        "[core]\n sshCommand = private",
        "[credential]\n helper = private",
        "[filter \"test\"]\n clean = private",
        "[extensions]\n worktreeConfig = true",
    ] {
        fs::write(&config, format!("{base}\n{extra}\n")).unwrap();
        assert_eq!(inspect(&main).err(), Some(CONFIG));
    }
}

#[test]
fn only_a_plain_canonical_bare_path_is_eligible() {
    let (temp, main) = setup();
    let alias = temp.path().join("alias");
    symlink(temp.path().join("remote origin.git"), &alias).unwrap();
    for url in [
        "file:///private",
        "https://example.invalid/private",
        "ssh://example.invalid/private",
        "ext::private",
        "../private",
        alias.to_str().unwrap(),
        main.git_dir.to_str().unwrap(),
    ] {
        git(&main.path, &["config", "remote.origin.url", url]);
        assert_eq!(inspect(&main).err(), Some(SOURCE));
    }
}

#[test]
fn redirected_storage_logs_and_symbolic_destinations_are_rejected() {
    let (temp, main) = setup();
    let outside = temp.path().join("external");
    for name in ["objects", "refs/remotes/origin", "logs/refs/remotes/origin"] {
        let original = main.git_dir.join(name);
        fs::rename(&original, &outside).unwrap();
        symlink(&outside, &original).unwrap();
        assert!(inspect(&main).is_err());
        fs::remove_file(&original).unwrap();
        fs::rename(&outside, &original).unwrap();
    }
    for name in [
        "shallow",
        "objects/info/alternates",
        "objects/pack/pack-test.promisor",
        "config.worktree",
    ] {
        let marker = main.git_dir.join(name);
        fs::write(&marker, "").unwrap();
        assert!(inspect(&main).is_err());
        fs::remove_file(marker).unwrap();
    }
    let destination = main.git_dir.join(&main.upstream);
    fs::hard_link(&destination, &outside).unwrap();
    assert!(inspect(&main).is_err());
    fs::remove_file(&outside).unwrap();
    fs::write(&destination, "ref: refs/heads/main\n").unwrap();
    assert!(inspect(&main).is_err());
}

#[test]
fn branch_names_cannot_inject_revisions_options_or_transactions() {
    for name in ["main", "feature/guide-notes", "Atlas-Review", "release/1.0"] {
        assert!(valid_branch(name));
    }
    for name in [
        "",
        "HEAD",
        "main\ncommit",
        "-f",
        "refs/heads/main",
        "a/.git",
        "a/../b",
        "a//b",
        "a@{1}",
        "a.lock/topic",
        "a..b",
        "a^",
        "a:path",
        "a b",
        "a/",
        &"f".repeat(40),
    ] {
        assert!(!valid_branch(name));
    }
}

#[test]
fn spelling_is_exact_for_loose_packed_and_missing_tracking_refs() {
    let (_temp, mut main) = setup();
    git(&main.path, &["update-ref", "-d", &main.upstream]);
    git(
        &main.path,
        &["update-ref", "refs/remotes/origin/Main", "HEAD"],
    );
    assert!(inspect(&main).is_err());
    main.upstream_tip = None;
    assert!(inspect(&main).is_err());
    git(&main.path, &["pack-refs", "--all", "--prune"]);
    assert!(inspect(&main).is_err());

    git(
        &main.path,
        &["config", "branch.main.merge", "refs/heads/topic/new"],
    );
    main.upstream = "refs/remotes/origin/topic/new".into();
    assert!(inspect(&main).is_ok());
    git(
        &main.path,
        &["update-ref", "refs/remotes/origin/Topic/existing", "HEAD"],
    );
    assert!(inspect(&main).is_err());
}

#[test]
fn tracking_updates_must_not_move_other_checkouts_through_symbolic_refs() {
    let (temp, main) = setup();
    let linked = temp.path().join("review");
    git(
        &main.path,
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    let remote_head = "refs/remotes/origin/HEAD";
    git(&main.path, &["symbolic-ref", remote_head, &main.upstream]);
    assert!(inspect(&main).is_ok());
    git(
        &main.path,
        &["symbolic-ref", "refs/heads/review", &main.upstream],
    );
    assert!(inspect(&main).is_err());
    git(
        &main.path,
        &["update-ref", "--no-deref", "refs/heads/review", "HEAD"],
    );
    git(&linked, &["symbolic-ref", "HEAD", &main.upstream]);
    assert!(inspect(&main).is_err());

    git(&linked, &["symbolic-ref", "HEAD", "refs/heads/review"]);
    git(&linked, &["branch", "--set-upstream-to=origin/main"]);
    let review = target(&linked);
    assert!(inspect(&review).is_ok());
    git(&main.path, &["symbolic-ref", "HEAD", &main.upstream]);
    assert!(inspect(&review).is_err());
}

#[test]
fn demo_source_rejects_parent_components_and_links_before_opening_sender_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let remotes = root.join("remotes");
    let actual = remotes.join("example.git");
    fs::create_dir_all(&actual).unwrap();
    let outside = root.join("other");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, remotes.join("link")).unwrap();
    assert!(check_demo_source(&actual, root).is_ok());
    for path in [
        outside,
        remotes.join("../other"),
        remotes.join("link"),
        remotes,
    ] {
        assert!(check_demo_source(&path, root).is_err());
    }
}
