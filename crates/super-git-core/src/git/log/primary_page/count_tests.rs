use super::super::catalog::inspect_primary;
use super::tests::{fixture, fixture_git, take_calls, STORE};
use super::*;

fn with_opaque_sibling(root: &Path) -> Primary {
    // Finish all fixture Git operations before introducing records that
    // must never become a source of paths or revision expressions.
    let slot = root.join(".git/worktrees/sample");
    fs::create_dir_all(&slot).unwrap();
    for name in ["HEAD", "gitdir", "commondir"] {
        fs::write(slot.join(name), b"opaque\0never resolved").unwrap();
    }
    inspect_primary(root).unwrap()
}

#[test]
fn only_one_canonical_bounded_count_is_accepted() {
    assert_eq!(parse_count(b"1\n").unwrap(), 1);
    assert_eq!(parse_count(b"200000\n").unwrap(), MAX_OBJECTS);
    for invalid in [
        "", "1", "1\r\n", "1\n2\n", "01\n", "+1\n", "0\n", " 1\n", "1 \n", "200001\n",
    ] {
        assert!(parse_count(invalid.as_bytes()).is_err());
    }
}

#[test]
fn count_does_not_authorize_a_changed_grant_or_an_unverified_store() {
    let (_tmp, root, _) = fixture(1);
    let grant = with_opaque_sibling(&root);
    drop(take_calls());
    assert_eq!(count(&grant).unwrap(), 1);
    assert_eq!(take_calls(), ["cat-file", "fsck", "rev-list"]);
    STORE.with_borrow_mut(|last| assert!(!last.take().unwrap().exists()));
    let page = read(&grant, 0, false).unwrap();
    assert_eq!(page.commits.len(), 1);
    assert_eq!(page.commits[0].sha, grant.head);
    assert!(page.next.is_none());
    drop(take_calls());

    fs::write(grant.git_dir.join("worktrees/sample/locked"), b"").unwrap();
    assert!(count(&grant).is_err());
    assert!(take_calls().is_empty());
    let current = inspect_primary(&root).unwrap();
    assert_eq!(current.head, grant.head);
    assert_ne!(current.proof, grant.proof);

    // The tip itself is still valid. A damaged, unrelated object must
    // prevent a count, even though a direct rev-list could ignore it.
    let bucket = current.git_dir.join("objects/ff");
    fs::create_dir_all(&bucket).unwrap();
    fs::write(bucket.join("f".repeat(38)), b"not a loose object").unwrap();
    assert!(count(&current).is_err());
    let calls = take_calls();
    assert_eq!(calls.first().map(String::as_str), Some("cat-file"));
    assert!(!calls.iter().any(|verb| verb == "rev-list"));
    STORE.with_borrow_mut(|last| assert!(!last.take().unwrap().exists()));
}

#[test]
fn separate_packs_and_partial_last_page_preserve_the_true_boundary() {
    let (_tmp, root, head) = fixture(10_001);
    // Model a freshly written pack while another pack still holds HEAD.
    // Counting objects instead of reachable commits would give a wrong size.
    fixture_git(
        &root,
        &["pack-objects", "--quiet", ".git/objects/pack/pack"],
        Some(format!("{head}\n").into_bytes()),
    );
    let packs = fs::read_dir(root.join(".git/objects/pack"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pack"))
        .count();
    assert!(packs >= 2);
    let tail = fixture_git(&root, &["rev-list", "--skip=9900", "HEAD", "--"], None);
    let grant = with_opaque_sibling(&root);
    assert_eq!(count(&grant).unwrap(), 10_001);
    assert!(
        matches!(build_index(&grant), Err(crate::SuperGitError::Io(e)) if e.to_string() == LIMIT)
    );
    let page = read(&grant, 9900, false).unwrap();
    let final_row = read(&grant, 10_000, false).unwrap();
    let jump = read(&grant, 0, true).unwrap();
    assert_eq!(
        (jump.offset, jump.total, jump.commits.len()),
        (10_000, Some(10_001), 1)
    );
    assert_eq!(final_row.commits.len(), 1);
    assert!(final_row.commits[0].parents.is_empty());
    assert_eq!(final_row.commits[0].sha, jump.commits[0].sha);
    assert_eq!(page.next, Some(10_000));
    assert_eq!(page.next_sha.as_ref(), Some(&final_row.commits[0].sha));
    assert_eq!(
        page.next_parents.as_ref(),
        Some(&final_row.commits[0].parents)
    );
    assert!(page
        .commits
        .iter()
        .chain(&final_row.commits)
        .map(|row| row.sha.as_str())
        .eq(tail.lines()));
    assert!(jump.next.is_none() && jump.next_sha.is_none() && jump.next_parents.is_none());
    assert!(read(&grant, 10_100, false).is_err());
}

#[test]
fn oversized_raw_or_escaped_metadata_cannot_be_opened_as_a_longer_history() {
    // Each subject fits one record. Quotes make JSON exceed the limit
    // even though the original log stream fits comfortably in memory.
    for (subject, escaped) in [("x".repeat(240_000), false), ("\"".repeat(120_000), true)] {
        let (_tmp, root, head) = fixture(1);
        let mut input = Vec::new();
        for i in 1..=18 {
            writeln!(input, "commit refs/heads/main").unwrap();
            writeln!(
                input,
                "committer Test <test@example.invalid> {} +0000",
                1_700_000_000 + i
            )
            .unwrap();
            writeln!(input, "data {}\n{subject}", subject.len()).unwrap();
            if i == 1 {
                writeln!(input, "from {head}").unwrap();
            }
            writeln!(input).unwrap();
        }
        writeln!(input, "done").unwrap();
        fixture_git(&root, &["fast-import", "--quiet", "--done"], Some(input));
        let grant = with_opaque_sibling(&root);
        assert_eq!(count(&grant).unwrap(), 19);
        let page = read(&grant, 0, false);
        let seed = build_index(&grant);
        assert!(page.is_err() && seed.is_err());
        if escaped {
            assert!(matches!(page, Err(crate::SuperGitError::Io(e)) if e.to_string() == LIMIT));
            assert!(matches!(seed, Err(crate::SuperGitError::Io(e)) if e.to_string() == LIMIT));
        }
    }
}
