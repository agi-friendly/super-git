use super::*;
use std::fs::{self, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
use tempfile::{tempdir, TempDir};

fn fixture() -> (TempDir, PathBuf, Journal) {
    let tmp = tempdir().unwrap();
    let path = tmp.path().canonicalize().unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    let journal = Journal::open(&path, true).unwrap();
    (tmp, path, journal)
}

#[test]
fn only_explicit_creation_can_initialize_a_profile() {
    let (_tmp, path, journal) = fixture();
    assert!(journal.latest().unwrap().is_none());
    drop(journal);
    assert!(Journal::open(&path, true).is_err());
    assert!(Journal::open(&path, false)
        .unwrap()
        .latest()
        .unwrap()
        .is_none());
    for file in [SEALS, RECORDS] {
        fs::remove_file(path.join(file)).unwrap();
        assert!(Journal::open(&path, false).is_err());
        assert!(!path.join(file).exists());
    }
}

#[test]
fn interrupted_evidence_is_never_truncated_or_treated_as_empty() {
    for name in [RECORDS, SEALS] {
        let (_tmp, path, journal) = fixture();
        let file = path.join(name);
        let before = fs::read(&file).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&file)
            .unwrap()
            .write_all(b"{")
            .unwrap();
        assert!(journal.latest().is_err());
        drop(journal);
        assert!(Journal::open(&path, false).is_err());
        assert_eq!(fs::read(file).unwrap(), [before, b"{".to_vec()].concat());
    }
}

#[test]
fn malformed_record_with_matching_seal_still_blocks_restart() {
    let (_tmp, path, journal) = fixture();
    let row = b"{\"unknown\":{}}\n";
    journal
        .files
        .persist(row, &seal(journal.head, row))
        .unwrap();
    assert!(journal.latest().is_err());
    drop(journal);
    assert!(Journal::open(&path, false).is_err());
}

#[test]
fn replaying_evidence_from_another_profile_is_refused() {
    let (_owner, source, _) = fixture();
    let (_other, path, journal) = fixture();
    let seal = fs::read(source.join(SEALS)).unwrap();
    fs::write(path.join(SEALS), seal).unwrap();
    assert!(journal.latest().is_err());
    drop(journal);
    assert!(Journal::open(&path, false).is_err());
}

#[test]
fn a_moved_or_unprotected_profile_cannot_publish() {
    let (_tmp, path, journal) = fixture();
    fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
    assert!(journal.latest().is_err());
    assert!(Journal::open(&path, false).is_err());
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    let nested = path.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::set_permissions(&nested, Permissions::from_mode(0o700)).unwrap();
    for name in [RECORDS, SEALS] {
        fs::rename(path.join(name), nested.join(name)).unwrap();
    }
    assert!(journal.latest().is_err());
    assert!(Journal::open(&nested, false).is_err());
}

#[test]
fn same_bytes_in_a_replacement_file_do_not_inherit_evidence() {
    let (_tmp, path, journal) = fixture();
    let file = path.join(RECORDS);
    let old = path.join("old");
    fs::rename(&file, &old).unwrap();
    fs::copy(old, file).unwrap();
    assert!(journal.latest().is_err());
    drop(journal);
    assert!(Journal::open(&path, false).is_err());
}

#[test]
fn directory_or_record_aliases_and_nonprivate_permissions_are_refused() {
    let (_tmp, path, journal) = fixture();
    let file = path.join(RECORDS);
    let alias = path.join("alias");
    fs::hard_link(&file, &alias).unwrap();
    assert!(journal.latest().is_err());
    assert!(Journal::open(&path, false).is_err());
    fs::remove_file(&alias).unwrap();
    fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
    assert!(journal.latest().is_err());
    fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
    fs::rename(&file, &alias).unwrap();
    symlink(&alias, &file).unwrap();
    assert!(journal.latest().is_err());
    assert!(Journal::open(&path, false).is_err());
    let folder_alias = path.join("profile");
    symlink(&path, &folder_alias).unwrap();
    assert!(Journal::open(&folder_alias, false).is_err());
}
