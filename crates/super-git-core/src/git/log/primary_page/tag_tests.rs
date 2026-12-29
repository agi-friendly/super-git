use super::super::catalog::inspect_primary;
use super::tests::{fixture, fixture_git, take_calls};
use super::*;

fn annotation(root: &Path, target: &str, kind: &str) -> String {
    let bytes = format!(
        "object {target}\ntype {kind}\ntag nested\ntagger Test <test@example.invalid> 1700000002 +0000\n\nrelease\n"
    );
    fixture_git(root, &["mktag"], Some(bytes.into_bytes()))
}

fn tip(id: &str, packed: bool, peeled: Option<&str>) -> TagTip {
    TagTip {
        oid: id.into(),
        packed,
        peeled: peeled.map(String::from),
    }
}

#[test]
fn packed_nested_and_loose_tags_are_verified_without_changing_the_walk() {
    let (_tmp, root, head) = fixture(101);
    let parent = fixture_git(&root, &["rev-parse", "HEAD^"], None);
    let tag = annotation(&root, &parent, "commit");
    let nested = annotation(&root, &tag, "tag");
    for (name, id) in [
        ("refs/tags/nested", &nested),
        ("refs/tags/light", &head),
        ("refs/remotes/origin/main", &parent),
    ] {
        fixture_git(&root, &["update-ref", name, id], None);
    }
    fixture_git(&root, &["pack-refs", "--all", "--prune"], None);
    fixture_git(&root, &["repack", "-adq"], None);
    fixture_git(&root, &["update-ref", "refs/tags/local", &tag], None);
    let peeled = fixture_git(&root, &["rev-parse", "refs/tags/nested^{}"], None);
    assert_eq!(peeled, parent);
    let expected = fixture_git(&root, &["rev-list", "--topo-order", "HEAD", "--"], None);
    let slot = root.join(".git/worktrees/example");
    fs::create_dir_all(&slot).unwrap();
    for marker in ["HEAD", "commondir", "gitdir"] {
        fs::write(slot.join(marker), b"opaque\0never resolved").unwrap();
    }
    let grant = inspect_primary(&root).unwrap();
    assert_eq!(grant.tags.len(), 3);
    assert!(grant.tags.contains(&tip(&nested, true, Some(&peeled))));
    assert!(grant.tags.contains(&tip(&head, true, None)));
    assert!(grant.tags.contains(&tip(&tag, false, None)));
    drop(take_calls());
    let index = build_index(&grant).unwrap().bind(&grant).unwrap();
    assert_eq!(take_calls(), ["cat-file", "fsck", "cat-file", "log"]);
    let first = index.page(&grant, 0, false).unwrap();
    let last = index.page(&grant, 0, true).unwrap();
    assert!(take_calls().is_empty());
    assert!(first
        .commits
        .iter()
        .chain(&last.commits)
        .map(|row| row.sha.as_str())
        .eq(expected.lines()));
    assert_eq!(
        read(&grant, 100, false).unwrap().commits[0].sha,
        last.commits[0].sha
    );
    drop(take_calls());
    fs::write(root.join(".git/refs/tags/local"), format!("{head}\n")).unwrap();
    assert!(index.page(&grant, 0, false).is_err());
    assert!(take_calls().is_empty());
}

#[test]
fn wrong_missing_or_unexpected_peels_and_non_commit_targets_block_publication() {
    let (_tmp, root, head) = fixture(2);
    let parent = fixture_git(&root, &["rev-parse", "HEAD^"], None);
    let tree = fixture_git(&root, &["rev-parse", "HEAD^{tree}"], None);
    let tag = annotation(&root, &parent, "commit");
    let tree_tag = annotation(&root, &tree, "tree");
    let rejected = |invalid| {
        drop(take_calls());
        assert!(read_objects(&root, &head, &[], &[invalid], 0, false).is_err());
        assert!(!take_calls().iter().any(|verb| verb == "log"));
    };
    for invalid in [
        tip(&tag, true, Some(&head)),
        tip(&tag, true, None),
        tip(&head, true, Some(&head)),
        tip(&tag, false, Some(&parent)),
        tip(&tree, false, None),
        tip(&tree_tag, true, Some(&tree)),
        tip(&tree_tag, false, None),
        tip(&"f".repeat(40), true, None),
    ] {
        rejected(invalid);
    }
    // A tag object is never a valid branch tip, even if it peels to HEAD's parent.
    assert!(read_objects(&root, &head, &[tag], &[], 0, false).is_err());
    let missing = "f".repeat(40);
    let bytes = format!(
        "object {missing}\ntype commit\ntag broken\ntagger Test <test@example.invalid> 1700000002 +0000\n\nmissing\n"
    );
    let broken = fixture_git(
        &root,
        &["hash-object", "-w", "-t", "tag", "--stdin", "--literally"],
        Some(bytes.into_bytes()),
    );
    rejected(tip(&broken, false, None));
}

#[test]
fn combined_tip_cap_and_literal_oid_validation_precede_git() {
    let (_tmp, root, head) = fixture(1);
    let refs = vec![head.clone(); 511];
    let tag = tip(&head, true, None);
    read_objects(&root, &head, &refs, std::slice::from_ref(&tag), 0, false).unwrap();
    drop(take_calls());
    assert!(read_objects(&root, &head, &refs, &[tag.clone(), tag], 0, false).is_err());
    for invalid in [
        "HEAD",
        "--all",
        &format!("{head}^{{}}"),
        &format!("{head}\n{head}"),
    ] {
        for bad in [tip(invalid, true, None), tip(&head, true, Some(invalid))] {
            assert!(read_objects(&root, &head, &[], &[bad], 0, false).is_err());
        }
    }
    assert!(take_calls().is_empty());
}
