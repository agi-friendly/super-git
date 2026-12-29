use super::super::catalog::{inspect_primary, Primary};
use super::tests::{fixture, fixture_git, take_calls};
use super::*;

fn source(count: usize, packed: bool) -> (tempfile::TempDir, Primary) {
    let (sandbox, root, head) = fixture(count);
    if packed {
        fixture_git(&root, &["repack", "-adq"], None);
        fixture_git(&root, &["pack-refs", "--all", "--prune"], None);
    }
    // Finish fixture Git calls before adding deliberately opaque sibling data.
    let slot = root.join(".git/worktrees/sample");
    fs::create_dir_all(&slot).unwrap();
    for name in ["HEAD", "gitdir", "commondir"] {
        fs::write(slot.join(name), b"opaque\0never resolved").unwrap();
    }
    let grant = inspect_primary(&root).unwrap();
    assert_eq!(grant.head, head);
    (sandbox, grant)
}

fn loose_tip(grant: &Primary) -> PathBuf {
    grant
        .git_dir
        .join("objects")
        .join(&grant.head[..2])
        .join(&grant.head[2..])
}

#[test]
fn equal_tip_cannot_transfer_rows_between_repositories_or_replacements() {
    let (_home, grant) = source(101, false);
    let (_peer, other) = source(101, false);
    assert_eq!(grant.head, other.head);
    assert!(build_index(&grant).unwrap().bind(&other).is_err());
    let index = build_index(&grant).unwrap().bind(&grant).unwrap();
    drop(take_calls());
    assert!(index.page(&other, 0, false).is_err());
    let mut alias = grant.clone();
    alias.path.push(".");
    assert!(index.page(&alias, 0, false).is_err());
    for (offset, oldest) in [(1, false), (100, true), (200, false), (usize::MAX, false)] {
        assert!(index.page(&grant, offset, oldest).is_err());
    }
    let first = index.page(&grant, 0, false).unwrap();
    let last = index.page(&grant, 0, true).unwrap();
    assert_eq!(first.next, Some(last.offset));
    assert_eq!(first.next_sha.as_ref(), Some(&last.commits[0].sha));
    assert_eq!(first.next_parents.as_ref(), Some(&last.commits[0].parents));

    fs::rename(&grant.path, grant.path.with_file_name("previous")).unwrap();
    fs::rename(&other.path, &grant.path).unwrap();
    let replaced = inspect_primary(&grant.path).unwrap();
    assert_eq!(replaced.family, grant.family);
    assert_ne!(replaced.instance, grant.instance);
    assert!(index.page(&grant, 100, false).is_err());
    assert!(index.page(&replaced, 100, false).is_err());
    assert!(take_calls().is_empty());
}

#[test]
fn branch_ref_and_config_drift_require_reopening_even_when_tips_are_identical() {
    let (_home, mut grant) = source(2, false);
    let alias = format!("{}\n", grant.head);
    for (file, bytes) in [
        ("refs/heads/alias", alias.as_str()),
        ("HEAD", "ref: refs/heads/alias\n"),
        ("config", "[core]\nrepositoryformatversion=0\nbare=false\n"),
    ] {
        let index = build_index(&grant).unwrap().bind(&grant).unwrap();
        drop(take_calls());
        fs::write(grant.git_dir.join(file), bytes).unwrap();
        let fresh = inspect_primary(&grant.path).unwrap();
        assert_eq!(grant.head, fresh.head);
        assert_eq!(grant.refs, fresh.refs);
        assert_ne!(grant.proof, fresh.proof);
        assert!(index.page(&grant, 0, false).is_err(), "{file}");
        assert!(index.page(&fresh, 0, false).is_err(), "{file}");
        assert!(take_calls().is_empty());
        grant = fresh;
    }
}

#[test]
fn source_change_after_first_observation_blocks_publication() {
    let (_home, grant) = source(2, false);
    let index = build_index(&grant).unwrap().bind(&grant).unwrap();
    drop(take_calls());
    let tip = loose_tip(&grant);
    let bytes = fs::read(&tip).unwrap();
    let mut observations = 0;
    let result = index.with_proofs(&grant, 0, false, || {
        let proof = observe(&grant)?;
        observations += 1;
        if observations == 1 {
            // Keep the bytes, name, length and mtime. Only an actual second
            // source observation can catch this same-tip replacement.
            let replacement = grant.path.join("replacement");
            fs::write(&replacement, &bytes)?;
            File::open(&replacement)?.set_modified(tip.metadata()?.modified()?)?;
            fs::rename(replacement, &tip)?;
        }
        Ok(proof)
    });
    assert_eq!(observations, 2);
    assert!(result.is_err());
    assert_eq!(fs::read(tip).unwrap(), bytes);
    assert_eq!(inspect_primary(&grant.path).unwrap(), grant);
    assert!(index.page(&grant, 0, false).is_err());
    assert!(take_calls().is_empty());
}

#[test]
fn changed_pack_or_metadata_never_falls_back_to_the_indexed_rows() {
    let (_home, grant) = source(3, true);
    let pack = fs::read_dir(grant.git_dir.join("objects/pack"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "pack"))
        .unwrap();
    let index = build_index(&grant).unwrap().bind(&grant).unwrap();
    drop(take_calls());
    File::open(&pack)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert!(index.page(&grant, 0, true).is_err());
    assert!(take_calls().is_empty());

    let reopened = build_index(&grant).unwrap().bind(&grant).unwrap();
    drop(take_calls());
    let mut bytes = fs::read(&pack).unwrap();
    bytes[0] ^= 1;
    let damaged = grant.path.join("damaged.pack");
    fs::write(&damaged, bytes).unwrap();
    fs::rename(damaged, pack).unwrap();
    assert_eq!(inspect_primary(&grant.path).unwrap(), grant);
    assert!(reopened.page(&grant, 0, false).is_err());
    assert!(take_calls().is_empty());
    assert!(build_index(&grant).is_err());
    assert!(!take_calls().iter().any(|verb| verb == "log"));
}

#[test]
fn new_pack_and_oversized_store_block_existing_rows_even_with_unchanged_refs() {
    let (_home, grant) = source(3, false);
    let (_packed, packed) = source(3, true);
    assert_eq!(grant.head, packed.head);
    let index = build_index(&grant).unwrap().bind(&grant).unwrap();
    drop(take_calls());
    // Model repack publication before loose duplicates are pruned.
    let objects = grant.git_dir.join("objects");
    for entry in fs::read_dir(packed.git_dir.join("objects/pack")).unwrap() {
        let entry = entry.unwrap();
        fs::rename(entry.path(), objects.join("pack").join(entry.file_name())).unwrap();
    }
    assert_eq!(inspect_primary(&grant.path).unwrap(), grant);
    assert!(index.page(&grant, 0, false).is_err());
    assert!(take_calls().is_empty());

    let reopened = build_index(&grant).unwrap().bind(&grant).unwrap();
    drop(take_calls());
    let bucket = objects.join("ff");
    fs::create_dir_all(&bucket).unwrap();
    let oversized = File::create_new(bucket.join("f".repeat(38))).unwrap();
    oversized.set_len(MAX_STORED + 1).unwrap();
    assert!(reopened.page(&grant, 0, false).is_err());
    assert!(build_index(&grant).is_err());
    assert!(take_calls().is_empty());
}
