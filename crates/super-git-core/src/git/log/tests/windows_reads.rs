use super::*;

#[test]
fn local_main_linked_catalog_and_revision_files_preserve_index() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    let linked = temp.path().join("linked");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "core.autocrlf", "false"]);
    fs::write(root.join("route.txt"), "before\n").unwrap();
    git(&root, &["add", "route.txt"]);
    git(&root, &["commit", "-qm", "base"]);
    fs::write(root.join("route.txt"), "after\n").unwrap();
    git(&root, &["add", "route.txt"]);
    git(&root, &["commit", "-qm", "second"]);
    git(
        &root,
        &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
    );
    let before_index = fs::read(root.join(".git/index")).unwrap();
    let before_work = fs::read(root.join("route.txt")).unwrap();

    let page = read_desktop_log(request(&root)).unwrap();
    let link = read_desktop_log(request(&linked)).unwrap();
    assert_eq!(page.instance, link.instance);
    assert_eq!(page.family, link.family);
    assert_ne!(page.member_id, link.member_id);
    assert_ne!(page.snapshot, link.snapshot);
    assert_eq!(page.commits.len(), 2);
    assert_eq!(page.head, link.head);
    let catalog = catalog::register(catalog::CatalogRequest { path: root.clone() }).unwrap();
    assert_eq!(catalog.entries.len(), 2);
    assert!(catalog.entries.iter().all(|entry| entry.available));
    assert!(catalog
        .entries
        .iter()
        .any(|entry| entry.member_id == page.member_id));
    assert!(catalog
        .entries
        .iter()
        .any(|entry| entry.member_id == link.member_id));

    let query = serde_json::json!({
        "path": page.path, "git_dir": page.git_dir, "family": page.family,
        "instance": page.instance, "head": page.head, "branch": page.branch,
        "scope": {"kind":"head", "name":null, "snapshot":page.snapshot},
        "offset":0, "selection":page.head
    });
    let request = serde_json::json!({
        "query":query, "member_id":page.member_id, "action":"tree", "token":""
    });
    let tree =
        serde_json::to_value(files::inspect(serde_json::from_value(request).unwrap()).unwrap())
            .unwrap();
    assert_eq!(tree["entries"][0]["name"], "route.txt");
    assert!(worktree_generation(&page.path, &page.git_dir).is_err());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before_index);
    assert_eq!(fs::read(root.join("route.txt")).unwrap(), before_work);
}

#[test]
fn replaced_linked_checkout_cannot_reuse_old_files_or_ref_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    let linked = temp.path().join("linked");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("route.txt"), "same\n").unwrap();
    git(&root, &["add", "route.txt"]);
    git(&root, &["commit", "-qm", "base"]);
    git(
        &root,
        &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
    );
    let before = read_desktop_log(request(&linked)).unwrap();
    let marker = fs::read(linked.join(".git")).unwrap();
    // Preserve the old directory at a new name; the synthetic replacement
    // deliberately reuses precisely the linked admin and commit.
    fs::rename(&linked, temp.path().join("original-retained")).unwrap();
    fs::create_dir(&linked).unwrap();
    fs::write(linked.join(".git"), marker).unwrap();
    fs::write(linked.join("route.txt"), "same\n").unwrap();
    let after = read_desktop_log(request(&linked)).unwrap();
    assert_eq!(before.instance, after.instance);
    assert_eq!(before.family, after.family);
    assert_eq!(before.head, after.head);
    assert_eq!(before.git_dir, after.git_dir);
    assert_ne!(before.member_id, after.member_id);
    assert_ne!(before.snapshot, after.snapshot);
    let query = serde_json::json!({
        "path":before.path,"git_dir":before.git_dir,"family":before.family,
        "instance":before.instance,"head":before.head,"branch":before.branch,
        "scope":{"kind":"head","name":null,"snapshot":before.snapshot},
        "offset":0,"selection":before.head
    });
    assert!(refs::read(serde_json::from_value(query.clone()).unwrap()).is_err());
    let file_request = serde_json::json!({
        "query":query,"member_id":before.member_id,"action":"tree","token":""
    });
    assert!(files::inspect(serde_json::from_value(file_request).unwrap()).is_err());
}

#[test]
fn windows_family_preflight_rejects_unverified_sibling_head_and_lock_before_git() {
    fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for item in fs::read_dir(dir).unwrap() {
                let item = item.unwrap();
                let path = item.path();
                if item.file_type().unwrap().is_dir() {
                    walk(root, &path, out);
                } else {
                    out.push((
                        path.strip_prefix(root).unwrap().to_owned(),
                        fs::read(path).unwrap(),
                    ));
                }
            }
        }
        let mut result = Vec::new();
        walk(root, root, &mut result);
        result.sort_by(|a, b| a.0.cmp(&b.0));
        result
    }

    for case in [
        "missing-head",
        "hardlink-head",
        "invalid-head",
        "hardlink-lock",
        "directory-lock",
        "primary-hardlink-head",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("repo");
        let linked = temp.path().join("linked");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("route.txt"), "same\n").unwrap();
        git(&root, &["add", "route.txt"]);
        git(&root, &["commit", "-qm", "base"]);
        git(
            &root,
            &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
        );
        let primary = read_desktop_log(request(&root)).unwrap();
        let sibling = read_desktop_log(request(&linked)).unwrap();
        let admin = sibling.git_dir;
        let selected = if case == "primary-hardlink-head" {
            sibling.path
        } else {
            primary.path
        };
        let lock = admin.join("locked");
        // Ordinary locks are legal; a missing lock is also legal.
        fs::write(&lock, "synthetic lock reason\n").unwrap();
        assert!(
            catalog::windows_preflight(&selected).is_ok(),
            "valid lock: {case}"
        );
        let target = match case {
            "hardlink-lock" | "directory-lock" => lock,
            "primary-hardlink-head" => primary.git_dir.join("HEAD"),
            _ => admin.join("HEAD"),
        };
        let retained = temp.path().join("original-retained");
        fs::rename(&target, &retained).unwrap();
        match case {
            "missing-head" => {}
            "hardlink-head" | "hardlink-lock" | "primary-hardlink-head" => {
                fs::hard_link(&retained, &target).unwrap()
            }
            "invalid-head" => fs::write(&target, "ref: refs/heads/../unexpected\n").unwrap(),
            "directory-lock" => fs::create_dir(&target).unwrap(),
            _ => unreachable!(),
        }
        let before = snapshot(temp.path());
        assert!(
            catalog::windows_preflight(&selected).is_err(),
            "preflight accepted {case}"
        );
        assert!(
            read_desktop_log(request(&selected)).is_err(),
            "reader accepted {case}"
        );
        assert!(
            catalog::register(catalog::CatalogRequest { path: selected }).is_err(),
            "catalog accepted {case}"
        );
        assert_eq!(
            snapshot(temp.path()),
            before,
            "read changed metadata or working files: {case}"
        );
    }
}
