use super::working_diff::{inspect, Request, Side};
use super::{file_status, fs, git, status_fixture, Path};

fn selected(root: &Path, path: &str, side: Side) -> Request {
    let page = file_status(root);
    Request {
        path: page.path,
        family: page.family,
        instance: page.instance,
        member_id: page.member_id,
        git_dir: page.git_dir,
        head: page.head,
        branch: page.branch,
        side,
        change: page
            .changes
            .unwrap()
            .into_iter()
            .find(|row| row.path == path)
            .unwrap(),
    }
}

#[test]
fn both_versions_are_literal_and_leave_the_live_index_and_working_copy_intact() {
    let temp = status_fixture();
    let root = temp.path();
    let name = ":(glob)*";
    let path = root.join(name);
    fs::write(&path, "A0\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "Literal path"]);
    fs::write(&path, "A1 staged\n").unwrap();
    fs::write(root.join("route.txt"), "unrelated staged\n").unwrap();
    git(root, &["add", "-A"]);
    fs::write(&path, "A2 working copy\n").unwrap();
    fs::write(root.join("route.txt"), "unrelated working copy\n").unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();

    let staged = inspect(selected(root, name, Side::Staged)).unwrap().patch;
    assert!(staged.contains("-A0\n+A1 staged\n"));
    assert!(!staged.contains("unrelated") && !staged.contains("A2"));
    let working = inspect(selected(root, name, Side::Unstaged)).unwrap().patch;
    assert!(working.contains("-A1 staged\n+A2 working copy\n"));
    assert!(!working.contains("unrelated") && !working.contains("A0"));
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(&path).unwrap(), b"A2 working copy\n");
}

#[test]
fn compare_a_staged_rename_before_later_edits_or_deletion() {
    let temp = status_fixture();
    let root = temp.path();
    let name = "-new\npath";
    git(root, &["mv", "--", "route.txt", name]);
    let rename = inspect(selected(root, name, Side::Staged)).unwrap().patch;
    assert!(rename.contains("rename from route.txt") && rename.contains("rename to "));
    assert!(!rename.contains("after an edit"));
    let edit = inspect(selected(root, name, Side::Unstaged)).unwrap().patch;
    assert!(edit.contains("-before\n+after an edit\n"));

    fs::remove_file(root.join(name)).unwrap();
    let deleted = inspect(selected(root, name, Side::Unstaged)).unwrap().patch;
    assert!(deleted.contains("deleted file mode") && deleted.contains("-before\n"));
}

#[test]
fn mismatched_target_row_side_and_filter_never_return_a_patch() {
    let temp = status_fixture();
    let root = temp.path();
    let query = || selected(root, "route.txt", Side::Unstaged);
    let mut request = query();
    request.member_id.push('0');
    assert!(inspect(request).is_err());
    let mut request = query();
    request.side = Side::Staged;
    assert!(inspect(request).is_err());
    let stale = query();
    git(root, &["add", "route.txt"]);
    assert!(inspect(stale).is_err());
    let request = selected(root, "route.txt", Side::Staged);
    git(root, &["config", "filter.local.clean", "touch filter-ran"]);
    fs::write(root.join(".gitattributes"), "*.txt filter=local\n").unwrap();
    assert!(inspect(request).is_err());
    assert!(!root.join("filter-ran").exists());
}

#[test]
fn untracked_text_is_raw_and_never_follows_links_or_truncates() {
    let temp = status_fixture();
    let root = temp.path();
    let file = root.join("draft note");
    let query = || selected(root, "draft note", Side::Unstaged);
    fs::write(&file, "one\r\ntwo").unwrap();
    let patch = inspect(query()).unwrap().patch;
    assert!(patch.contains("+one\r\n+two\n\\ No newline at end of file"));
    fs::write(&file, b"raw\0data").unwrap();
    assert!(inspect(query()).unwrap().patch.contains("Binary"));
    fs::write(&file, vec![b'x'; 1024 * 1024 + 1]).unwrap();
    assert!(inspect(query()).unwrap_err().to_string().contains("1 MiB"));
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink("route.txt", &file).unwrap();
    assert!(inspect(query()).is_err());
}
