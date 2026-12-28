use std::fs;
use std::process::Command;

use super::*;

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(path)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_AUTHOR_NAME", "Example")
        .env("GIT_AUTHOR_EMAIL", "example@example.invalid")
        .env("GIT_COMMITTER_NAME", "Example")
        .env("GIT_COMMITTER_EMAIL", "example@example.invalid")
        .env("GIT_AUTHOR_DATE", "1735689600 +0000")
        .env(
            "GIT_COMMITTER_DATE",
            if args[0] == "update-ref" {
                "1735696800 +0000"
            } else {
                "1735693200 +0000"
            },
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn request(path: &Path) -> OverviewRequest {
    OverviewRequest {
        path: fs::canonicalize(path).unwrap(),
        family: None,
        git_dir: None,
        instance: None,
        member_id: None,
    }
}

fn init() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-q", "-b", "main"]);
    temp
}

fn commit(path: &Path, text: &str) -> String {
    fs::write(path.join("route"), text).unwrap();
    git(path, &["add", "route"]);
    git(path, &["commit", "-qm", text]);
    git(path, &["rev-parse", "HEAD"])
}

fn remote(path: &Path) {
    // No remote URL or transport is needed. Let Git resolve a nonstandard
    // destination instead of inferring a ref from the local branch name.
    git(
        path,
        &[
            "config",
            "remote.map.fetch",
            "+refs/heads/*:refs/remotes/cache/*",
        ],
    );
    git(path, &["config", "branch.main.remote", "map"]);
    git(path, &["config", "branch.main.merge", "refs/heads/routes"]);
}

const UPSTREAM: &str = "refs/remotes/cache/routes";

#[test]
fn divergence_is_based_on_local_tips_and_the_tracking_reflog() {
    let repo = init();
    let path = repo.path();
    let base = commit(path, "base");
    let incoming = git(
        path,
        &["commit-tree", "HEAD^{tree}", "-p", &base, "-m", "새 경로"],
    );
    let head = commit(path, "local");
    remote(path);
    git(
        path,
        &["update-ref", "--create-reflog", UPSTREAM, &incoming],
    );
    fs::write(path.join("route"), "on index").unwrap();
    git(path, &["add", "route"]);
    fs::write(path.join("route"), "on disk").unwrap();
    fs::write(path.join("new\nname"), "note").unwrap();
    git(path, &["config", "status.showUntrackedFiles", "no"]);
    let index = fs::read(path.join(".git/index")).unwrap();
    let view = inspect(request(path)).unwrap();
    assert_eq!(view.tracking, "remote");
    assert_eq!(view.upstream.as_deref(), Some(UPSTREAM));
    assert_eq!(view.upstream_tip.as_ref(), Some(&incoming));
    assert_eq!(view.ref_updated_at, Some(1735696800));
    assert_eq!((view.ahead, view.behind), (Some(1), Some(1)));
    assert_eq!(view.incoming.len(), 1);
    assert_eq!(view.incoming[0].sha, incoming);
    assert_eq!(view.incoming[0].subject, "새 경로");
    assert_eq!(view.incoming[0].timestamp, 1735693200);
    assert_eq!(view.recent[0].sha, head);
    assert_eq!(view.recent[1].sha, base);
    assert_eq!(
        (view.staged, view.unstaged, view.untracked, view.conflicts),
        (Some(1), Some(1), Some(1), Some(0))
    );
    assert!(view.status_error.is_none() && view.comparison_error.is_none());
    assert_eq!(fs::read(path.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(path.join("route")).unwrap(), b"on disk");
    assert_eq!(git(path, &["rev-parse", UPSTREAM]), incoming);
}

#[test]
fn missing_unborn_detached_and_unconfigured_are_not_synchronized() {
    let repo = init();
    let path = repo.path();
    let check = |state: &str| {
        let view = inspect(request(path)).unwrap();
        assert_eq!(view.tracking, state);
        assert_eq!(
            (view.ahead, view.behind, view.ref_updated_at),
            (None, None, None)
        );
        assert!(view.incoming.is_empty());
        view
    };
    assert!(check("unborn").head.is_none());
    commit(path, "base");
    assert!(check("none").upstream.is_none());
    remote(path);
    assert_eq!(check("missing").upstream.as_deref(), Some(UPSTREAM));
    git(
        path,
        &["config", "--add", "branch.main.merge", "refs/heads/other"],
    );
    assert!(check("unknown").comparison_error.is_some());
    git(path, &["switch", "--detach", "-q"]);
    assert!(check("detached").branch.is_none());
}

#[test]
fn a_graft_blocks_history_but_keeps_local_working_status() {
    let repo = init();
    let path = repo.path();
    let head = commit(path, "base");
    let tip = git(path, &["commit-tree", "HEAD^{tree}", "-m", "Other"]);
    remote(path);
    git(path, &["update-ref", UPSTREAM, &tip]);
    git(path, &["config", "advice.graftFileDeprecated", "false"]);
    fs::create_dir_all(path.join(".git/info")).unwrap();
    fs::write(path.join(".git/info/grafts"), format!("{head} {tip}\n")).unwrap();
    fs::write(path.join("route"), "local edit").unwrap();
    let view = inspect(request(path)).unwrap();
    assert_eq!(view.unstaged, Some(1));
    assert_eq!(view.upstream_tip, Some(tip));
    assert!(view.comparison_error.is_some());
    assert_eq!((view.ahead, view.behind), (None, None));
    assert!(view.incoming.is_empty() && view.recent.is_empty());
}

#[test]
fn local_upstream_has_no_invented_clock_or_shallow_counts() {
    let repo = init();
    let path = repo.path();
    let base = commit(path, "base");
    git(path, &["config", "core.logAllRefUpdates", "false"]);
    git(path, &["branch", "local-base"]);
    git(path, &["branch", "--set-upstream-to=local-base", "main"]);
    let view = inspect(request(path)).unwrap();
    assert_eq!(view.tracking, "local");
    assert_eq!(view.upstream.as_deref(), Some("refs/heads/local-base"));
    assert!(view.ref_updated_at.is_none());
    assert_eq!((view.ahead, view.behind), (Some(0), Some(0)));
    fs::write(path.join(".git/shallow"), format!("{base}\n")).unwrap();
    let shallow = inspect(request(path)).unwrap();
    assert_eq!((shallow.ahead, shallow.behind), (None, None));
    assert!(shallow.comparison_error.unwrap().contains("shallow"));
    assert!(shallow.incoming.is_empty());
}

#[test]
fn upstream_history_caps_rows_without_capping_counts_and_rejects_drift() {
    let repo = init();
    let path = repo.path();
    let head = commit(path, "base");
    remote(path);
    let mut last = head.clone();
    for i in 0..51 {
        last = git(
            path,
            &[
                "commit-tree",
                "HEAD^{tree}",
                "-p",
                &last,
                "-m",
                &format!("Route {i}"),
            ],
        );
    }
    git(path, &["update-ref", UPSTREAM, &last]);
    let item = request(path);
    let before = tracking(&Git::default(), &checkout(&item).unwrap());
    let view = inspect_history(request(path)).unwrap();
    assert_eq!(view.behind, Some(51));
    assert_eq!(view.incoming.len(), 50);
    assert_eq!(view.incoming.first().unwrap().sha, last);
    assert_eq!(view.incoming.last().unwrap().subject, "Route 1");
    assert!(view.status_error.is_some() && view.staged.is_none());
    git(path, &["update-ref", UPSTREAM, &head]);
    assert!(ensure_current(&Git::default(), &item, &view, &before).is_err());
    git(path, &["update-ref", UPSTREAM, &last]);
    git(path, &["switch", "-qc", "other"]);
    assert!(ensure_current(&Git::default(), &item, &view, &before).is_err());
}

#[test]
fn filters_and_status_failures_cannot_report_a_clean_worktree() {
    let repo = init();
    let path = repo.path();
    commit(path, "base");
    git(path, &["config", "core.fsmonitor", "touch monitor-ran"]);
    fs::write(path.join("route"), "new work").unwrap();
    assert_eq!(inspect(request(path)).unwrap().unstaged, Some(1));
    assert!(!path.join("monitor-ran").exists());
    fs::write(path.join(".gitattributes"), "route filter=unsafe\n").unwrap();
    git(path, &["config", "filter.unsafe.clean", "touch filter-ran"]);
    unavailable(path, "filter");
    let view = inspect(request(path)).unwrap();
    assert!(view.status_error.unwrap().contains("filter"));
    assert_eq!(
        (view.staged, view.unstaged, view.untracked, view.conflicts),
        (None, None, None, None)
    );
    assert!(!path.join("filter-ran").exists());
    assert_eq!(view.recent.len(), 1);
    git(path, &["config", "--unset", "filter.unsafe.clean"]);
    git(path, &["config", "status.relativePaths", "invalid-boolean"]);
    let view = inspect(request(path)).unwrap();
    assert!(view.status_error.is_some() && view.staged.is_none());
}

#[test]
fn root_identity_and_conflicts_are_checked_independently() {
    let repo = init();
    let path = repo.path();
    commit(path, "base");
    commit(path, "theirs");
    commit(path, "ours");
    git(path, &["read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1"]);
    fs::write(
        path.join(".git/MERGE_HEAD"),
        git(path, &["rev-parse", "HEAD~1"]),
    )
    .unwrap();
    let view = inspect(request(path)).unwrap();
    assert_eq!(view.operation.as_deref(), Some("merging"));
    assert_eq!(
        (view.staged, view.unstaged, view.conflicts),
        (Some(0), Some(0), Some(1))
    );
    fs::create_dir(path.join("nested")).unwrap();
    assert!(inspect(request(&path.join("nested"))).is_err());
    assert!(inspect(OverviewRequest {
        instance: Some("wrong".into()),
        ..request(path)
    })
    .is_err());
}

fn reader(path: &Path) -> Result<LogPage> {
    crate::git::log::read_desktop_log(LogRequest {
        path: fs::canonicalize(path)?,
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: false,
        include_changes: true,
    })
}

fn unavailable(path: &Path, reason: &str) {
    let summary = inspect(request(path)).unwrap();
    assert!(summary.status_error.unwrap().contains(reason));
    assert_eq!(
        (
            summary.staged,
            summary.unstaged,
            summary.untracked,
            summary.conflicts
        ),
        (None, None, None, None)
    );
    let page = reader(path).unwrap();
    assert!(page.changes.is_none() && page.changes_error.unwrap().contains(reason));
    assert_eq!(page.commits[0].sha, summary.recent[0].sha);
}

#[cfg(unix)]
#[test]
fn checksum_failure_must_not_hide_a_working_edit_in_either_reader() {
    for (algorithm, width) in [("sha1", 20), ("sha256", 32)] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        git(
            path,
            &[
                "init",
                "-q",
                "-b",
                "main",
                &format!("--object-format={algorithm}"),
            ],
        );
        commit(path, "base\n");
        git(
            path,
            &["update-index", "--index-version=2", "--force-write-index"],
        );
        let index = path.join(".git/index");
        let file = path.join("route");
        let original = fs::read(&index).unwrap();
        assert_eq!(&original[..12], b"DIRC\0\0\0\x02\0\0\0\x01");
        fs::write(&file, b"edit\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000))
            .unwrap();

        // Take the real edited file's stat fields, without its new blob ID.
        // Git can trust that cached metadata even if the trailer is stale.
        git(path, &["add", "route"]);
        let edited = fs::read(&index).unwrap();
        let mut stale = original.clone();
        stale[12..52].copy_from_slice(&edited[12..52]);
        assert_ne!(stale, original);
        assert_ne!(stale[52..52 + width], edited[52..52 + width]);
        let mut flipped = original.clone();
        *flipped.last_mut().unwrap() ^= 1;
        let mut absent = original.clone();
        absent[original.len() - width..].fill(0);
        for broken in [stale, flipped, absent] {
            fs::write(&index, &broken).unwrap();
            let stamp = fs::metadata(&index).unwrap().modified().unwrap();
            unavailable(path, "checksum");
            assert_eq!(fs::metadata(&index).unwrap().modified().unwrap(), stamp);
            assert_eq!(fs::read(&index).unwrap(), broken);
            assert_eq!(fs::read(&file).unwrap(), b"edit\n");
        }
        fs::write(&index, original).unwrap();
        let page = reader(path).unwrap();
        let changes = page.changes.unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].worktree, 'M');
        assert_eq!(inspect(request(path)).unwrap().unstaged, Some(1));
    }
}

#[test]
fn both_readers_leave_shared_index_timestamps_intact() {
    let repo = init();
    let path = repo.path();
    commit(path, "base");
    let page = reader(path).unwrap();
    git(path, &["update-index", "--split-index"]);
    let shared = fs::read_dir(path.join(".git"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|file| {
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("sharedindex.")
        })
        .unwrap();
    let raw = fs::read(&shared).unwrap();
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::File::options()
        .write(true)
        .open(&shared)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let before = fs::metadata(&shared).unwrap().modified().unwrap();
    let check = |base: &Path| {
        // Capture only the status preflight. Opening the history still
        // runs metadata commands and must continue to work independently.
        let (status, commands) =
            crate::git::command::trace::capture(|| changes::status(&Git::default(), &page, true));
        assert!(status.is_err());
        assert!(commands.is_empty());
        unavailable(path, "shared index");
        assert_eq!(fs::metadata(base).unwrap().modified().unwrap(), before);
        assert_eq!(fs::read(base).unwrap(), raw);
    };
    check(&shared);
    let upper = shared.with_file_name(shared.file_name().unwrap().to_str().unwrap().replacen(
        "sharedindex.",
        "SHAREDINDEX.",
        1,
    ));
    let parked = shared.with_file_name("parked");
    fs::rename(&shared, &parked).unwrap();
    fs::rename(&parked, &upper).unwrap();
    check(&upper);
    fs::rename(&upper, &parked).unwrap();
    // The link extension alone must refuse the read before Git tries to
    // resolve a missing base, regardless of filesystem case sensitivity.
    check(&parked);
}

#[cfg(unix)]
#[test]
fn a_late_split_cannot_redirect_the_private_status_reader() {
    let repo = init();
    let path = repo.path();
    commit(path, "initial");
    let page = reader(path).unwrap();
    let view = changes::verified_view(&page, true).unwrap();
    git(path, &["update-index", "--split-index"]);
    let shared = fs::read_dir(path.join(".git"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .as_encoded_bytes()
                .starts_with(b"sharedindex.")
        })
        .unwrap();
    let file = fs::File::options().write(true).open(&shared).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000))
        .unwrap();
    let before = file.metadata().unwrap().modified().unwrap();
    // The copy remains readable, but this result may no longer be returned.
    changes::status_in(&Git::default(), &page, &view).unwrap();
    assert!(view.recheck().is_err());
    assert_eq!(file.metadata().unwrap().modified().unwrap(), before);
}

#[test]
fn a_gitlink_cannot_silently_hide_an_unverified_submodule() {
    let repo = init();
    let path = repo.path();
    let head = commit(path, "base");
    git(
        path,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &head,
            "module",
        ],
    );
    git(path, &["commit", "-qm", "add linked module"]);
    git(path, &["config", "diff.ignoreSubmodules", "all"]);
    unavailable(path, "Submodule");
}

#[cfg(unix)]
#[test]
fn warnings_on_success_are_not_clean_results() {
    let repo = init();
    let path = repo.path();
    commit(path, "base");
    // An unreadable exclude source triggers a status warning even for users
    // who can bypass a chmod-based permission fixture.
    let bad = path.join(".git/unreadable");
    std::os::unix::fs::symlink("unreadable", &bad).unwrap();
    git(
        path,
        &["config", "core.excludesFile", bad.to_str().unwrap()],
    );
    unavailable(path, "warning");
}

#[test]
fn a_remote_refspec_into_heads_is_not_a_local_branch_upstream() {
    let repo = init();
    let path = repo.path();
    commit(path, "base");
    remote(path);
    git(
        path,
        &[
            "config",
            "remote.map.fetch",
            "+refs/heads/*:refs/heads/mirror/*",
        ],
    );
    git(path, &["branch", "mirror/routes"]);
    let view = inspect(request(path)).unwrap();
    assert_eq!(view.tracking, "unknown");
    assert_eq!((view.ahead, view.behind), (None, None));
    assert!(view.comparison_error.is_some() && view.incoming.is_empty());
}

#[test]
fn broken_head_is_not_an_unborn_branch() {
    let repo = init();
    let path = repo.path();
    commit(path, "base");
    fs::write(path.join(".git/refs/heads/main"), "corrupt\n").unwrap();
    assert!(inspect(request(path)).is_err());
    assert!(reader(path).is_err());
}
