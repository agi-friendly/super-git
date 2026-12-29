use super::*;

fn against_git(path: &Path) -> ChangedPaths {
    let request = request(path);
    let parents = git(path, &["rev-list", "--parents", "-1", &request.sha]);
    let parents = parents.split_ascii_whitespace().skip(1).collect::<Vec<_>>();
    // A different format independently provides the expected order and
    // exact path bytes, including whitespace that line-based output loses.
    let expected = git(
        path,
        &[
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--name-status",
            "-z",
            "--no-renames",
            parents.first().copied().unwrap_or("--root"),
            &request.sha,
            "--",
        ],
    );
    let index = request.git_dir.join("index");
    let before = fs::read(&index).unwrap();
    let list = changed_paths(request.clone()).unwrap();
    assert_eq!(list.sha, request.sha);
    assert_eq!(list.parents, parents);
    let mut actual = String::new();
    for file in &list.files {
        actual.push_str(&file.status);
        actual.push('\0');
        actual.push_str(&file.path);
        actual.push('\0');
    }
    assert_eq!(actual, expected);
    assert_eq!(fs::read(index).unwrap(), before);
    list
}

#[test]
fn root_rename_empty_and_merge_match_the_first_parent_oracle() {
    let tmp = setup();
    let path = tmp.path();
    let root = against_git(path);
    assert!(root.parents.is_empty());
    assert_eq!(root.files[0].status, "A");

    let name = "그림 정원\tline\n.txt";
    git(path, &["mv", "guide", name]);
    git(path, &["commit", "-qm", "Move"]);
    let renamed = against_git(path);
    assert_eq!(renamed.files.len(), 2);
    assert!(renamed
        .files
        .iter()
        .any(|f| f.status == "D" && f.path == "guide"));
    assert!(renamed
        .files
        .iter()
        .any(|f| f.status == "A" && f.path == name));
    git(path, &["commit", "--allow-empty", "-qm", "Empty"]);
    assert!(against_git(path).files.is_empty());

    git(path, &["switch", "-qc", "topic"]);
    fs::write(path.join("added"), [0, 1]).unwrap();
    git(path, &["add", "added"]);
    git(path, &["commit", "-qm", "Topic"]);
    git(path, &["switch", "-q", "main"]);
    fs::write(path.join(name), "Main").unwrap();
    git(path, &["commit", "-qam", "Other edit"]);
    git(path, &["merge", "-q", "--no-ff", "topic", "-m", "Merge"]);
    let merge = against_git(path);
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(merge.files.len(), 1);
    assert_eq!(merge.files[0].path, "added");
}

#[test]
fn file_list_does_not_preload_an_oversized_patch_or_local_changes() {
    let tmp = setup();
    let path = tmp.path();
    fs::write(path.join("guide"), vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
    git(path, &["commit", "-qam", "Large committed change"]);
    fs::write(path.join("local"), "staged").unwrap();
    git(path, &["add", "local"]);
    fs::write(path.join("guide"), "working").unwrap();
    assert!(inspect(request(path)).is_err());
    let list = against_git(path);
    assert_eq!(list.files.len(), 1);
    assert_eq!(list.files[0].status, "M");
    assert_eq!(list.files[0].path, "guide");
    assert_eq!(
        serde_json::to_value(list)
            .unwrap()
            .as_object()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn named_and_all_reads_reject_stale_pages_and_unreachable_commits() {
    let tmp = setup();
    let path = tmp.path();
    let mut stale = request(path);
    let other = git(path, &["commit-tree", "HEAD^{tree}", "-m", "Other root"]);
    stale.sha.clone_from(&other);
    assert!(changed_paths(stale.clone()).is_err());
    git(path, &["update-ref", "refs/heads/topic", &other]);
    for name in [Some("refs/heads/topic"), None] {
        let displayed = displayed(path, name, &other);
        let list = ref_detail::changed_paths(displayed.clone()).unwrap();
        assert_eq!(list.sha, other);
        assert_eq!(list.files[0].path, "guide");
        let mut missing = displayed.clone();
        missing.scope.snapshot = None;
        assert!(ref_detail::changed_paths(missing).is_err());
        git(path, &["update-ref", "refs/heads/topic", "HEAD"]);
        assert!(ref_detail::changed_paths(displayed).is_err());
        git(path, &["update-ref", "refs/heads/topic", &other]);
    }
    let mut moved = request(path);
    moved.instance = "different".into();
    assert!(changed_paths(moved).is_err());
}

#[test]
fn git_tree_at_the_exact_path_count_limit_and_one_over() {
    let tmp = setup();
    let path = tmp.path();
    let blob = git(path, &["rev-parse", "HEAD:guide"]);
    let entries = (0..4097)
        .map(|i| format!("100644 blob {blob}\trow-{i:04}\n"))
        .collect::<Vec<_>>();
    for n in [4096, 4097] {
        let input = path.join("entries");
        fs::write(&input, entries[..n].concat()).unwrap();
        let tree = Command::new("git")
            .current_dir(path)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .arg("mktree")
            .stdin(fs::File::open(input).unwrap())
            .output()
            .unwrap();
        assert!(tree.status.success());
        let tree = String::from_utf8(tree.stdout).unwrap();
        let root = git(
            path,
            &["commit-tree", tree.trim_end(), "-m", "Bounded tree"],
        );
        git(path, &["update-ref", "HEAD", &root]);
        if n == 4096 {
            assert_eq!(against_git(path).files.len(), n);
        } else {
            assert!(changed_paths(request(path)).is_err());
        }
    }
}
