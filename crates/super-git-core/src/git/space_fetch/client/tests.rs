use std::os::unix::fs::symlink;
use std::process::Command;

use super::*;
use crate::git::log::overview::{inspect_history, OverviewRequest};
use crate::git::space_fetch::{preview, preview_https};

thread_local! {
    pub(super) static LOCAL_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn inspect(target: &Target) -> Check<Client> {
    super::inspect(target, SourcePolicy::Configured)
}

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
        member_id: None,
    })
    .unwrap();
    Target {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        member_id: page.member_id,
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
    assert!(first.source == second.source);
    assert_eq!(first.config_id, second.config_id);
    assert_eq!(first.branch, "main");
    assert_eq!(second.branch, "other/topic");
    assert!(review.upstream_tip.is_none());
    git(&main.path, &["config", "user.name", "New User"]);
    assert_ne!(inspect(&main).unwrap().config_id, first.config_id);
}

#[test]
fn a_reused_linked_directory_invalidates_even_a_shared_ref_approval() {
    use crate::git::log::overview::inspect as overview;
    use crate::git::space_fetch::{plan, review_again};

    let (temp, main) = setup();
    let linked = temp.path().join("review");
    git(
        &main.path,
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    git(&linked, &["branch", "--set-upstream-to=origin/main"]);
    let mut group = [main, target(&linked)];
    let sibling = plan(&group[..1]).unwrap().report.plan_id;
    let first = plan(&group).unwrap();
    assert_eq!(first.unique, [0]);
    let mut approval = first.report.plan_id;
    let refs = git(&group[0].path, &["for-each-ref"]);
    let index = fs::read(group[1].git_dir.join("index")).unwrap();

    // Change only the directory generation. Keep both pointers, the
    // common store, checkout paths, branch, tips and file bytes identical.
    for (dir, backup) in [
        (group[1].path.clone(), temp.path().join("old-checkout")),
        (group[1].git_dir.clone(), temp.path().join("old-admin")),
    ] {
        let old = &group[1];
        let bound = OverviewRequest {
            path: old.path.clone(),
            family: Some(old.family.clone()),
            git_dir: Some(old.git_dir.clone()),
            instance: Some(old.instance.clone()),
            member_id: Some(old.member_id.clone()),
        };
        fs::rename(&dir, &backup).unwrap();
        fs::create_dir(&dir).unwrap();
        for item in fs::read_dir(&backup).unwrap() {
            let item = item.unwrap();
            fs::rename(item.path(), dir.join(item.file_name())).unwrap();
        }
        assert!(overview(bound).is_err());
        assert!(plan(&group).is_err());
        // Exercise the exact pre-transfer and pre-publication gate without
        // starting transport or mutating refs with a stale approval.
        assert!(review_again(&group, &approval).is_err());
        let mut fresh = target(&linked);
        assert_ne!(fresh.member_id, old.member_id);
        let new_id = std::mem::replace(&mut fresh.member_id, old.member_id.clone());
        assert_eq!(
            serde_json::to_value(&fresh).unwrap(),
            serde_json::to_value(old).unwrap()
        );
        fresh.member_id = new_id;
        group[1] = fresh;
        assert!(review_again(&group, &approval).is_err());
        assert!(review_again(&group[..1], &sibling).is_ok());
        approval = plan(&group).unwrap().report.plan_id;
        assert!(review_again(&group, &approval).is_ok());
    }
    assert_eq!(refs, git(&group[0].path, &["for-each-ref"]));
    assert_eq!(index, fs::read(group[1].git_dir.join("index")).unwrap());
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
    stale.member_id = "wrong".into();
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

#[test]
fn https_review_binds_the_exact_url_and_rejects_transport_overrides() {
    let (_temp, main) = setup();
    let initial = "https://code.example.com/Team/tools.v1.git";
    git(&main.path, &["config", "remote.origin.url", initial]);
    let first = inspect(&main).unwrap();
    assert!(matches!(first.source, Source::Https(ref url) if url == initial));
    let config = main.git_dir.join("config");
    let original = fs::read_to_string(&config).unwrap();
    assert!(source_from_config(
        original.as_bytes(),
        "main",
        "main",
        SourcePolicy::Configured
    )
    .unwrap()
    .1
    .is_empty());
    for change in [
        "https://other.example.com/Team/tools.v1.git",
        "https://code.example.com/team/tools.v1.git",
    ] {
        git(&main.path, &["config", "remote.origin.url", change]);
        assert_ne!(inspect(&main).unwrap().config_id, first.config_id);
    }
    for extra in [
        "[http]\n proxy = private",
        "[http]\n followRedirects = true",
        "[http]\n sslVerify = false",
        "[http]\n extraHeader = private",
        "[http \"https://code.example.com\"]\n proxy = private",
        "[remote \"origin\"]\n proxy = private",
        "[remote \"origin\"]\n pushUrl = private",
        "[credential]\n helper = private",
        "[url \"private\"]\n insteadOf = https://",
    ] {
        fs::write(&config, format!("{original}\n{extra}\n")).unwrap();
        assert_eq!(inspect(&main).err(), Some(CONFIG));
    }
}

#[test]
fn checkout_only_review_never_probes_a_local_sender_even_after_config_drift() {
    let (_temp, main) = setup();
    let local = git(&main.path, &["config", "remote.origin.url"]);
    let targets = std::slice::from_ref(&main);
    LOCAL_PROBES.set(0);
    let report = preview(targets).unwrap_or_else(|error| panic!("{}", error.message));
    assert_eq!(report.source(), Some(local.as_str()));
    assert_eq!(LOCAL_PROBES.get(), 1);

    // A transport pre-check on its own would miss the change back to local.
    let remote = "https://code.example.com/Team/tools.git";
    git(&main.path, &["config", "remote.origin.url", remote]);
    assert!(super::inspect(&main, SourcePolicy::HttpsOnly).is_ok());
    for url in [
        local.as_str(),
        "file:///example.git",
        "https://127.0.0.1:8443/demo.git",
        "https://user@code.example.com/private.git",
        "https://code.example.com/private.git?query",
    ] {
        git(&main.path, &["config", "remote.origin.url", url]);
        assert_eq!(preview_https(targets).err().unwrap().message, HTTPS_ONLY);
    }
    git(&main.path, &["config", "remote.origin.url", remote]);
    git(
        &main.path,
        &["config", "credential.helper", "!touch helper-ran"],
    );
    assert_eq!(preview_https(targets).err().unwrap().message, CONFIG);
    assert!(!main.path.join("helper-ran").exists());
    assert_eq!(LOCAL_PROBES.get(), 1);
}

// The ordinary transport binds the installed macOS CA bytes even offline.
#[cfg(target_os = "macos")]
#[test]
fn checkout_only_https_review_preserves_the_existing_plan_and_tracking_identity() {
    let (_temp, main) = setup();
    let url = "https://code.example.com/Team/tools.git";
    git(&main.path, &["config", "remote.origin.url", url]);
    let config = fs::read(main.git_dir.join("config")).unwrap();
    let index = fs::read(main.git_dir.join("index")).unwrap();
    let refs = git(&main.path, &["for-each-ref"]);
    let targets = std::slice::from_ref(&main);
    let expected = preview(targets).unwrap_or_else(|error| panic!("{}", error.message));
    let actual = preview_https(targets).unwrap_or_else(|error| panic!("{}", error.message));
    assert_eq!(actual.plan_id(), expected.plan_id());
    assert_eq!(actual.origin_id(), expected.origin_id());
    assert_eq!(actual.incremental(), expected.incremental());
    assert_eq!(actual.source(), Some(url));
    assert_eq!(actual.remote(), "origin");
    assert_eq!(actual.transport(), "https");
    assert_eq!(actual.state(), "ready");
    assert!(!actual.is_demo() && !actual.base_saved());
    assert!(actual.updates().is_empty() && actual.transfer().is_none());
    assert_eq!(config, fs::read(main.git_dir.join("config")).unwrap());
    assert_eq!(index, fs::read(main.git_dir.join("index")).unwrap());
    assert_eq!(refs, git(&main.path, &["for-each-ref"]));
}

#[test]
fn checkout_only_review_refuses_even_partial_test_trust_before_reading_paths() {
    const CHILD: &str = "SG_TEST_CHECKOUT_ONLY";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(
            preview_https(&[]).err().unwrap().message,
            "Test trust settings are unavailable in this review."
        );
        return;
    }
    // Do not change process-wide environment while other tests are running.
    let keys = [
        "SUPER_GIT_DEMO_ROOT",
        "SUPER_GIT_TEST_ORIGIN",
        "SUPER_GIT_TEST_CA",
    ];
    for selected in [&keys[..1], &keys[1..2], &keys[2..], &keys[..]] {
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env_clear()
            .env(CHILD, "1")
            .envs(selected.iter().map(|key| (key, "unavailable")))
            .output()
            .unwrap();
        assert!(run.status.success());
        assert!(String::from_utf8_lossy(&run.stdout).contains("1 passed"));
    }
}

#[test]
fn https_hosts_require_literal_lowercase_dns_names_without_credentials_or_ports() {
    for host in ["code.example.com", "git-v2.example.co.uk"] {
        assert!(validate_https(&format!("https://{host}/a.git"), None).is_ok());
    }
    for host in [
        "localhost",
        "git.localhost",
        "git.local",
        "git.internal",
        "git.test",
        "git.invalid",
        "git.home.arpa",
        "git.onion",
        "intranet",
        "127.0.0.1",
        "[::1]",
        "0x7f.1",
        "2130706433",
        "code.example.com:443",
        "code.example.com:8080",
        "Code.example.com",
        "code.example.com.",
        "code..com",
        "a-.com",
        "-a.com",
        "name@example.com",
        "name:secret@example.com",
        "xn--example.com",
        "tést.example.com",
        "a_b.example.com",
        &format!("{}.com", "a".repeat(64)),
    ] {
        assert_eq!(
            validate_https(&format!("https://{host}/a.git"), None),
            Err(SOURCE)
        );
    }
}

#[test]
fn https_path_is_never_decoded_or_normalized_before_review() {
    assert!(validate_https("https://git.example.org/team-2/sub_group/tool.v1.git", None).is_ok());
    for path in [
        "",
        ".git",
        "tool",
        "tool.git/",
        "team//tool.git",
        "team/./tool.git",
        "../tool.git",
        "team/../tool.git",
        "team/%2e%2e/tool.git",
        "tool.git?secret",
        "project#tool.git",
        "one;two.git",
        "x%2Fy.git",
        "a\\b.git",
        "x\ny.git",
        "x y.git",
        "café.git",
    ] {
        assert_eq!(
            validate_https(&format!("https://git.example.org/{path}"), None),
            Err(SOURCE)
        );
    }
    assert_eq!(
        validate_https("http://git.example.org/a.git", None),
        Err(SOURCE)
    );
}

#[test]
fn demo_https_is_bound_to_one_exact_loopback_origin() {
    let origin = "https://127.0.0.1:8443";
    let url = format!("{origin}/atlas.git");
    assert!(validate_https(&url, Some(origin)).is_ok());
    assert_eq!(validate_https(&url, None), Err(SOURCE));
    let second = "https://127.0.0.1:8444";
    assert_eq!(validate_https(&url, Some(second)), Err(SOURCE));
    for other in [
        "https://127.0.0.1:84430",
        "https://127.0.0.1:08443",
        "https://127.0.0.1:0",
        "https://127.0.0.1:+8443",
        "https://127.0.0.1:",
        "https://localhost:8443",
        "https://127.0.0.2:8443",
        "https://[::1]:8443",
        "https://code.example.org",
        "https://127.0.0.1:8443@code.example.org",
    ] {
        let candidate = format!("{other}/atlas.git");
        assert_eq!(validate_https(&candidate, Some(origin)), Err(SOURCE));
        assert_eq!(validate_https(&url, Some(other)), Err(SOURCE));
        assert_eq!(validate_https(&candidate, Some(other)), Err(SOURCE));
    }
}
