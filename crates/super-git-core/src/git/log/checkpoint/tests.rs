use std::process::Command;

use super::*;
use crate::git::log::{read_log, refs::Scope, LogRequest};
use serde_json::json;

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(path)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_AUTHOR_DATE", "1735689600 +0000")
        .env("GIT_COMMITTER_DATE", "1735693200 +0000")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn setup() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    git(path, &["init", "-q", "-b", "main"]);
    fs::write(path.join("file"), "local").unwrap();
    git(path, &["add", "file"]);
    git(path, &["commit", "-qm", "First"]);
    dir
}

fn request(path: &Path, scope: &str) -> RefRequest {
    let page = read_log(LogRequest {
        path: path.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    let named = scope.starts_with("refs/");
    RefRequest {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        head: page.head,
        branch: page.branch,
        offset: 0,
        selection: None,
        scope: Scope {
            kind: if named { "ref" } else { scope }.into(),
            name: named.then(|| scope.to_owned()),
            snapshot: None,
        },
    }
}

fn inspect(request: RefRequest, saved: Option<&Checkpoint>) -> Comparison {
    read(CheckpointRequest {
        request,
        baseline: saved.map(|c| json!(c)),
    })
    .unwrap()
}

fn record(path: &Path, scope: &str) -> Checkpoint {
    let result = inspect(request(path, scope), None);
    assert_eq!(result.state, "unset");
    assert!(result.new_ids.is_empty());
    result.current.unwrap()
}

#[test]
fn union_counts_only_newly_reachable_commits_and_validates_each_old_name() {
    let dir = setup();
    let path = dir.path();
    git(path, &["tag", "asset", "HEAD:file"]);
    let start = record(path, "all");
    assert_eq!(start.roots.len(), 2);
    assert_eq!(start.roots[0].name, "HEAD");
    assert_eq!(start.roots[0].symbolic.as_deref(), Some("refs/heads/main"));
    assert_eq!(start.roots[1].name, "refs/heads/main");

    let side = git(
        path,
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Other"],
    );
    git(path, &["update-ref", "refs/heads/other", &side]);
    git(path, &["update-ref", "refs/remotes/local/other", &side]);
    let newer = inspect(request(path, "all"), Some(&start));
    assert_eq!(newer.state, "new");
    assert_eq!(newer.new_ids, [side]);
    let updated = newer.current.unwrap();
    assert_eq!(
        inspect(request(path, "all"), Some(&updated)).state,
        "current"
    );

    // The second name still covers the old tip, hiding this rewind in the union.
    git(path, &["update-ref", "refs/heads/other", "HEAD"]);
    let rewind = inspect(request(path, "all"), Some(&updated));
    assert_eq!(rewind.state, "unverified");
    assert!(rewind.new_ids.is_empty() && rewind.current.is_some());
    git(path, &["update-ref", "-d", "refs/heads/other"]);
    assert_eq!(
        inspect(request(path, "all"), Some(&updated)).state,
        "unverified"
    );
}

#[test]
fn named_alias_can_advance_but_retargeting_and_retagging_fail() {
    let dir = setup();
    let path = dir.path();
    let alias = "refs/remotes/local/HEAD";
    git(path, &["symbolic-ref", alias, "refs/heads/main"]);
    git(path, &["tag", "-a", "-m", "Published", "release"]);
    let saved = record(path, alias);
    let tag = record(path, "refs/tags/release");
    git(path, &["commit", "--allow-empty", "-qm", "Next"]);
    let next = inspect(request(path, alias), Some(&saved));
    assert_eq!(next.state, "new");
    assert_eq!(next.new_ids, [git(path, &["rev-parse", "HEAD"])]);
    git(path, &["branch", "mirror"]);
    git(path, &["symbolic-ref", alias, "refs/heads/mirror"]);
    assert_eq!(
        inspect(request(path, alias), next.current.as_ref()).state,
        "unverified"
    );

    git(
        path,
        &["update-ref", "refs/tags/release", &tag.roots[0].tip],
    );
    assert_eq!(
        inspect(request(path, "refs/tags/release"), Some(&tag)).state,
        "unverified"
    );
}

#[test]
fn damaged_records_and_changed_branch_or_detached_head_require_an_explicit_reset() {
    let dir = setup();
    let path = dir.path();
    let saved = record(path, "head");
    let mut damaged = json!(saved);
    damaged["roots"][0]["tip"] = json!("--all");
    for baseline in [damaged, json!("garbled")] {
        let result = read(CheckpointRequest {
            request: request(path, "head"),
            baseline: Some(baseline),
        })
        .unwrap();
        assert_eq!(result.state, "unverified");
        assert_eq!(result.reason, Some(DAMAGED));
        assert!(result.current.is_some() && result.new_ids.is_empty());
    }
    git(path, &["switch", "-qc", "parallel"]);
    assert_eq!(
        inspect(request(path, "head"), Some(&saved)).state,
        "unverified"
    );
    git(path, &["switch", "-q", "--detach"]);
    let detached = record(path, "head");
    git(path, &["commit", "--allow-empty", "-qm", "Detached"]);
    assert_eq!(
        inspect(request(path, "head"), Some(&detached)).state,
        "unverified"
    );
}

#[test]
fn linked_worktree_at_reused_paths_is_a_different_checkpoint() {
    let dir = setup();
    let repo = dir.path();
    let linked = repo.join("linked");
    let name = linked.to_str().unwrap();
    git(repo, &["worktree", "add", "-qb", "review", name]);
    let first = request(&linked, "head");
    let saved = record(&linked, "head");
    // Keep both directories allocated to make the new identities deterministic.
    fs::rename(&linked, repo.join("old-tree")).unwrap();
    fs::rename(&first.git_dir, repo.join("old-admin")).unwrap();
    git(repo, &["worktree", "add", "-q", name, "review"]);
    let second = request(&linked, "head");
    assert_eq!(second.instance, first.instance);
    assert_eq!(second.git_dir, first.git_dir);
    let recreated = inspect(second, Some(&saved));
    assert_eq!(recreated.state, "unverified");
    assert_ne!(recreated.current.unwrap().key, saved.key);
}

#[test]
fn page_requests_and_moved_or_missing_pinned_reference_are_rejected() {
    let dir = setup();
    let path = dir.path();
    git(path, &["branch", "view"]);
    let mut pinned = request(path, "refs/heads/view");
    pinned.scope.snapshot = Some(refs::read(pinned.clone()).unwrap().snapshot);
    assert_eq!(inspect(pinned.clone(), None).state, "unset");
    let rejected = |request| {
        read(CheckpointRequest {
            request,
            baseline: None,
        })
        .is_err()
    };
    let mut continuation = pinned.clone();
    continuation.offset = 100;
    assert!(rejected(continuation));
    let mut selection = pinned.clone();
    selection.selection.clone_from(&pinned.head);
    assert!(rejected(selection));
    let moved = git(
        path,
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Next"],
    );
    git(path, &["update-ref", "refs/heads/view", &moved]);
    assert!(rejected(pinned.clone()));
    git(path, &["update-ref", "-d", "refs/heads/view"]);
    pinned.scope.snapshot = None;
    assert!(rejected(pinned));
}

#[test]
fn shallow_partial_and_missing_objects_never_produce_a_record() {
    let dir = setup();
    let path = dir.path();
    let req = request(path, "head");
    let incomplete = || {
        let result = inspect(req.clone(), None);
        assert_eq!(result.state, "unverified");
        assert!(result.reason.is_some() && result.current.is_none());
    };
    let boundary = req.git_dir.join("shallow");
    fs::write(&boundary, format!("{}\n", req.head.as_ref().unwrap())).unwrap();
    incomplete();
    fs::remove_file(boundary).unwrap();
    git(path, &["config", "remote.origin.promisor", "true"]);
    incomplete();
    git(path, &["config", "--unset", "remote.origin.promisor"]);
    let blob = git(path, &["rev-parse", "HEAD:file"]);
    let loose = req
        .git_dir
        .join("objects")
        .join(&blob[..2])
        .join(&blob[2..]);
    fs::rename(&loose, path.join("held")).unwrap();
    incomplete();
    fs::rename(path.join("held"), loose).unwrap();
    assert_eq!(inspect(req, None).state, "unset");
}

#[test]
fn refuses_the_entire_delta_rather_than_truncating_at_limit() {
    let mut ids = String::new();
    for number in 1..=MAX_IDS {
        ids.push_str(&format!("{number:040x}\n"));
    }
    assert_eq!(parse_ids(ids.as_bytes(), 40).unwrap().len(), MAX_IDS);
    ids.push_str(&format!("{:040x}\n", MAX_IDS + 1));
    assert!(parse_ids(ids.as_bytes(), 40).is_err());
    assert!(parse_ids(b"short\n", 40).is_err());
}

#[test]
fn an_intermediate_alias_cannot_hide_a_redirect_to_the_same_object() {
    let dir = setup();
    let path = dir.path();
    let alias = "refs/remotes/local/HEAD";
    let bridge = "refs/remotes/local/bridge";
    git(path, &["symbolic-ref", alias, "refs/heads/main"]);
    let saved = record(path, alias);
    git(path, &["symbolic-ref", bridge, "refs/heads/main"]);
    git(path, &["symbolic-ref", alias, bridge]);
    let result = inspect(request(path, alias), Some(&saved));
    assert_eq!(result.state, "unverified");
    assert!(result.current.is_none() && result.new_ids.is_empty());
}
