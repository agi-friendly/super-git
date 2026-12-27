use std::fs;
use std::path::Path;

use super::{git, request, setup};
use crate::git::local_commit::history::incoming::{inspect, IncomingRequest};
use crate::git::local_commit::history::inspect as inspect_head;

fn selection(path: &Path, upstream: &str) -> IncomingRequest {
    let here = request(path);
    let tip = git(path, &["rev-parse", upstream]);
    IncomingRequest {
        member_id: crate::git::log::worktree_generation(&here.path, &here.git_dir).unwrap(),
        path: here.path,
        git_dir: here.git_dir,
        family: here.family,
        instance: here.instance,
        branch: git(path, &["branch", "--show-current"]),
        head: here.sha,
        upstream: upstream.into(),
        upstream_tip: tip.clone(),
        sha: tip,
    }
}

fn remote(path: &Path, tip: &str) -> IncomingRequest {
    // Populate a remote-tracking ref locally. No transport or server is needed.
    git(path, &["remote", "add", "origin", "unavailable"]);
    git(path, &["update-ref", "refs/remotes/origin/main", tip]);
    git(path, &["branch", "--set-upstream-to=origin/main"]);
    selection(path, "refs/remotes/origin/main")
}

#[test]
fn cached_merge_uses_first_parent_without_altering_head_history_or_index() {
    let temp = setup();
    let path = temp.path();
    git(path, &["switch", "-qc", "feature"]);
    fs::write(path.join("side"), "Incoming only\n").unwrap();
    git(path, &["add", "side"]);
    git(path, &["commit", "-qm", "Feature"]);
    let side = git(path, &["rev-parse", "HEAD"]);
    git(path, &["switch", "-qc", "integration", "main"]);
    fs::write(path.join("guide"), "Other edit\n").unwrap();
    git(path, &["commit", "-qam", "Update guide"]);
    let first = git(path, &["rev-parse", "HEAD"]);
    git(path, &["merge", "-q", "--no-ff", "feature", "-m", "Merge"]);
    let merge = git(path, &["rev-parse", "HEAD"]);
    git(path, &["switch", "-q", "main"]);
    let row = remote(path, &merge);

    fs::write(path.join("guide"), "Staged\n").unwrap();
    git(path, &["add", "guide"]);
    fs::write(path.join("guide"), "Local\n").unwrap();
    git(path, &["config", "diff.external", "false"]);
    git(path, &["config", "diff.example.textconv", "false"]);
    fs::create_dir_all(row.git_dir.join("info")).unwrap();
    fs::write(row.git_dir.join("info/attributes"), "side diff=example\n").unwrap();
    let index = fs::read(row.git_dir.join("index")).unwrap();
    let refs = git(path, &["for-each-ref"]);
    let details = inspect(row.clone()).unwrap();
    assert!(!details.verified);
    assert_eq!(details.sha, merge);
    assert_eq!(details.parents, [first, side.clone()]);
    assert_eq!(details.files.len(), 1);
    assert_eq!(details.files[0].path, "side");
    assert!(details.patch.contains("+Incoming only"));
    assert!(!details.patch.contains("Other edit"));
    assert_eq!(
        inspect(IncomingRequest {
            sha: side.clone(),
            ..row.clone()
        })
        .unwrap()
        .sha,
        side
    );

    let mut ordinary = request(path);
    ordinary.sha = merge;
    assert!(inspect_head(ordinary).is_err());
    assert_eq!(fs::read(row.git_dir.join("index")).unwrap(), index);
    assert_eq!(git(path, &["for-each-ref"]), refs);
    assert_eq!(git(path, &["rev-parse", "HEAD"]), row.head);
    assert_eq!(fs::read(path.join("guide")).unwrap(), b"Local\n");
}

#[test]
fn linked_checkout_can_read_a_local_upstream_root_but_not_a_sibling_target() {
    let temp = setup();
    let path = temp.path();
    git(path, &["switch", "--orphan", "source"]);
    fs::write(path.join("first"), "Independent root\n").unwrap();
    git(path, &["add", "first"]);
    git(path, &["commit", "-qm", "Root"]);
    git(path, &["switch", "-q", "main"]);
    let sibling = tempfile::tempdir().unwrap();
    let linked = sibling.path().join("linked");
    git(
        path,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "review",
            linked.to_str().unwrap(),
        ],
    );
    git(&linked, &["branch", "--set-upstream-to=source"]);
    let row = selection(&linked, "refs/heads/source");
    let root = inspect(row.clone()).unwrap();
    assert!(!root.verified && root.parents.is_empty());
    assert!(root.patch.contains("+Independent root"));
    assert!(inspect(IncomingRequest {
        git_dir: request(path).git_dir,
        ..row
    })
    .is_err());
    assert!(inspect(selection(path, "refs/heads/source")).is_err());
}

#[test]
fn only_the_exact_selected_window_is_eligible() {
    let temp = setup();
    let path = temp.path();
    let mut parent = git(path, &["rev-parse", "HEAD"]);
    let mut commits = Vec::new();
    for _ in 0..51 {
        parent = git(
            path,
            &["commit-tree", "HEAD^{tree}", "-p", &parent, "-m", "Next"],
        );
        commits.push(parent.clone());
    }
    let row = remote(path, &parent);
    assert!(inspect(IncomingRequest {
        sha: commits[1].clone(),
        ..row.clone()
    })
    .is_ok());
    for sha in [&commits[0], &row.head, "--help", &row.sha[..10]] {
        assert!(inspect(IncomingRequest {
            sha: sha.into(),
            ..row.clone()
        })
        .is_err());
    }
    for upstream in ["--help", "origin/main", "refs/remotes/origin/other"] {
        assert!(inspect(IncomingRequest {
            upstream: upstream.into(),
            ..row.clone()
        })
        .is_err());
    }
    assert!(inspect(IncomingRequest {
        instance: "other".into(),
        ..row.clone()
    })
    .is_err());
    assert!(inspect(IncomingRequest {
        member_id: "previous".into(),
        ..row.clone()
    })
    .is_err());
    assert!(inspect(IncomingRequest {
        path: "relative".into(),
        ..row.clone()
    })
    .is_err());
    assert!(inspect(IncomingRequest {
        git_dir: ".git".into(),
        ..row
    })
    .is_err());
}

#[test]
fn changed_tracking_ref_branch_or_either_tip_invalidates_a_saved_row() {
    let temp = setup();
    let path = temp.path();
    let tip = git(
        path,
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Next"],
    );
    let row = remote(path, &tip);
    let next = git(
        path,
        &["commit-tree", "HEAD^{tree}", "-p", &tip, "-m", "Later"],
    );
    git(path, &["update-ref", &row.upstream, &next]);
    // The selected SHA remains incoming, but the original comparison is stale.
    assert!(inspect(row.clone()).is_err());
    git(path, &["update-ref", &row.upstream, &tip]);
    git(path, &["update-ref", "refs/remotes/origin/other", &tip]);
    git(path, &["branch", "--set-upstream-to=origin/other"]);
    assert!(inspect(row.clone()).is_err());
    git(path, &["switch", "-qc", "other"]);
    git(path, &["branch", "--set-upstream-to=origin/main"]);
    assert!(inspect(row.clone()).is_err());
    git(path, &["switch", "-q", "main"]);
    git(path, &["branch", "--set-upstream-to=origin/main"]);
    assert!(inspect(row.clone()).is_ok());
    git(path, &["commit", "--allow-empty", "-qm", "Local"]);
    assert!(inspect(row).is_err());
}

#[test]
fn replacement_at_the_same_path_cannot_reuse_an_old_incoming_row() {
    let temp = setup();
    let path = temp.path();
    let tip = git(
        path,
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Next"],
    );
    let row = remote(path, &tip);
    // Preserve every object, ref and config value. Only the repository
    // directory instance changes, as it would after a checkout replacement.
    let old = path.join("old-store");
    fs::rename(&row.git_dir, &old).unwrap();
    fs::create_dir(&row.git_dir).unwrap();
    for entry in fs::read_dir(old).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), row.git_dir.join(entry.file_name())).unwrap();
    }
    let fresh = selection(path, &row.upstream);
    assert_ne!(fresh.instance, row.instance);
    assert_eq!(fresh.family, row.family);
    assert!(inspect(row).is_err());
    assert_eq!(inspect(fresh).unwrap().sha, tip);
}
