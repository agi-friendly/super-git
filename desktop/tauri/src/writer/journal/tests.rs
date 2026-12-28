use super::*;
use crate::reader::Checkout;
use crate::writer::{Kind, Proof};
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

fn intent(root: &Path) -> Intent {
    let path = root.join("Garden");
    Intent {
        id: Uuid::new_v4().to_string(),
        action: Kind::Stage,
        checkout: Checkout {
            git_dir: path.join(".git"),
            path,
            family: "family".into(),
            instance: "instance".into(),
            member_id: "member".into(),
            identity: "identity".into(),
            name: "Garden".into(),
            branch: "main".into(),
            main: true,
            scope: None,
        },
        head: "a".repeat(40),
        plan: "plan".into(),
        paths: vec!["map.txt".into()],
        index: "b".repeat(64),
    }
}

fn finish(journal: &mut Journal, intent: &Intent, proof: Proof) {
    let result = ResultRecord {
        id: intent.id.clone(),
        proof,
    };
    journal.finish(&intent.id, &result).unwrap();
}

#[test]
fn only_the_first_page_can_be_empty_and_queries_are_bounded() {
    let (_tmp, _, journal) = fixture();
    let (total, page, head) = journal.page(0, 50).unwrap();
    assert_eq!(total, 0);
    assert!(page.is_empty());
    assert!(journal.recorded(1, head).is_err());
    for (offset, limit) in [(1, 1), (0, 0), (0, 51), (usize::MAX, 1), (0, usize::MAX)] {
        assert!(journal.page(offset, limit).is_err());
    }
}

#[test]
fn pages_count_attempts_newest_first_including_a_pending_tail_after_restart() {
    let (_tmp, path, mut journal) = fixture();
    let first = intent(&path);
    journal.begin(&first).unwrap();
    finish(&mut journal, &first, Proof::NotApplied);
    let second = intent(&path);
    journal.begin(&second).unwrap();
    let staged = Proof::Staged {
        index: "c".repeat(64),
    };
    finish(&mut journal, &second, staged.clone());
    let pending = intent(&path);
    journal.begin(&pending).unwrap();
    drop(journal);

    let evidence = || [RECORDS, SEALS].map(|file| fs::read(path.join(file)).unwrap());
    let before = evidence();
    let journal = Journal::open(&path, false).unwrap();
    let (total, page, head) = journal.page(0, 2).unwrap();
    assert_eq!((total, page.len()), (3, 2));
    assert!(page[0].intent == pending && page[0].outcome.is_none());
    assert!(page[1].intent == second && page[1].outcome.as_ref().unwrap().proof == staged);
    let (total, page, older_head) = journal.page(2, 2).unwrap();
    assert_eq!((total, page.len(), older_head), (3, 1, head));
    assert!(page[0].intent == first);
    assert!(page[0].outcome.as_ref().unwrap().proof == Proof::NotApplied);
    assert!(journal.page(3, 1).is_err());
    assert!(journal.recorded(0, head).is_err());
    assert!(journal.recorded(4, head).is_err());
    assert!(journal.recorded(1, head).unwrap().intent == first);
    assert!(journal.recorded(2, head).unwrap().intent == second);
    assert!(journal.recorded(3, head).unwrap().outcome.is_none());
    assert!(journal.latest().unwrap().unwrap().intent == pending);
    assert!(journal.verified().unwrap().selected.is_empty());
    assert_eq!(evidence(), before);
}

#[test]
fn a_record_ticket_expires_on_finish_or_append_even_for_older_rows() {
    let (_tmp, path, mut journal) = fixture();
    let first = intent(&path);
    journal.begin(&first).unwrap();
    let (_, _, pending) = journal.page(0, 1).unwrap();
    finish(&mut journal, &first, Proof::NotApplied);
    assert!(journal.recorded(1, pending).is_err());
    let (_, rows, completed) = journal.page(0, 1).unwrap();
    assert!(rows[0].outcome.is_some());
    journal.begin(&intent(&path)).unwrap();
    assert!(journal.recorded(1, completed).is_err());
    let (_, _, current) = journal.page(0, 1).unwrap();
    assert!(journal.recorded(1, current).unwrap().intent == first);
}

#[test]
fn damage_outside_the_requested_page_blocks_both_lookups() {
    let (_tmp, path, mut journal) = fixture();
    let first = intent(&path);
    journal.begin(&first).unwrap();
    finish(&mut journal, &first, Proof::NotApplied);
    journal.begin(&intent(&path)).unwrap();
    let (_, _, head) = journal.page(0, 1).unwrap();
    let mut proofs = fs::read(path.join(SEALS)).unwrap();
    proofs[32] ^= 1;
    fs::write(path.join(SEALS), proofs).unwrap();
    assert!(journal.page(0, 1).is_err());
    assert!(journal.recorded(2, head).is_err());
}

#[test]
fn a_sealed_but_mismatched_finish_blocks_earlier_rows() {
    let (_tmp, path, mut journal) = fixture();
    let first = intent(&path);
    journal.begin(&first).unwrap();
    finish(&mut journal, &first, Proof::NotApplied);
    journal.begin(&intent(&path)).unwrap();
    let wrong = Record::Finish(ResultRecord {
        id: first.id,
        proof: Proof::NotApplied,
    });
    let mut bytes = serde_json::to_vec(&wrong).unwrap();
    bytes.push(b'\n');
    journal.head = seal(journal.head, &bytes);
    journal.files.persist(&bytes, &journal.head).unwrap();
    assert!(journal.page(1, 1).is_err());
    assert!(journal.recorded(1, journal.head).is_err());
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
