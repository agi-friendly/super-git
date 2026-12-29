use super::*;
use sha2::{Digest, Sha256};

fn selection(repo: &Path, picks: &[&str], path: &str) -> (Request, [u8; 32], usize) {
    let input = Request {
        selected: grants(repo, 0, picks),
    };
    let report = inspect_log(input.clone(), || false).unwrap();
    let index = report
        .rows
        .iter()
        .position(|r| r.token == encode(path.as_bytes()))
        .unwrap();
    let digest = Sha256::digest(serde_json::to_vec(&report).unwrap()).into();
    (input, digest, index)
}

fn view(repo: &Path, picks: &[&str], path: &str) -> diff::View {
    let (input, digest, index) = selection(repo, picks, path);
    diff::read_log_row(input, digest, index, || false).unwrap()
}

#[test]
fn log_exact_chain_including_root_and_reverted_edit_matches_git() {
    let dir = setup();
    let repo = dir.path();
    let path = "별빛 guide.txt";
    fs::write(repo.join(path), b"first\n").unwrap();
    let root = commit(repo, "first");
    fs::write(repo.join(path), b"second\n").unwrap();
    let second = commit(repo, "second");
    fs::write(repo.join(path), b"first\n").unwrap();
    let revert = commit(repo, "revert second");
    let saved_index = fs::read(repo.join(".git/index")).unwrap();
    fs::write(repo.join(path), b"uncommitted\n").unwrap();

    let diff::View::Accumulated {
        selected,
        base,
        revision,
        no_net_changes,
        text,
        ..
    } = view(repo, &[&second, &root], path)
    else {
        panic!()
    };
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].commit, root);
    assert_eq!(revision, second);
    assert!(base.is_none() && !no_net_changes);
    let oracle = output(
        repo,
        &[
            "diff",
            "--no-renames",
            "--full-index",
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
            &second,
            "--",
            path,
        ],
        None,
    );
    assert_eq!(text.unwrap().as_bytes(), oracle);
    let diff::View::Accumulated {
        no_net_changes,
        text,
        selected,
        ..
    } = view(repo, &[&revert, &second], path)
    else {
        panic!()
    };
    assert_eq!(selected.len(), 2);
    assert!(no_net_changes && text.is_none());
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), saved_index);
    assert_eq!(fs::read(repo.join(path)).unwrap(), b"uncommitted\n");
}

#[test]
fn log_merge_even_adjacent_to_first_parent_and_gaps_never_accumulate() {
    let dir = setup();
    let repo = dir.path();
    fs::write(repo.join("base"), b"base\n").unwrap();
    let root = commit(repo, "root");
    git(repo, &["checkout", "-qb", "other"]);
    fs::write(repo.join("file"), b"feature\n").unwrap();
    commit(repo, "feature");
    git(repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("base"), b"new\n").unwrap();
    let main = commit(repo, "main");
    git(repo, &["merge", "-q", "--no-ff", "other", "-m", "merge"]);
    let merge = git(repo, &["rev-parse", "HEAD"]);
    let diff::View::Separate { reason, edges, .. } = view(repo, &[&merge, &main], "file") else {
        panic!()
    };
    assert_eq!(
        reason,
        "A merge is selected. Each comparison uses parent 1."
    );
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].commit.parent.as_deref(), Some(main.as_str()));
    let oracle = output(
        repo,
        &[
            "diff",
            "--no-renames",
            "--full-index",
            &main,
            &merge,
            "--",
            "file",
        ],
        None,
    );
    assert_eq!(edges[0].text.as_ref().unwrap().as_bytes(), oracle);
    fs::write(repo.join("base"), b"last\n").unwrap();
    let last = commit(repo, "after merge");
    let diff::View::Separate { reason, edges, .. } = view(repo, &[&root, &last], "base") else {
        panic!()
    };
    assert_eq!(
        reason,
        "Selected commits are not one contiguous first-parent chain."
    );
    assert_eq!(edges.len(), 2);
    assert!(edges[0].commit.parent.is_none());
    assert_eq!(edges[1].commit.parent.as_deref(), Some(merge.as_str()));
    assert!(edges[1].text.as_ref().unwrap().contains("-new\n+last"));
}

#[test]
fn log_moves_and_reused_names_stay_on_their_selected_edges() {
    let dir = setup();
    let repo = dir.path();
    fs::write(repo.join("first"), b"content\n").unwrap();
    let first = commit(repo, "first");
    fs::rename(repo.join("first"), repo.join("next")).unwrap();
    let moved = commit(repo, "move");
    for name in ["first", "next"] {
        let diff::View::Separate { reason, edges, .. } = view(repo, &[&moved, &first], name) else {
            panic!()
        };
        assert_eq!(
            reason,
            "Path history is ambiguous. Showing individual selected comparisons."
        );
        assert!(edges.iter().all(|e| e.counterpart.is_none()));
        assert!(edges
            .iter()
            .all(|e| !e.text.as_ref().unwrap().contains("rename from")));
    }
    fs::remove_file(repo.join("next")).unwrap();
    let deleted = commit(repo, "delete");
    fs::write(repo.join("next"), b"unrelated\n").unwrap();
    let created = commit(repo, "recreate");
    assert!(matches!(
        view(repo, &[&created, &deleted], "next"),
        diff::View::Separate { .. }
    ));
}

#[test]
fn log_row_refuses_stale_digest_reorder_and_changed_snapshot() {
    let dir = setup();
    let repo = dir.path();
    fs::write(repo.join("a"), b"first\n").unwrap();
    let first = commit(repo, "first");
    fs::write(repo.join("a"), b"second\n").unwrap();
    let second = commit(repo, "second");
    let (input, digest, row) = selection(repo, &[&first, &second], "a");
    let mut wrong = digest;
    wrong[5] ^= 8;
    assert!(diff::read_log_row(input.clone(), wrong, row, || false).is_err());
    assert!(diff::read_log_row(input.clone(), digest, usize::MAX, || false).is_err());
    assert!(diff::read_log_row(input.clone(), digest, row, || true).is_err());
    let mut shuffled = input.clone();
    shuffled.selected.reverse();
    assert!(diff::read_log_row(shuffled, digest, row, || false).is_err());
    fs::write(repo.join("a"), b"third\n").unwrap();
    commit(repo, "third");
    assert!(diff::read_log_row(input, digest, row, || false).is_err());
}

#[test]
fn log_literal_path_cannot_expand_into_a_directory() {
    let dir = setup();
    let repo = dir.path();
    fs::write(repo.join("entry"), b"old\n").unwrap();
    let first = commit(repo, "file");
    fs::remove_file(repo.join("entry")).unwrap();
    fs::create_dir(repo.join("entry")).unwrap();
    fs::write(repo.join("entry/child"), b"new\n").unwrap();
    let last = commit(repo, "folder");
    for name in ["entry", "entry/child"] {
        let (input, digest, index) = selection(repo, &[&last, &first], name);
        assert!(diff::read_log_row(input, digest, index, || false).is_err());
    }
}

#[test]
fn log_added_then_removed_has_no_net_change() {
    let dir = setup();
    let repo = dir.path();
    fs::write(repo.join("existing"), b"base\n").unwrap();
    commit(repo, "base");
    fs::write(repo.join("added"), b"brief\n").unwrap();
    let added = commit(repo, "add");
    fs::remove_file(repo.join("added")).unwrap();
    let reverted = commit(repo, "revert");
    assert!(matches!(
        view(repo, &[&reverted, &added], "added"),
        diff::View::Accumulated {
            no_net_changes: true,
            text: None,
            ..
        }
    ));
}
