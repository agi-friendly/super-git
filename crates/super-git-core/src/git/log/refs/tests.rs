use std::fs;
use std::process::Command;

use super::*;

fn git(path: &Path, args: &[&str]) -> String {
    dated_git(path, args, "1735693200 +0000")
}

fn dated_git(path: &Path, args: &[&str], date: &str) -> String {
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
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn init() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-q", "-b", "main"]);
    temp
}

fn request(path: &Path, kind: &str, name: Option<&str>) -> RefRequest {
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
            kind: kind.into(),
            name: name.map(String::from),
            snapshot: None,
        },
    }
}

fn setup() -> tempfile::TempDir {
    let dir = init();
    fs::write(dir.path().join("route"), "First").unwrap();
    git(dir.path(), &["add", "route"]);
    git(dir.path(), &["commit", "-qm", "Initial"]);
    dir
}

#[test]
fn author_and_committer_keep_their_own_names_and_offsets_across_scopes() {
    let dir = init();
    let path = dir.path();
    // The later committer timestamp falls on the previous day in its time zone.
    dated_git(
        path,
        &[
            "commit",
            "--allow-empty",
            "--author=하늘 <sky@example.invalid>",
            "--date=2025-01-01T09:00:00+09:00",
            "-qm",
            "Evening walk",
        ],
        "1735693200 -0730",
    );
    let scope = request(path, "ref", Some("refs/heads/main"));
    let head = read_log(LogRequest {
        path: path.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: false,
        include_changes: false,
    })
    .unwrap();
    let named = read(scope).unwrap();
    let all = read(request(path, "all", None)).unwrap();
    let recent = super::super::overview::commits(&Git::default(), path, "HEAD", None).unwrap();
    let expected = serde_json::json!({
        "sha": head.head.unwrap(), "parents": [], "subject": "Evening walk",
        "author": "하늘", "authored_at": "2025-01-01T09:00:00+09:00",
        "committer": "Test", "committed_at": "2024-12-31T17:30:00-07:30",
        "timestamp": 1735693200, "date": "2024-12-31",
    });
    for rows in [head.commits, named.commits, all.commits, recent] {
        assert_eq!(rows.len(), 1);
        assert_eq!(serde_json::to_value(&rows[0]).unwrap(), expected);
    }
}

#[test]
fn catalog_only_returns_verified_refs_and_boundary_without_a_history_page() {
    let dir = setup();
    let path = dir.path();
    git(path, &["tag", "-a", "-m", "Annotation", "release"]);
    git(path, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let query = request(path, "head", None);
    let page = read(query.clone()).unwrap();
    let catalog = read_catalog(query.clone()).unwrap();
    assert_eq!(catalog.refs, page.refs);
    assert_eq!(catalog.snapshot, page.snapshot);
    assert_eq!(page.commits.len(), 1);
    assert!(catalog.commits.is_empty() && catalog.next.is_none());
    assert!(catalog.selection_available);
    let head = query.head.as_ref().unwrap();
    fs::write(query.git_dir.join("shallow"), format!("{head}\n")).unwrap();
    assert_ne!(
        read_catalog(query.clone()).unwrap().snapshot,
        catalog.snapshot
    );
    git(path, &["commit", "--allow-empty", "-qm", "Changed"]);
    assert!(read_catalog(query).is_err());
}

#[test]
fn catalog_only_rejects_history_options_and_other_checkouts() {
    let dir = setup();
    let path = dir.path();
    let query = request(path, "head", None);
    for input in [
        request(path, "all", None),
        request(path, "ref", Some("refs/heads/main")),
        request(path, "head", Some("refs/heads/main")),
        RefRequest {
            selection: query.head.clone(),
            ..query.clone()
        },
        RefRequest {
            offset: PAGE_SIZE,
            ..query.clone()
        },
        RefRequest {
            instance: "another".into(),
            ..query.clone()
        },
    ] {
        assert!(read_catalog(input).is_err());
    }
    let mut pinned = query;
    pinned.scope.snapshot = Some(read(pinned.clone()).unwrap().snapshot);
    assert!(read_catalog(pinned).is_err());
}

#[test]
fn annotated_nested_and_noncommit_tags_are_distinct_from_a_same_named_branch() {
    let dir = setup();
    let path = dir.path();
    let initial = git(path, &["rev-parse", "HEAD"]);
    git(path, &["tag", "-a", "-m", "Annotation", "release"]);
    git(
        path,
        &["tag", "-a", "-m", "Nested", "outer", "refs/tags/release"],
    );
    git(path, &["tag", "-a", "-m", "Asset", "asset", "HEAD:route"]);
    git(path, &["commit", "--allow-empty", "-qm", "Later"]);
    git(path, &["branch", "release"]);
    let tag = git(path, &["rev-parse", "refs/tags/release"]);
    let page = read(request(path, "ref", Some("refs/tags/release"))).unwrap();
    assert_eq!(page.commits.len(), 1);
    assert_eq!(page.commits[0].sha, initial);
    let find = |name: &str| page.refs.iter().find(|entry| entry.name == name).unwrap();
    assert_eq!(find("refs/tags/release").object, tag);
    for name in ["refs/tags/release", "refs/tags/outer"] {
        let item = find(name);
        assert_eq!(item.tip.as_ref(), Some(&initial));
        assert_eq!(item.subject, "Initial");
        assert_eq!(item.timestamp, Some(1735693200));
    }
    let asset = find("refs/tags/asset");
    assert!(asset.tip.is_none() && asset.timestamp.is_none() && asset.subject.is_empty());
    assert!(read(request(path, "ref", Some("refs/tags/asset"))).is_err());
    assert_eq!(
        read(request(path, "ref", Some("refs/heads/release")))
            .unwrap()
            .commits
            .len(),
        2
    );
    let mut selected = request(path, "all", None);
    selected.selection = Some(tag);
    assert!(!read(selected).unwrap().selection_available);
}

#[test]
fn all_includes_detached_and_symbolic_remote_history_but_no_private_roots() {
    let dir = setup();
    let path = dir.path();
    let extra = |title: &str| {
        git(
            path,
            &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", title],
        )
    };
    let remote = extra("remote");
    let hidden = extra("hidden");
    let detached = extra("detached");
    let excluded = extra("private");
    git(path, &["update-ref", "refs/remotes/origin/main", &remote]);
    git(
        path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(path, &["update-ref", "refs/stash", &hidden]);
    git(path, &["update-ref", "refs/private/work", &excluded]);
    git(
        path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/unsafe",
            "refs/private/work",
        ],
    );
    git(path, &["switch", "--detach", "-q", &detached]);
    fs::write(path.join("route"), "New content").unwrap();
    git(path, &["add", "route"]);
    fs::write(path.join("route"), "Unstaged").unwrap();
    let index = fs::read(path.join(".git/index")).unwrap();

    let mut query = request(path, "all", None);
    query.selection = Some(hidden);
    let all = read(query).unwrap();
    assert!(!all.selection_available);
    assert_eq!(all.refs.len(), 3);
    let alias = all
        .refs
        .iter()
        .find(|item| item.name == "refs/remotes/origin/HEAD")
        .unwrap();
    assert_eq!(alias.symbolic.as_deref(), Some("refs/remotes/origin/main"));
    assert_eq!(alias.tip.as_ref(), Some(&remote));
    let expected = git(
        path,
        &[
            "rev-list",
            "--topo-order",
            &detached,
            "refs/heads/main",
            &remote,
            "--",
        ],
    );
    let actual: Vec<_> = all.commits.iter().map(|row| row.sha.as_str()).collect();
    assert_eq!(actual, expected.lines().collect::<Vec<_>>());
    assert_eq!(actual.len(), 3);
    assert_eq!(fs::read(path.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(path.join("route")).unwrap(), b"Unstaged");
    assert_eq!(git(path, &["rev-parse", "HEAD"]), detached);
}

#[test]
fn page_boundary_requires_the_same_checkout_and_governing_roots() {
    let dir = setup();
    let path = dir.path();
    let root = git(path, &["rev-parse", "HEAD"]);
    let mut last = root.clone();
    for i in 1..=100 {
        last = git(
            path,
            &[
                "commit-tree",
                "HEAD^{tree}",
                "-p",
                &last,
                "-m",
                &format!("Change {i}"),
            ],
        );
    }
    git(path, &["update-ref", "refs/remotes/cache/routes", &last]);
    let mut selected = request(path, "ref", Some("refs/remotes/cache/routes"));
    selected.selection = Some(root.clone());
    let first = read(selected.clone()).unwrap();
    assert_eq!(first.commits.len(), 100);
    assert!(first.selection_available);
    selected.offset = first.next.unwrap();
    assert_eq!(selected.offset, 100);
    assert!(read(selected.clone()).is_err());
    selected.scope.snapshot = Some(first.snapshot);
    let page = read(selected.clone()).unwrap();
    assert!(page.next.is_none() && page.selection_available);
    assert_eq!(page.commits[0].sha, root);
    let mut union = request(path, "all", None);
    union.scope.snapshot = Some(read(union.clone()).unwrap().snapshot);
    git(path, &["tag", "new-tag"]);
    assert!(read(union).is_err());
    assert!(read(selected.clone()).is_ok());
    git(path, &["update-ref", "refs/remotes/cache/routes", &root]);
    assert!(read(selected).is_err());
}

#[test]
fn deleting_retagging_and_switching_at_the_same_tip_invalidates_a_saved_view() {
    let dir = setup();
    let path = dir.path();
    git(path, &["tag", "-a", "release", "-m", "Tag"]);
    let mut query = request(path, "ref", Some("refs/tags/release"));
    query.scope.snapshot = Some(read(query.clone()).unwrap().snapshot);
    git(path, &["update-ref", "refs/tags/release", "HEAD"]);
    assert!(read(query.clone()).is_err());
    query.scope.snapshot = Some(
        read(request(path, "ref", Some("refs/tags/release")))
            .unwrap()
            .snapshot,
    );
    git(path, &["switch", "-qc", "other"]);
    assert!(read(query.clone()).is_err());
    git(path, &["switch", "-q", "main"]);
    git(path, &["tag", "-d", "release"]);
    query.scope.snapshot = None;
    assert!(read(query).is_err());
}

#[test]
fn unborn_head_does_not_fall_back_to_other_roots() {
    let dir = init();
    let path = dir.path();
    let head = request(path, "head", None);
    assert!(read(head.clone()).unwrap().commits.is_empty());
    let tree = git(path, &["write-tree"]);
    let sole = git(path, &["commit-tree", &tree, "-m", "First release"]);
    git(path, &["update-ref", "refs/tags/first", &sole]);
    assert!(read(head).unwrap().commits.is_empty());
    let all = read(request(path, "all", None)).unwrap();
    assert_eq!(all.commits[0].sha, sole);
}

#[test]
fn revision_syntax_private_refs_and_foreign_identities_never_reach_the_walk() {
    let dir = setup();
    let path = dir.path();
    for bad in [
        "HEAD",
        "main",
        "--all",
        "refs/heads/main~1",
        "refs/stash",
        "refs/heads/Main",
    ] {
        assert!(read(request(path, "ref", Some(bad))).is_err(), "{bad}");
    }
    let query = request(path, "all", None);
    assert!(read(RefRequest {
        selection: Some("abc123".into()),
        ..query.clone()
    })
    .is_err());
    assert!(read(RefRequest {
        instance: "other".into(),
        ..query.clone()
    })
    .is_err());
    assert!(read(RefRequest { offset: 1, ..query }).is_err());
}

#[test]
fn graph_overrides_cannot_silently_change_the_walk_or_resume_a_stale_page() {
    let dir = setup();
    let path = dir.path();
    let parent = git(path, &["rev-parse", "HEAD"]);
    git(path, &["commit", "--allow-empty", "-qm", "Later"]);
    let mut query = request(path, "all", None);
    query.selection = Some(parent.clone());
    let first = read(query.clone()).unwrap();
    assert_eq!(first.commits.len(), 2);
    query.scope.snapshot = Some(first.snapshot);
    let head = query.head.as_deref().unwrap();
    fs::write(query.git_dir.join("shallow"), format!("{head}\n")).unwrap();
    assert!(read(query.clone()).is_err());
    query.scope.snapshot = None;
    let shortened = read(query.clone()).unwrap();
    assert_eq!(shortened.commits.len(), 1);
    assert!(!shortened.selection_available);
    fs::create_dir_all(query.git_dir.join("info")).unwrap();
    fs::write(
        query.git_dir.join("info/grafts"),
        format!("{head} {parent}\n"),
    )
    .unwrap();
    assert!(read(query).is_err());
}

#[test]
fn restore_an_ancestor_beyond_backdated_updates_and_an_independent_tip() {
    let dir = setup();
    let repo = dir.path();
    let commit = |parent: &str, day: &str, msg: &str| {
        dated_git(
            repo,
            &["commit-tree", "HEAD^{tree}", "-p", parent, "-m", msg],
            day,
        )
    };
    let original = commit("HEAD", "1798243200 +0000", "Saved");
    let independent = commit("HEAD", "1798156800 +0000", "Other branch");
    git(repo, &["branch", "independent", &independent]);
    let mut tip = original.clone();
    for i in 0..105 {
        tip = commit(&tip, "1798102800 +0000", &format!("Arrival {i}"));
    }
    git(repo, &["update-ref", "refs/remotes/origin/main", &tip]);
    let mut query = request(repo, "all", None);
    query.selection = Some(original.clone());
    let page = read(query.clone()).unwrap();
    assert!(!page.commits.iter().any(|row| row.sha == original));
    assert!(page.selection_available);
    query.scope.snapshot = Some(page.snapshot);
    query.offset = page.next.unwrap();
    assert!(read(query)
        .unwrap()
        .commits
        .iter()
        .any(|row| row.sha == original));
}
