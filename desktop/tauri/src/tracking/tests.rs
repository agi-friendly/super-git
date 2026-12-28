use super::*;
use std::fs;
use super_git_core::git::log::catalog;

fn fixture() -> (tempfile::TempDir, Checkout, Checkout) {
    // An unborn family needs no index or object writes. The catalog still
    // uses real Git to verify the layout and its worktree listing.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let main = root.join("examples/main");
    let common = main.join(".git");
    for folder in ["objects", "refs/heads"] {
        fs::create_dir_all(common.join(folder)).unwrap();
    }
    fs::write(
        common.join("config"),
        "[core]\n repositoryformatversion = 0\n bare = false\n",
    )
    .unwrap();
    fs::write(common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    add_slot(&common, &root.join("examples/other"), "side", true);
    // Build the native baseline from isolated exact path queries without
    // using a caller's Git environment or opening another worktree's log.
    let entry = |path: &Path| {
        let row = catalog::discover(&root, path)
            .unwrap()
            .entries
            .pop()
            .unwrap();
        Checkout {
            path: row.path,
            git_dir: row.git_dir,
            member_id: row.member_id,
            family: row.family,
            instance: row.instance,
            name: row.name,
            branch: row.branch,
            main: row.main,
            identity: "a".repeat(64),
            scope: None,
        }
    };
    let anchor = entry(&main);
    let other = entry(&root.join("examples/other"));
    (temp, anchor, other)
}

fn add_slot(common: &Path, path: &Path, slot: &str, live: bool) {
    let admin = common.join("worktrees").join(slot);
    fs::create_dir_all(&admin).unwrap();
    fs::write(
        admin.join("gitdir"),
        format!("{}\n", path.join(".git").display()),
    )
    .unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    fs::write(admin.join("HEAD"), format!("ref: refs/heads/{slot}\n")).unwrap();
    if live {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    }
}

fn preview(anchor: &Checkout, other: &Checkout) -> Request {
    Request::Preview {
        registered: vec![anchor.clone(), other.clone()],
    }
}

fn confirm(report: &Report) -> Request {
    Request::Confirm {
        parents: report.parents.clone(),
        proof: report.proof.clone(),
    }
}

#[test]
fn only_registered_parents_are_eligible_and_exclusions_are_opaque() {
    let (_temp, main, other) = fixture();
    let root = main.path.parent().unwrap();
    add_slot(
        &main.git_dir,
        &root.join("nested/outside"),
        "external",
        false,
    );
    let report = inspect(&main, preview(&main, &other), Some(root)).unwrap();
    assert_eq!(report.excluded, 1);
    assert_eq!(report.parents.paths(), vec![root]);
    assert_eq!(report.entries.len(), 2);
    assert!(!serde_json::to_string(&report).unwrap().contains("outside"));
    assert_eq!(
        inspect(&main, confirm(&report), Some(root)).unwrap(),
        report
    );
    assert!(inspect(&other, preview(&main, &other), None).is_err());
    assert!(inspect(&main, preview(&main, &other), Some(&other.path)).is_err());
    let mut forged = report.parents.clone();
    forged.parents[0].path = root.parent().unwrap().to_owned();
    assert!(inspect(&main, Request::Refresh { parents: forged }, None).is_err());
    fs::write(
        main.git_dir.join("worktrees/external/gitdir"),
        format!("{}\n", root.join("nested/replaced/.git").display()),
    )
    .unwrap();
    assert!(inspect(&main, confirm(&report), Some(root)).is_err());
}

#[test]
fn recheck_and_distinguish_new_replaced_and_vanished_members() {
    let (_temp, main, other) = fixture();
    let root = main.path.parent().unwrap();
    let report = inspect(&main, preview(&main, &other), None).unwrap();
    let grant = inspect(&main, confirm(&report), None).unwrap().parents;
    let refresh = || {
        inspect(
            &main,
            Request::Refresh {
                parents: grant.clone(),
            },
            None,
        )
        .unwrap()
        .entries
    };
    add_slot(&main.git_dir, &root.join("third"), "third", true);
    fs::write(main.git_dir.join("worktrees/third/locked"), "busy\n").unwrap();
    assert!(inspect(&main, confirm(&report), None).is_err());
    assert!(refresh()
        .iter()
        .any(|row| row.status == "new" && row.locked));
    let saved = root.join("saved");
    fs::rename(&other.path, &saved).unwrap();
    fs::create_dir(&other.path).unwrap();
    fs::copy(saved.join(".git"), other.path.join(".git")).unwrap();
    assert!(refresh()
        .iter()
        .any(|row| row.path == other.path && row.status == "changed" && !row.available));
    fs::rename(&other.git_dir, main.git_dir.join("retired")).unwrap();
    assert!(refresh()
        .iter()
        .any(|row| row.path == other.path && row.status == "missing" && !row.available));
}

#[test]
fn refuse_replaced_anchor_and_individual_discovery_grants() {
    let (_temp, main, mut other) = fixture();
    let report = inspect(&main, preview(&main, &other), None).unwrap();
    other.scope = Some(crate::reader::Scope {
        root: main.path.parent().unwrap().into(),
        proof: String::new(),
    });
    assert!(inspect(&main, preview(&main, &other), None).is_err());
    let saved = main.path.with_file_name("previous");
    fs::rename(&main.path, &saved).unwrap();
    fs::create_dir(&main.path).unwrap();
    fs::rename(saved.join(".git"), &main.git_dir).unwrap();
    assert!(inspect(&main, confirm(&report), None).is_err());
    assert!(inspect(
        &main,
        Request::Refresh {
            parents: report.parents
        },
        None
    )
    .is_err());
}

#[test]
fn saved_parent_does_not_replace_a_current_registration() {
    let (_tmp, primary, mut linked) = fixture();
    let report = inspect(&primary, preview(&primary, &linked), None).unwrap();
    let members = vec![primary.clone(), linked.clone()];
    assert!(report.parents.has_registrations(&members));
    assert!(!report
        .parents
        .has_registrations(std::slice::from_ref(&primary)));
    linked.member_id = "sha256:".to_owned() + &"e".repeat(64);
    assert!(!report.parents.has_registrations(&[primary, linked]));
}

#[test]
fn registering_an_observed_sibling_does_not_expand_tracking_scope() {
    let (_tmp, main, linked) = fixture();
    let first = inspect(
        &main,
        Request::Preview {
            registered: vec![main.clone()],
        },
        None,
    )
    .unwrap();
    assert!(first
        .entries
        .iter()
        .any(|row| row.path == linked.path && row.status == "new"));
    let mut elsewhere = linked.clone();
    elsewhere.path = main.path.parent().unwrap().join("another/unchecked");
    let updated = first
        .parents
        .observations(&[main.clone(), linked.clone(), elsewhere])
        .unwrap();
    assert_eq!(updated.paths(), first.parents.paths());
    assert_eq!(updated.registered.len(), 2);
    let current = inspect(
        &main,
        Request::Refresh {
            parents: updated.clone(),
        },
        None,
    )
    .unwrap();
    assert!(current
        .entries
        .iter()
        .any(|row| row.path == linked.path && row.status == "ready"));
    fs::rename(&linked.git_dir, main.git_dir.join("removed-slot")).unwrap();
    let missing = inspect(&main, Request::Refresh { parents: updated }, None).unwrap();
    assert!(missing
        .entries
        .iter()
        .any(|row| row.path == linked.path && row.status == "missing"));
}
