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
