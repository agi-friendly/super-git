use std::path::Path;
use std::process::Command;

use super::*;
use crate::config::store::SavedRepository;

#[cfg(windows)]
mod windows_reads;
#[cfg(unix)]
mod working_diffs;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run Git");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

fn request(path: &Path) -> LogRequest {
    LogRequest {
        path: path.to_owned(),
        family: None,
        git_dir: None,
        selection: None,
        cursor: None,
        metadata_only: false,
        include_changes: false,
    }
}

#[test]
fn nul_fields_preserve_tabs_unicode_empty_subject_and_sha256_parents() {
    let id = "a".repeat(64);
    let parent = "b".repeat(64);
    let fields = "author\0committer\0authored\0committed\0date\0-1";
    let data = format!("{id}\0{parent}\0{fields}\0a\tcafé\0{parent}\0\0{fields}\0\0");
    let commits = parse_log(data.as_bytes()).unwrap();
    assert_eq!(commits[0].subject, "a\tcafé");
    assert_eq!(commits[0].parents, vec![parent]);
    assert!(commits[1].parents.is_empty());
    assert!(commits[1].subject.is_empty());
}

#[test]
fn malformed_records_do_not_create_graph_edges() {
    let id = "a".repeat(40);
    let fields = "author\0committer\0authored\0committed\0date\0-1\0text";
    assert!(parse_log(format!("{id}\0HEAD\0{fields}\0").as_bytes()).is_err());
    assert!(parse_log(format!("{id}\0\0test\0").as_bytes()).is_err());
    assert!(parse_log(format!("1234\0\0{fields}\0").as_bytes()).is_err());
    assert!(parse_log(format!("{id}\0\0{fields}").as_bytes()).is_err());
    let mut bad_name = format!("{id}\0\0").into_bytes();
    bad_name.extend_from_slice(b"\xff\0committer\0authored\0committed\0date\0-1\0text\0");
    assert!(parse_log(&bad_name).is_err());
}

#[test]
fn selected_folder_cannot_fall_through_to_the_outer_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let repo = fs::canonicalize(temp.path()).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "outer"]);
    let inner = repo.join("nested");
    let docs = inner.join("docs");
    fs::create_dir_all(&docs).unwrap();
    let page = read_desktop_log_at(request(&docs), &repo).unwrap();
    assert_eq!(page.path, repo);
    fs::create_dir(inner.join(".git")).unwrap();
    assert!(read_desktop_log_at(request(&docs), &inner).is_err());
}

#[test]
fn unborn_detached_and_missing_selection_are_distinct() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let empty = read_log(request(repo)).unwrap();
    assert_eq!(empty.branch.as_deref(), Some("main"));
    assert!(empty.head.is_none() && empty.commits.is_empty() && empty.next.is_none());

    git(repo, &["commit", "--allow-empty", "-qm", "first"]);
    git(repo, &["switch", "-q", "--detach"]);
    let mut lookup = request(repo);
    lookup.selection = Some("1".repeat(40));
    let page = read_log(lookup).unwrap();
    assert!(page.branch.is_none());
    assert_eq!(page.head.as_ref(), Some(&page.commits[0].sha));
    assert!(!page.selection_available);
}

#[test]
fn linked_tree_uses_registry_family_but_requires_its_own_git_dir() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("project");
    let other = temp.path().join("other tree");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "first"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            other.to_str().unwrap(),
        ],
    );
    let child = other.join("nested");
    fs::create_dir(&child).unwrap();

    let main = read_log(request(&repo)).unwrap();
    let linked = read_log(request(&child)).unwrap();
    assert_eq!(linked.family, SavedRepository::from_path(&repo).unwrap().id);
    assert_eq!(main.family, linked.family);
    assert_ne!(main.git_dir, linked.git_dir);
    assert_eq!(linked.path, fs::canonicalize(other).unwrap());
    assert_eq!(linked.branch.as_deref(), Some("side"));
    let mut stale = request(&linked.path);
    stale.family = Some(linked.family);
    stale.git_dir = Some(main.git_dir);
    assert!(read_log(stale)
        .unwrap_err()
        .to_string()
        .contains("identity changed"));
}

#[test]
fn pages_are_anchored_and_match_the_git_walk() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    for i in 0..PAGE_SIZE {
        git(
            repo,
            &["commit", "--allow-empty", "-qm", &format!("row {i}")],
        );
    }
    assert!(read_log(request(repo)).unwrap().next.is_none());
    git(repo, &["commit", "--allow-empty", "-qm", "tip"]);
    let expected = git(repo, &["rev-list", "--topo-order", "HEAD"]);
    let mut lookup = request(repo);
    lookup.selection = Some(expected.lines().last().unwrap().into());
    let first = read_log(lookup).unwrap();
    assert!(first.selection_available);
    assert_eq!(first.commits.len(), PAGE_SIZE);
    let mut more = request(repo);
    more.cursor = first.next.clone();
    let last = read_log(more).unwrap();
    assert!(last.next.is_none());
    let ids: Vec<_> = first
        .commits
        .iter()
        .chain(&last.commits)
        .map(|row| row.sha.as_str())
        .collect();
    assert_eq!(ids, expected.lines().collect::<Vec<_>>());

    let cursor = first.next.as_ref().unwrap();
    assert_eq!(Some(&cursor.snapshot), first.snapshot.as_ref());
    assert_eq!(last.snapshot, first.snapshot);
    assert_eq!(last.commits[0].sha, cursor.next_sha);
    assert_eq!(last.commits[0].parents, cursor.next_parents);
    let continue_from = |cursor: &Cursor| {
        let mut more = request(repo);
        more.cursor = Some(cursor.clone());
        read_log(more)
    };
    for offset in [0, 1, 200, usize::MAX] {
        assert!(continue_from(&Cursor {
            offset,
            ..cursor.clone()
        })
        .is_err());
    }
    let mut changed = cursor.clone();
    changed.next_parents.push(cursor.tip.clone());
    assert!(continue_from(&changed).is_err());
    let mut changed = cursor.clone();
    changed.member_id.push('1');
    assert!(continue_from(&changed).is_err());
    let legacy = serde_json::json!({"tip": cursor.tip, "offset": PAGE_SIZE});
    assert!(serde_json::from_value::<Cursor>(legacy).is_err());

    // Equal tips don't imply equal checkout or graph scope. Unrelated
    // references must still have no effect on HEAD continuation.
    git(repo, &["branch", "peer"]);
    assert_eq!(continue_from(cursor).unwrap().snapshot, first.snapshot);
    git(repo, &["switch", "-q", "peer"]);
    assert!(continue_from(cursor).is_err());
    git(repo, &["switch", "-q", "--detach"]);
    assert!(continue_from(cursor).is_err());
    git(repo, &["switch", "-q", "main"]);
    let shallow = first.git_dir.join("shallow");
    fs::write(&shallow, format!("{}\n", cursor.next_sha)).unwrap();
    assert!(continue_from(cursor).is_err());
    let shortened = read_log(request(repo)).unwrap();
    assert_ne!(shortened.snapshot, first.snapshot);
    fs::remove_file(shallow).unwrap();
    assert!(continue_from(shortened.next.as_ref().unwrap()).is_err());

    let mut stale = request(repo);
    stale.cursor = first.next;
    git(repo, &["commit", "--allow-empty", "-qm", "moved"]);
    assert!(read_log(stale)
        .unwrap_err()
        .to_string()
        .contains("HEAD changed"));
}

#[test]
fn head_snapshot_matches_checkpoints_and_refuses_legacy_parent_overrides() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["commit", "--allow-empty", "-qm", "first"]);
    let page = read_log(request(repo)).unwrap();
    let catalog = refs::read_catalog(refs::RefRequest {
        path: page.path,
        family: page.family,
        git_dir: page.git_dir.clone(),
        instance: page.instance,
        branch: page.branch,
        head: page.head.clone(),
        scope: refs::Scope {
            kind: "head".into(),
            name: None,
            snapshot: None,
        },
        offset: 0,
        selection: None,
    })
    .unwrap();
    assert_eq!(page.snapshot, Some(catalog.snapshot));
    git(repo, &["config", "advice.graftFileDeprecated", "false"]);
    fs::create_dir_all(page.git_dir.join("info")).unwrap();
    fs::write(
        page.git_dir.join("info/grafts"),
        format!("{}\n", page.head.unwrap()),
    )
    .unwrap();
    assert!(read_desktop_log(request(repo)).is_err());
    let mut metadata = request(repo);
    metadata.metadata_only = true;
    let status = read_desktop_log(metadata).unwrap();
    assert!(status.commits.is_empty() && status.snapshot.is_none());
}

#[test]
fn status_is_opt_in_and_available_for_unborn_and_metadata_reads() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    let minimal: LogRequest = serde_json::from_value(serde_json::json!({"path":repo})).unwrap();
    let log = read_log(minimal).unwrap();
    assert!(log.changes.is_none() && log.changes_error.is_none());

    let mut lookup = request(repo);
    lookup.include_changes = true;
    assert!(read_log(lookup).unwrap().changes.unwrap().is_empty());
    fs::create_dir(repo.join("new")).unwrap();
    fs::write(repo.join("new/file.txt"), "new").unwrap();
    git(repo, &["config", "status.showUntrackedFiles", "no"]);
    let mut lookup = request(repo);
    lookup.include_changes = true;
    lookup.metadata_only = true;
    let page = read_log(lookup).unwrap();
    assert!(page.head.is_none() && page.commits.is_empty());
    assert_eq!(
        serde_json::to_value(&page.changes).unwrap(),
        serde_json::json!([{
            "path": "new/file.txt",
            "original": null,
            "index": "?",
            "worktree": "?",
            "conflict": false,
        }])
    );
}

#[test]
fn status_distinguishes_index_and_worktree_and_preserves_rename_paths() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("old name"), "move").unwrap();
    fs::write(repo.join("mixed"), "before").unwrap();
    git(repo, &["add", "."]);
    git(
        repo,
        &["commit", "-qm", "first", "--date=2001-01-01T01:00:00Z"],
    );
    git(repo, &["mv", "old name", "new name"]);
    fs::write(repo.join("mixed"), "staged").unwrap();
    git(repo, &["add", "mixed"]);
    fs::write(repo.join("mixed"), "working").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let mut lookup = request(repo);
    lookup.include_changes = true;
    let page = read_log(lookup).unwrap();
    assert_eq!(
        page.commits[0].date,
        git(repo, &["log", "-1", "--format=%cs"])
    );
    assert_eq!(
        page.commits[0].timestamp.to_string(),
        git(repo, &["log", "-1", "--format=%ct"])
    );
    let files = page.changes.unwrap();
    assert_eq!(files.len(), 2);
    let mixed = files.iter().find(|row| row.path == "mixed").unwrap();
    assert_eq!((mixed.index, mixed.worktree), ('M', 'M'));
    assert!(mixed.original.is_none() && !mixed.conflict);
    let moved = files.iter().find(|row| row.path == "new name").unwrap();
    assert_eq!((moved.index, moved.worktree), ('R', ' '));
    assert_eq!(moved.original.as_deref(), Some("old name"));
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(repo.join("mixed")).unwrap(), b"working");
}

#[test]
fn metadata_reports_an_unmerged_path_without_changing_index_stages() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    for content in ["base", "theirs", "ours"] {
        fs::write(repo.join("file"), content).unwrap();
        git(repo, &["add", "file"]);
        git(repo, &["commit", "-qm", content]);
    }
    git(repo, &["read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1"]);
    let before = fs::read(repo.join(".git/index")).unwrap();
    let mut lookup = request(repo);
    lookup.include_changes = true;
    lookup.metadata_only = true;
    let page = read_log(lookup).unwrap();
    assert!(page.commits.is_empty() && page.head.is_some());
    let files = page.changes.unwrap();
    assert_eq!(files.len(), 1);
    assert!(files[0].conflict);
    assert_eq!((files[0].index, files[0].worktree), ('U', 'U'));
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), before);
}

#[test]
fn status_failure_keeps_history_without_reporting_clean() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["commit", "-qm", "first", "--allow-empty"]);
    git(repo, &["config", "status.relativePaths", "invalid-boolean"]);
    let mut lookup = request(repo);
    lookup.include_changes = true;
    let page = read_log(lookup).unwrap();
    assert_eq!(page.commits[0].subject, "first");
    assert!(page.changes.is_none() && page.changes_error.is_some());
}

#[test]
fn status_paths_are_exact_or_rejected() {
    let files = changes::parse("C  new\nfile\0old\tname\0?? café\0".as_bytes()).unwrap();
    assert_eq!(files[0].path, "new\nfile");
    assert_eq!(files[0].original.as_deref(), Some("old\tname"));
    assert_eq!(files[1].path, "café");
    assert!(changes::parse(b"?? x\0?? \xff\0").is_err());
    assert!(changes::parse(b"R  to\0").is_err());
    assert!(changes::parse(b" M path").is_err());
    assert!(changes::parse(b"?? \0").is_err());
    assert!(changes::parse(b"   work\0").is_err());
    assert!(changes::parse(b"?  work\0").is_err());
}

fn status_fixture() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q", "-b", "main", "--object-format=sha1"]);
    fs::write(root.join("route.txt"), "before\n").unwrap();
    git(root, &["add", "route.txt"]);
    git(root, &["commit", "-qm", "base"]);
    fs::write(root.join("route.txt"), "after an edit\n").unwrap();
    temp
}

fn file_status(root: &Path) -> LogPage {
    let mut input = request(root);
    input.include_changes = true;
    read_desktop_log(input).unwrap()
}

fn assert_uncertain(root: &Path) {
    let before = fs::read(root.join(".git/index")).unwrap();
    let page = file_status(root);
    assert!(page.changes.is_none() && page.changes_error.is_some());
    assert_eq!(page.commits.len(), 1);
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    assert!(!root.join("filter-ran").exists());
}

#[test]
fn installed_global_filter_is_different_from_an_active_rule() {
    // The filter must come from a real global scope without changing the
    // environment of unrelated tests running on other threads.
    const CHILD: &str = "SUPER_GIT_TEST_FILTER_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        fs::write(
            home.path().join(".gitconfig"),
            "[filter \"lfs\"]\n clean = touch filter-ran\n required = true\n",
        )
        .unwrap();
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(CHILD, "1")
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
        assert!(String::from_utf8_lossy(&run.stdout).contains("1 passed"));
        return;
    }
    let temp = status_fixture();
    let root = temp.path();
    let attrs = root.join(".gitattributes");
    fs::write(&attrs, "*.bin filter=lfs\n*.txt text\n").unwrap();
    let idle = file_status(root);
    assert!(idle
        .changes
        .unwrap()
        .iter()
        .any(|file| file.path == "route.txt" && file.worktree == 'M'));
    fs::write(&attrs, "*.txt filter=lfs\n").unwrap();
    assert_uncertain(root);
    git(root, &["add", ".gitattributes"]);
    fs::write(&attrs, "*.txt text\n").unwrap();
    assert_uncertain(root);
}

#[test]
fn absent_driver_and_ambiguous_attribute_values_stay_unavailable() {
    let temp = status_fixture();
    let root = temp.path();
    for name in ["lfs", "unset", "unspecified", "set"] {
        fs::write(
            root.join(".gitattributes"),
            format!("*.txt filter={name}\n"),
        )
        .unwrap();
        assert_uncertain(root);
    }
}

#[test]
fn local_includes_and_forced_attribute_sources_are_not_authority() {
    let temp = status_fixture();
    let root = temp.path();
    git(root, &["config", "attr.tree", "HEAD"]);
    assert_uncertain(root);
    git(root, &["config", "--unset", "attr.tree"]);
    fs::write(
        root.join(".git/local-rules"),
        "[filter \"local\"]\n clean = touch filter-ran\n",
    )
    .unwrap();
    git(root, &["config", "include.path", "local-rules"]);
    assert_uncertain(root);
}

#[test]
fn changing_a_driver_after_preflight_cannot_execute_it_or_publish_the_result() {
    let temp = status_fixture();
    let root = temp.path().canonicalize().unwrap();
    let page = file_status(&root);
    let view = filters::WorktreeGit::new(&root, &page.git_dir, page.head.as_deref()).unwrap();
    git(&root, &["config", "filter.late.clean", "touch filter-ran"]);
    fs::write(root.join(".gitattributes"), "*.txt filter=late\n").unwrap();
    let mut command = offline(&Git::default(), &root);
    view.isolate(&mut command);
    command.args(["status", "--porcelain=v1", "-z"]);
    let _untrusted = bounded_output(command, None, 4096).unwrap();
    assert!(view.recheck().is_err());
    assert!(!root.join("filter-ran").exists());
}

#[cfg(unix)]
#[test]
fn redirected_attribute_files_and_unchecked_index_paths_fail_closed() {
    let temp = status_fixture();
    let root = temp.path();
    git(root, &["update-index", "--assume-unchanged", "route.txt"]);
    assert_uncertain(root);
    git(
        root,
        &["update-index", "--no-assume-unchanged", "route.txt"],
    );
    let info = root.join(".git/info");
    fs::create_dir_all(&info).unwrap();
    fs::rename(&info, root.join(".git/other")).unwrap();
    std::os::unix::fs::symlink("other", &info).unwrap();
    assert_uncertain(root);
}

fn catalog(path: &Path) -> Result<catalog::Catalog> {
    catalog::read(catalog::CatalogRequest {
        path: path.to_owned(),
    })
}

#[test]
fn catalog_selects_the_real_linked_root_and_uses_the_log_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().join("경로 하나/app");
    let linked = tmp.path().join("경로 둘/app");
    fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "develop"]);
    git(&main, &["commit", "-qm", "first", "--allow-empty"]);
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/map",
            linked.to_str().unwrap(),
        ],
    );
    fs::create_dir(linked.join("inside")).unwrap();
    fs::write(linked.join("draft"), "staged").unwrap();
    git(&linked, &["add", "draft"]);
    fs::write(linked.join("draft"), "working").unwrap();
    let identity = read_desktop_log(request(&linked)).unwrap();
    let index = identity.git_dir.join("index");
    let before = fs::read(&index).unwrap();
    let result = catalog(&linked.join("inside")).unwrap();
    assert_eq!(result.selected, identity.path);
    assert_eq!(result.entries.len(), 2);
    let parent = &result.entries[0];
    let child = &result.entries[1];
    assert!(parent.main && parent.available && child.available && !child.main);
    assert_eq!(parent.branch, "develop");
    assert_eq!(parent.path, fs::canonicalize(&main).unwrap());
    assert_eq!(parent.name, child.name);
    assert_eq!(child.branch, "feature/map");
    assert_eq!(child.git_dir, identity.git_dir);
    assert_eq!(child.path, identity.path);
    assert_eq!(child.family, identity.family);
    assert_eq!(child.instance, identity.instance);
    assert_eq!(child.family, parent.family);
    assert_eq!(child.instance, parent.instance);
    assert_ne!(child.git_dir, parent.git_dir);
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(linked.join("draft")).unwrap(), b"working");

    git(&linked, &["branch", "-m", "feature/new-name"]);
    let renamed = catalog(&main).unwrap();
    assert_eq!(renamed.entries[1].branch, "feature/new-name");
    assert_eq!(renamed.entries[1].git_dir, identity.git_dir);
}

#[test]
fn catalog_keeps_missing_or_replaced_siblings_unavailable() {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path().join("primary");
    let linked = tmp.path().join("linked");
    fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    git(&main, &["commit", "-qm", "first", "--allow-empty"]);
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    let original = catalog(&main).unwrap();
    let child = &original.entries[1];
    assert!(child.branch.starts_with("Detached HEAD  ") && child.available);
    let displaced = tmp.path().join("displaced");
    fs::rename(&linked, &displaced).unwrap();
    let check = || {
        let result = catalog(&main).unwrap();
        assert_eq!(result.entries.len(), 2);
        let stale = &result.entries[1];
        assert!(!stale.available);
        assert!(stale.git_dir.as_os_str().is_empty());
        assert_eq!(stale.path, child.path);
        assert_eq!(stale.family, child.family);
    };
    check();
    fs::create_dir(&linked).unwrap();
    git(&linked, &["init", "-q", "-b", "main"]);
    check();
    assert_ne!(catalog(&linked).unwrap().entries[0].family, child.family);
}

#[test]
fn catalog_has_no_default_checkout_for_a_bare_primary() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("example.git");
    let linked = tmp.path().join("linked");
    fs::create_dir(&bare).unwrap();
    git(&bare, &["init", "-q", "-b", "main", "--bare"]);
    assert!(catalog(&bare).is_err());
    let tree = git(&bare, &["hash-object", "-t", "tree", "--stdin", "-w"]);
    let tip = git(&bare, &["commit-tree", &tree, "-m", "initial"]);
    git(&bare, &["update-ref", "refs/heads/main", &tip]);
    git(
        &bare,
        &["worktree", "add", "-q", linked.to_str().unwrap(), "main"],
    );
    let result = catalog(&linked).unwrap();
    assert_eq!(result.entries.len(), 1);
    assert!(!result.entries[0].main);
    assert_eq!(result.entries[0].branch, "main");
}

#[test]
fn catalog_accepts_unborn_and_resolves_selected_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("new");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "start"]);
    let result = catalog(&root).unwrap();
    assert_eq!(result.entries.len(), 1);
    assert_eq!(result.entries[0].branch, "start");
    assert!(result.entries[0].main && result.entries[0].available);
    #[cfg(unix)]
    {
        let alias = tmp.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert_eq!(catalog(&alias).unwrap().selected, result.selected);
    }
}

#[cfg(unix)]
mod discovery {
    use super::*;
    use crate::git::log::catalog::{discover, inspect_family};
    use std::os::unix::fs::symlink;

    fn init(path: &Path) {
        fs::create_dir_all(path).unwrap();
        git(path, &["init", "-q", "-b", "main", "--object-format=sha1"]);
    }

    fn family(root: &Path) -> (PathBuf, PathBuf) {
        let main = root.join("경로 하나/app");
        let linked = root.join("coast review");
        init(&main);
        git(&main, &["commit", "--allow-empty", "-qm", "first"]);
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "work/topic",
                linked.to_str().unwrap(),
            ],
        );
        (main, linked)
    }

    fn refused(root: &Path, path: &Path, reason: &str) {
        let error = discover(root, path).expect_err("discovery must fail closed");
        assert!(
            error.contains(reason),
            "{error:?} should mention {reason:?}"
        );
    }

    fn family_anchor(main: &Path) -> serde_json::Value {
        let entry = &discover(main, main).unwrap().entries[0];
        serde_json::json!({
            "path": main, "git_dir": entry.git_dir,
            "family": entry.family, "instance": entry.instance,
        })
    }

    fn check_family(
        input: &serde_json::Value,
    ) -> std::result::Result<serde_json::Value, &'static str> {
        let query = serde_json::from_value(input.clone()).unwrap();
        inspect_family(query).map(|page| serde_json::to_value(page).unwrap())
    }

    #[test]
    fn family_grant_covers_only_exact_parent_directories() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (main, linked) = family(&root);
        let mut query = family_anchor(&main);
        query["roots"] = serde_json::json!([&root]);
        // The main worktree is a grandchild, not a direct child.
        assert!(check_family(&query).is_err());
        query["roots"] = serde_json::json!([main.parent(), &root]);
        let initial = check_family(&query).unwrap();
        let mut refresh = family_anchor(&main);
        refresh["parents"] = initial["parents"].clone();
        assert_eq!(initial, check_family(&refresh).unwrap());
        let scheduled = &initial["entries"][1];
        assert_eq!(scheduled["path"], serde_json::json!(linked));
        assert_eq!(scheduled["status"], "ready");
        git(&linked, &["branch", "-m", "another-name"]);
        let renamed = check_family(&refresh).unwrap();
        assert_eq!(renamed["entries"][1]["member_id"], scheduled["member_id"]);
        assert_eq!(renamed["entries"][1]["branch"], "another-name");
        refresh["proof"] = initial["proof"].clone();
        assert!(check_family(&refresh).is_err());
        refresh["proof"] = renamed["proof"].clone();
        assert_eq!(check_family(&refresh).unwrap(), renamed);
    }

    #[test]
    fn a_missing_or_replaced_linked_checkout_cannot_inherit_family_access() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (main, linked) = family(&root);
        let mut query = family_anchor(&main);
        query["roots"] = serde_json::json!([main.parent(), &root]);
        let fresh = check_family(&query).unwrap();
        assert_eq!(fresh["entries"][1]["available"], true);
        git(&main, &["worktree", "lock", linked.to_str().unwrap()]);
        fs::rename(&linked, root.join("away")).unwrap();
        let absent = check_family(&query).unwrap();
        assert_eq!(absent["entries"][1]["status"], "missing");
        assert_eq!(absent["entries"][1]["locked"], true);
        init(&linked);
        let replaced = check_family(&query).unwrap();
        assert_eq!(replaced["entries"][1]["status"], "blocked");
        assert_eq!(replaced["entries"][1]["available"], false);
        assert_eq!(replaced["entries"][1]["member_id"], "");
    }

    #[test]
    fn grant_rejects_settings_that_need_review_and_indirect_pointer_detours() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (main, linked) = family(&root);
        let mut query = family_anchor(&main);
        query["roots"] = serde_json::json!([main.parent(), &root]);
        let admin = catalog(&linked).unwrap().entries[1].git_dir.clone();
        let file = admin.join("gitdir");
        let saved = fs::read(&file).unwrap();
        fs::create_dir(root.join("unrelated")).unwrap();
        fs::write(
            &file,
            format!("{}/unrelated/../coast review/.git\n", root.display()),
        )
        .unwrap();
        assert!(check_family(&query).is_err());
        fs::write(file, saved).unwrap();
        assert!(check_family(&query).is_ok());
        git(&main, &["config", "review.label", "preview"]);
        assert!(check_family(&query).is_err());
    }

    #[test]
    fn included_only_excludes_endpoints_before_any_symlink_or_existence_check() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (main, linked) = family(&root);
        let admin = catalog(&linked).unwrap().entries[1].git_dir.clone();
        let inside = main.parent().unwrap().join("included");
        git(
            &main,
            &["worktree", "add", "--detach", inside.to_str().unwrap()],
        );
        git(&main, &["worktree", "lock", inside.to_str().unwrap()]);
        let mut query = family_anchor(&main);
        query["roots"] = serde_json::json!([main.parent()]);
        assert!(check_family(&query).is_err());
        query["included_only"] = true.into();
        let initial = check_family(&query).unwrap();
        assert_eq!(initial["excluded"], 1);
        assert!(!initial.to_string().contains("coast review"));
        assert_eq!(initial["entries"].as_array().unwrap().len(), 2);
        assert_eq!(initial["entries"][0]["main"], true);
        assert_eq!(initial["entries"][1]["locked"], true);
        assert_eq!(initial["entries"][1]["detached"], true);

        let mut confirmation = family_anchor(&main);
        confirmation["parents"] = initial["parents"].clone();
        confirmation["proof"] = initial["proof"].clone();
        confirmation["included_only"] = true.into();
        fs::rename(&linked, root.join("saved")).unwrap();
        symlink(&linked, &linked).unwrap();
        assert_eq!(initial, check_family(&confirmation).unwrap());

        // A different excluded pointer cannot reuse the same approval,
        // even when its count and all approved worktrees stayed the same.
        fs::write(
            admin.join("gitdir"),
            format!(
                "{}/outside/.git
",
                root.display()
            ),
        )
        .unwrap();
        assert!(check_family(&confirmation).is_err());
        fs::rename(&inside, root.join("disconnected")).unwrap();
        let missing = check_family(&query).unwrap();
        assert_eq!(missing["entries"][1]["status"], "missing");
        assert_eq!(missing["entries"][1]["prunable"], false);
    }

    #[test]
    fn partial_scope_requires_explicit_choice_and_an_included_anchor() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (main, linked) = family(&root);
        let mut query = family_anchor(&main);
        query["roots"] = serde_json::json!([main.parent(), &root]);
        let full = check_family(&query).unwrap();
        query["included_only"] = false.into();
        assert_eq!(full, check_family(&query).unwrap());
        query["included_only"] = true.into();
        let scoped = check_family(&query).unwrap();
        assert_eq!(scoped["excluded"], 0);
        assert_eq!(scoped["entries"], full["entries"]);
        assert_ne!(scoped["proof"], full["proof"]);
        query["roots"] = serde_json::json!([&root]);
        assert!(check_family(&query).is_err());
        query["roots"] = serde_json::json!([main.parent()]);
        query["path"] = serde_json::json!(linked);
        query["git_dir"] = full["entries"][1]["git_dir"].clone();
        assert!(check_family(&query).is_err());
        query["included_only"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<catalog::FamilyQuery>(query).is_err());
    }

    #[test]
    fn exact_main_and_linked_checkouts_keep_the_direct_reader_identity() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let direct = catalog(&linked).unwrap();
        let index = direct.entries[1].git_dir.join("index");
        fs::write(linked.join("draft"), "staged").unwrap();
        git(&linked, &["add", "draft"]);
        fs::write(linked.join("draft"), "working").unwrap();
        let before = fs::read(&index).unwrap();
        for (folder, expected) in [(&main, &direct.entries[0]), (&linked, &direct.entries[1])] {
            let result = discover(&root, folder).unwrap();
            assert_eq!(result.selected, *folder);
            assert_eq!(result.entries.len(), 1);
            assert_eq!(
                serde_json::to_value(&result.entries[0]).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(fs::read(linked.join("draft")).unwrap(), b"working");
        assert!(discover(&main, &main).unwrap().entries[0].main);
        refused(&linked, &linked, "outside the discovery root");
    }

    #[test]
    fn relative_reciprocal_pointers_must_stay_inside_the_scope() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let admin = catalog(&linked).unwrap().entries[1].git_dir.clone();
        let pointer = linked.join(".git");
        fs::write(
            &pointer,
            format!(
                "gitdir: ../{}\n",
                admin.strip_prefix(&root).unwrap().display()
            ),
        )
        .unwrap();
        fs::write(admin.join("gitdir"), "../../../../../coast review/.git\n").unwrap();
        let result = discover(&root, &linked).unwrap();
        assert_eq!(result.entries[0].git_dir, admin);
        assert_eq!(result.entries[0].branch, "work/topic");
        fs::write(admin.join("gitdir"), "../../../../../other/.git\n").unwrap();
        refused(&root, &linked, "gitfile");
        fs::write(admin.join("gitdir"), format!("{}\n", pointer.display())).unwrap();
        fs::write(admin.join("commondir"), "../../../..\n").unwrap();
        refused(&root, &linked, "gitfile");
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        symlink(&main, root.join("alias")).unwrap();
        fs::write(
            &pointer,
            format!(
                "gitdir: ../alias/../{}\n",
                admin.strip_prefix(&root).unwrap().display()
            ),
        )
        .unwrap();
        refused(&root, &linked, "Symbolic");
        fs::write(&pointer, "gitdir: ../../outside/.git/worktrees/a\n").unwrap();
        refused(&root, &linked, "outside the discovery root");
        fs::write(&pointer, "gitdir: ../경로 하나/app/.git/modules/child\n").unwrap();
        refused(&root, &linked, "Submodules");
    }

    #[test]
    fn main_does_not_open_untrusted_siblings_or_require_them_inside_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let admin = catalog(&linked).unwrap().entries[1].git_dir.clone();
        fs::remove_file(admin.join("gitdir")).unwrap();
        symlink(root.join("missing"), admin.join("gitdir")).unwrap();
        fs::write(linked.join(".git"), "invalid\n").unwrap();
        let found = discover(main.parent().unwrap(), &main).unwrap();
        assert_eq!(found.entries.len(), 1);
        assert_eq!(found.selected, main);
        assert!(found.entries[0].main);
        refused(&root, &linked, "gitfile");
    }

    #[test]
    fn exact_folder_only_with_no_nested_bare_or_administrative_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let main = root.join("main");
        init(&main);
        let nested = main.join("nested");
        init(&nested);
        refused(&root, &nested, "Nested");
        refused(&main, &nested, "Nested");
        refused(&root, &main.join(".git"), "administrative");
        refused(&root, &root, "invalid Git metadata");
        refused(&root, &root.join("main/../main"), "exact checkout");
        refused(&root, &root.join("main/."), "exact checkout");
        refused(Path::new("relative"), &main, "exact checkout");
        refused(&main, &root, "exact checkout");
        let bare = root.join("archive.git");
        fs::create_dir(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        refused(&root, &bare, "Bare");
        init(&bare.join("nested"));
        refused(&root, &bare.join("nested"), "Bare");
        let alias = root.join("alias");
        symlink(&main, &alias).unwrap();
        refused(&root, &alias, "Symbolic");
        refused(&alias, &alias, "Symbolic");
        let fake = root.join("fake");
        fs::create_dir_all(fake.join(".git")).unwrap();
        assert!(discover(&root, &fake).is_err());
        fs::remove_dir(fake.join(".git")).unwrap();
        fs::write(fake.join(".git"), vec![b'a'; 65_537]).unwrap();
        refused(&root, &fake, "limit");
    }

    #[test]
    fn unborn_and_detached_heads_are_distinct_and_invalid_heads_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let main = root.join("main");
        init(&main);
        assert_eq!(discover(&root, &main).unwrap().entries[0].branch, "main");
        git(&main, &["commit", "--allow-empty", "-qm", "first"]);
        git(&main, &["switch", "-q", "--detach"]);
        let sha = git(&main, &["rev-parse", "HEAD"]);
        let found = discover(&root, &main).unwrap();
        assert_eq!(
            found.entries[0].branch,
            format!("Detached HEAD  {}", &sha[..10])
        );
        for text in [
            "ref: refs/heads/../../elsewhere",
            "ref: refs/other/x",
            "invalid",
        ] {
            fs::write(main.join(".git/HEAD"), text).unwrap();
            refused(&root, &main, "HEAD");
        }
    }

    #[test]
    fn common_editor_and_tracking_preferences_preserve_checkout_identity() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let before = catalog(&linked).unwrap();
        for (key, value) in [
            ("branch.work/topic.vscode-merge-base", "origin/main"),
            ("branch.main.description", "Review the evening route"),
            ("pull.rebase", "true"),
            ("pull.ff", "only"),
            ("fetch.prune", "true"),
            ("remote.origin.prune", "false"),
            ("core.fsmonitor", "false"),
        ] {
            git(&main, &["config", key, value]);
        }
        let config = main.join(".git/config");
        let preserved = fs::read(&config).unwrap();
        for entry in before.entries {
            let result = discover(&root, &entry.path).unwrap();
            assert_eq!(result.entries.len(), 1);
            assert_eq!(
                serde_json::to_value(&result.entries[0]).unwrap(),
                serde_json::to_value(entry).unwrap()
            );
        }
        assert_eq!(fs::read(&config).unwrap(), preserved);
    }

    #[test]
    fn built_in_monitor_and_cache_preferences_preserve_the_exact_checkout() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let before = catalog(&linked).unwrap();
        let config = main.join(".git/config");
        let pristine = fs::read_to_string(&config).unwrap();
        // Finish Git setup before enabling either preference. Only guarded
        // product reads can touch the configured worktrees from here on.
        for settings in [
            "[core]\n fsmonitor = true",
            "[core]\n untrackedCache = true",
            "[core]\n fsmonitor = TRUE\n untrackedCache = false",
            "[core]\n fsmonitor = true\n untrackedCache = true\n[extensions]\n worktreeConfig = true",
        ] {
            let configured = format!("{pristine}\n{settings}\n");
            fs::write(&config, &configured).unwrap();
            for expected in &before.entries {
                let index = expected.git_dir.join("index");
                let bytes = fs::read(&index).unwrap();
                let scoped = discover(&root, &expected.path).unwrap();
                assert_eq!(scoped.entries.as_slice(), std::slice::from_ref(expected));
                assert_eq!(catalog(&expected.path).unwrap().entries, before.entries);
                let mut query = request(&expected.path);
                query.include_changes = true;
                assert!(read_desktop_log(query).unwrap().changes.unwrap().is_empty());
                assert_eq!(fs::read(index).unwrap(), bytes);
            }
            assert_eq!(fs::read_to_string(&config).unwrap(), configured);
        }
    }

    #[test]
    fn git_written_worktree_identity_settings_need_explicit_opt_in() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        git(&main, &["config", "extensions.worktreeConfig", "true"]);
        git(
            &main,
            &[
                "config",
                "--worktree",
                "user.email",
                "route@example.invalid",
            ],
        );
        git(
            &linked,
            &["config", "--worktree", "user.name", "Route Reviewer"],
        );
        let direct = catalog(&linked).unwrap();
        let file = direct.entries[1].git_dir.join("config.worktree");
        let original = fs::read(&file).unwrap();
        for entry in direct.entries {
            let scoped = discover(&root, &entry.path).unwrap();
            assert_eq!(
                serde_json::to_value(&scoped.entries[0]).unwrap(),
                serde_json::to_value(&entry).unwrap()
            );
        }
        assert_eq!(fs::read(&file).unwrap(), original);
        git(&main, &["config", "extensions.worktreeConfig", "false"]);
        refused(&root, &linked, "per-worktree");
        refused(&root, &main, "per-worktree");
    }

    #[test]
    fn individual_worktree_settings_cannot_redirect_the_reader() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        git(&main, &["config", "extensions.worktreeConfig", "true"]);
        let admin = catalog(&linked).unwrap().entries[1].git_dir.clone();
        let local = admin.join("config.worktree");
        for setting in [
            "[include]\n path = /outside",
            "[includeIf \"gitdir:*\"]\n path = /outside",
            "[core]\n worktree = /outside",
            "[core]\n fsmonitor = !run",
            "[credential]\n helper = !run",
            "[user]\n signingkey = ignored",
            "[user]\n name = sample\\\ncontinued",
        ] {
            fs::write(&local, setting).unwrap();
            refused(&root, &linked, "settings");
            // Discovery of the primary must not inspect sibling configurations.
            assert!(discover(&root, &main).is_ok());
        }
        fs::remove_file(&local).unwrap();
        let other = root.join("other");
        fs::write(&other, "[user]\n name = sample\n").unwrap();
        symlink(&other, &local).unwrap();
        refused(&root, &linked, "Symbolic");
        fs::remove_file(&local).unwrap();
        fs::hard_link(&other, &local).unwrap();
        refused(&root, &linked, "metadata");
    }

    #[test]
    fn preference_keys_do_not_allow_unknown_or_executable_settings() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let config = main.join(".git/config");
        let pristine = fs::read_to_string(&config).unwrap();
        for setting in [
            "[branch \"main\"]\n vscode-merge-base = !run",
            "[pull]\n rebase = !run",
            "[fetch]\n prune = yesPlease",
            "[remote \"origin\"]\n uploadpack = !run",
            "[extensions]\n worktreeConfig = true\n worktreeConfig = false",
            "[core]\n fsmonitor = true.sh",
            "[core]\n fsmonitor = true\n fsmonitor = false",
            "[core]\n fsmonitor = ./monitor\n fsmonitor = true",
            "[core]\n fsmonitor = on",
            "[core]\n fsmonitor = 1",
            "[core]\n untrackedCache = keep",
            "[core]\n untrackedCache = true\n untrackedCache = true",
            "[core]\n untrackedCache = yes",
            "[core]\n fsmonitor = true\n hooksPath = other",
            "[includeIf \"gitdir:*\"]\n path = /outside",
        ] {
            fs::write(&config, format!("{pristine}\n{setting}\n")).unwrap();
            refused(&root, &main, "settings");
            refused(&root, &linked, "settings");
        }
    }

    #[test]
    fn crlf_gitfiles_keep_exact_reciprocal_checkout_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let admin = catalog(&linked).unwrap().entries[1].git_dir.clone();
        for file in [
            linked.join(".git"),
            admin.join("gitdir"),
            admin.join("commondir"),
        ] {
            let text = fs::read_to_string(&file).unwrap();
            fs::write(
                &file,
                format!("{}\r\n", text.trim_end_matches(['\r', '\n'])),
            )
            .unwrap();
        }
        assert_eq!(discover(&root, &linked).unwrap().entries[0].git_dir, admin);
        // A return pointer to a different existing .git must fail even if
        // both Git directories share this checkout's common directory.
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", main.join(".git").display()),
        )
        .unwrap();
        refused(&root, &linked, "return path");
    }

    #[test]
    fn metadata_redirects_and_executable_settings_are_not_eligible() {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let (main, linked) = family(&root);
        let admin = main.join(".git");
        let other = root.join("saved");
        for name in [
            "HEAD",
            "config",
            "refs",
            "refs/heads",
            "objects",
            "objects/info",
            "objects/pack",
        ] {
            let file = admin.join(name);
            fs::rename(&file, &other).unwrap();
            symlink(&other, &file).unwrap();
            refused(&root, &main, "Symbolic");
            refused(&root, &linked, "Symbolic");
            fs::remove_file(&file).unwrap();
            fs::rename(&other, &file).unwrap();
        }
        for name in [
            "commondir",
            "config.worktree",
            "objects/info/alternates",
            "objects/info/http-alternates",
        ] {
            let pointer = admin.join(name);
            fs::write(&pointer, "../outside\n").unwrap();
            assert!(discover(&root, &main).is_err());
            assert!(discover(&root, &linked).is_err());
            fs::remove_file(&pointer).unwrap();
        }
        let config = admin.join("config");
        let original = fs::read_to_string(&config).unwrap();
        for setting in [
            "[include]\n path = ../untrusted",
            "[IncludeIf \"gitdir:*\"]\n path = ../untrusted",
            "[core]\n worktree = ../outside",
            "[core]\n fsmonitor = ../untrusted",
            "[credential]\n helper = ../untrusted",
            "[core]\n hooksPath = ../outside",
        ] {
            fs::write(&config, format!("{original}\n{setting}\n")).unwrap();
            refused(&root, &main, "settings");
            refused(&root, &linked, "settings");
        }
    }
}
