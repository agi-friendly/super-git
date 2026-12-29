use super::super::super::catalog::audit_paths;
use super::super::tests::{take_calls, STORE};
use super::fixture::Fixture;
use super::*;

#[derive(Default)]
struct Report {
    pages: usize,
    rows: usize,
    warnings: usize,
    refusals: usize,
}

impl Report {
    fn denied<T>(&mut self, outcome: Result<T>) {
        assert!(outcome.is_err(), "unexpected partial-family authorization");
        self.refusals += 1;
    }

    fn page(&mut self, page: &Page) {
        self.pages += 1;
        self.rows += page.commits.len();
    }

    fn finish(self, case: &str) {
        // Each launch is checked by assert_isolated immediately before
        // spawn. Setup and rev-list oracle commands do not use that path.
        let calls = take_calls();
        assert!(calls.iter().filter(|v| *v == "log").count() >= self.pages);
        assert!(calls.iter().filter(|v| *v == "fsck").count() >= self.pages);
        STORE.with_borrow(|path| {
            if let Some(path) = path {
                assert!(!path.try_exists().unwrap());
            }
        });
        eprintln!(
            "Partial family: {}",
            serde_json::json!({
                "case":case, "git":calls.len(), "pages":self.pages,
                "rows":self.rows, "warnings":self.warnings,
                "refusals":self.refusals, "unchanged":true
            })
        );
    }
}

// The fixture oracle is the only code that inventories other endpoints.
// Check every traced metadata request against the two explicit selections,
// not just the names of this particular fixture's unavailable siblings.
fn audited<T>(f: &Fixture, selected: &Path, read: impl FnOnce() -> T) -> T {
    let before = f.fingerprint();
    let (output, paths) = audit_paths(read);
    assert!(paths.contains(&f.main));
    for path in paths {
        let permitted = path.starts_with(f.main.join(".git"))
            || path == f.main.join("HEAD")
            || path == selected.join(".git")
            || [f.main.as_path(), selected].iter().any(|choice| {
                choice.starts_with(&path)
                    || [".git", "HEAD", "objects", "refs"]
                        .iter()
                        .any(|marker| path == choice.parent().unwrap().join(marker))
            });
        assert!(permitted, "unexpected metadata lookup: {}", path.display());
    }
    assert_eq!(before, f.fingerprint());
    output
}

fn linked<'a>(owner: &'a Owner, f: &Fixture) -> Result<Cursor<'a>> {
    owner
        .review(f, &f.linked, Some("linked"))?
        .decide(owner, true)
}

#[test]
fn main_and_linked() {
    let f = Fixture::new();
    let owner = Owner::default();
    let mut report = Report::default();
    for (selected, slot, branch, expected) in [
        (&f.main, None, "main", &f.main_history),
        (&f.linked, Some("linked"), "topic", &f.linked_history),
    ] {
        audited(&f, selected, || {
            let review = owner.review(&f, selected, slot).unwrap();
            let g = &review.grant;
            assert_eq!(g.branch, branch);
            assert_eq!(g.head, expected[0][0]);
            assert_eq!(g.primary.head, f.main_history[0][0]);
            assert_eq!(g.member != g.primary.member_id, slot.is_some());
            assert_eq!(
                g.admin,
                slot.map_or_else(
                    || f.main.join(".git"),
                    |s| f.main.join(".git/worktrees").join(s)
                )
            );
            let names: Vec<_> = g
                .warnings
                .iter()
                .map(|s| {
                    assert_eq!(s.locked, s.name == "offline");
                    s.name.as_str()
                })
                .collect();
            assert_eq!(
                names,
                ["empty", "linked", "missing", "moved", "offline", "outside"]
                    .into_iter()
                    .filter(|name| Some(*name) != slot)
                    .collect::<Vec<_>>()
            );
            report.warnings += names.len();
            let mut cursor = Some(review.decide(&owner, true).unwrap());
            let mut history = Vec::new();
            while let Some(current) = cursor {
                let (page, next) = current.read(&owner, || {}).unwrap();
                report.page(&page);
                assert_eq!(page.offset, history.len());
                assert_eq!(page.total, Some(expected.len()));
                for row in page.commits {
                    let mut record = vec![row.sha];
                    record.extend(row.parents);
                    history.push(record);
                }
                cursor = next;
            }
            assert_eq!(&history, expected);
        });
    }
    report.finish("main_and_linked");
}

#[test]
fn return_requires_review() {
    let f = Fixture::new();
    let owner = Owner::default();
    let mut report = Report::default();
    audited(&f, &f.moved, || {
        report.denied(owner.review(&f, &f.moved, Some("moved")));
    });
    // A folder found at the new location still has the old return pointer.
    audited(&f, &f.parked, || {
        report.denied(owner.review(&f, &f.parked, Some("moved")))
    });
    let main = audited(&f, &f.main, || {
        owner
            .review(&f, &f.main, None)
            .unwrap()
            .decide(&owner, true)
            .unwrap()
    });
    fs::rename(&f.parked, &f.moved).unwrap();
    audited(&f, &f.main, || {
        assert!(main
            .review
            .grant
            .warnings
            .iter()
            .any(|row| row.name == "moved"));
        let (rows, _) = main.read(&owner, || {}).unwrap();
        report.page(&rows);
        assert_eq!(rows.commits[0].sha, f.main_history[0][0]);
    });

    // The restored branch has the very same SHA as main. It still needs
    // its own selection and reciprocal proof after every replacement.
    let open = || {
        owner
            .review(&f, &f.moved, Some("moved"))
            .unwrap()
            .decide(&owner, true)
            .unwrap()
    };
    let old = audited(&f, &f.moved, open);
    fs::rename(&f.moved, &f.parked).unwrap();
    audited(&f, &f.moved, || report.denied(old.read(&owner, || {})));
    fs::rename(&f.parked, &f.moved).unwrap();
    let replaced = audited(&f, &f.moved, open);
    let marker = f.moved.join(".git");
    let previous = f.root().join("original-marker");
    fs::rename(&marker, &previous).unwrap();
    fs::copy(&previous, &marker).unwrap();
    audited(&f, &f.moved, || {
        report.denied(replaced.read(&owner, || {}));
        let fresh = open();
        assert_eq!(fresh.review.grant.branch, "relocated");
        assert_ne!(
            fresh.review.grant.member,
            fresh.review.grant.primary.member_id
        );
        let (rows, _) = fresh.read(&owner, || {}).unwrap();
        assert_eq!(rows.commits[0].sha, f.main_history[0][0]);
        report.page(&rows);
    });
    // An unselected slot can name a different sandbox entirely. Keep
    // it opaque during a real walk and refuse the label as a new grant.
    let outside = tempfile::tempdir().unwrap();
    let remote = outside.path().canonicalize().unwrap().join("separate");
    let back = format!("{}/.git\n", remote.display());
    with_file(
        &f,
        &f.main.join(".git/worktrees/missing/gitdir"),
        back.as_bytes(),
        || {
            audited(&f, &f.linked, || {
                let cursor = linked(&owner, &f).unwrap();
                assert!(cursor
                    .review
                    .grant
                    .warnings
                    .iter()
                    .any(|entry| entry.name == "missing"));
                let (page, _) = cursor.read(&owner, || {}).unwrap();
                assert_eq!(page.commits[0].sha, f.linked_history[0][0]);
                report.page(&page);
            });
            let (attempt, paths) = audit_paths(|| owner.review(&f, &remote, Some("missing")));
            report.denied(attempt);
            assert!(paths.is_empty());
        },
    );
    report.finish("return_requires_review");
}

#[test]
fn stale_and_cancel() {
    let f = Fixture::new();
    let owner = Owner::default();
    let peer = Owner::default();
    let mut report = Report::default();
    let open = || linked(&owner, &f).unwrap();
    audited(&f, &f.linked, || {
        let choose = || owner.review(&f, &f.linked, Some("linked")).unwrap();
        report.denied(choose().decide(&owner, false));
        report.denied(choose().decide(&peer, true));
        let previous = open();
        report.denied(owner.review(&f, &f.linked, Some("missing")));
        report.denied(previous.read(&owner, || {}));
        let mut expired = open();
        expired.review.expires = Instant::now();
        report.denied(expired.read(&owner, || {}));
        report.denied(open().read(&peer, || {}));
        assert!(take_calls().is_empty());
        let (rows, next) = open().read(&owner, || {}).unwrap();
        report.page(&rows);
        let mut next = next.unwrap();
        next.parents.as_mut().unwrap().reverse();
        report.denied(next.read(&owner, || {}));
        report.denied(open().read(&owner, || owner.invalidate()));
        let old = open();
        let independent = linked(&peer, &f).unwrap();
        let _new_choice = owner.review(&f, &f.main, None).unwrap();
        report.denied(old.read(&owner, || {}));
        report.page(&independent.read(&peer, || {}).unwrap().0);
    });

    // Drift after the isolated Git walk must suppress its complete result.
    // Only the harness changes a known file, including byte-identical ABA.
    for file in [
        f.main.join(".git/worktrees/linked/HEAD"),
        f.main.join(".git/packed-refs"),
        f.main.join(".git/config"),
    ] {
        let cursor = audited(&f, &f.linked, open);
        let saved = f.root().join("prior");
        let mut changed = None;
        report.denied(cursor.read(&owner, || {
            fs::rename(&file, &saved).unwrap();
            fs::copy(&saved, &file).unwrap();
            changed = Some(f.fingerprint());
        }));
        assert_eq!(changed.unwrap(), f.fingerprint());
        fs::rename(saved, file).unwrap();
    }
    let pack = fs::read_dir(f.main.join(".git/objects/pack"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "pack"))
        .unwrap();
    let cursor = audited(&f, &f.linked, open);
    let saved = f.root().join("pack");
    fs::rename(&pack, &saved).unwrap();
    fs::copy(saved, pack).unwrap();
    audited(&f, &f.linked, || report.denied(cursor.read(&owner, || {})));
    report.finish("stale_and_cancel");
}

// Mutations belong exclusively to fixture preparation. Fingerprint after
// injecting each fault and again before restoring it, including every admin.
fn with_file(f: &Fixture, path: &Path, bytes: &[u8], run: impl FnOnce()) {
    // Pack indexes created by Git can be read-only. Keep their original
    // permissions and bytes intact while substituting a synthetic copy.
    let saved = f.root().join("fixture-backup");
    let present = path.try_exists().unwrap();
    if present {
        fs::rename(path, &saved).unwrap();
    }
    fs::write(path, bytes).unwrap();
    run();
    if present {
        fs::rename(&saved, path).unwrap();
    } else {
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn shared_faults() {
    let f = Fixture::new();
    let owner = Owner::default();
    let mut report = Report::default();
    let common = f.main.join(".git");
    let duplicate = fs::read(common.join("worktrees/linked/gitdir")).unwrap();
    let colliding = format!("{}/hEaD/.git\n", f.main.parent().unwrap().display());
    for (name, bytes) in [
        ("config", b"[include]\npath = test-only\n".as_slice()),
        ("HEAD", b"ref: refs/heads/unborn\n"),
        ("packed-refs", b"bad ref\n"),
        ("packed-refs.lock", b""),
        ("objects/info/alternates", b"../unverified\n"),
        ("worktrees/missing/gitdir", &duplicate),
        ("worktrees/missing/gitdir", colliding.as_bytes()),
        ("worktrees/offline/commondir", b"../../other\n"),
        ("worktrees/empty/config.worktree", b""),
    ] {
        with_file(&f, &common.join(name), bytes, || {
            audited(&f, &f.main, || {
                report.denied(owner.review(&f, &f.main, None))
            });
            audited(&f, &f.linked, || report.denied(linked(&owner, &f)));
        });
    }
    assert!(take_calls().is_empty());
    // A correctly shaped store can still be corrupt. A failed private
    // object verification must not publish even the first log page.
    let idx = fs::read_dir(common.join("objects/pack"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "idx"))
        .unwrap();
    let mut data = fs::read(&idx).unwrap();
    data[16] ^= 1;
    with_file(&f, &idx, &data, || {
        audited(&f, &f.linked, || {
            let cursor = linked(&owner, &f).unwrap();
            report.denied(cursor.read(&owner, || {}));
        })
    });
    report.finish("shared_faults");
}

#[test]
fn selected_faults() {
    let f = Fixture::new();
    let owner = Owner::default();
    let mut report = Report::default();
    for (selected, slot) in [
        (&f.empty, "empty"),
        (&f.missing, "missing"),
        (&f.offline, "offline"),
        (&f.outside, "outside"), // present but detached
        (&f.linked, "outside"),
        (&f.linked, "LINKED"),
    ] {
        audited(&f, selected, || {
            report.denied(owner.review(&f, selected, Some(slot)))
        });
    }
    let outside = f.root().parent().unwrap().join("not-approved");
    let (choice, paths) = audit_paths(|| owner.review(&f, &outside, Some("linked")));
    report.denied(choice);
    assert!(paths.is_empty());
    let admin = f.main.join(".git/worktrees/linked");
    for (file, bytes) in [
        (
            f.linked.join(".git"),
            fs::read(f.outside.join(".git")).unwrap(),
        ),
        (f.linked.join(".git"), b"gitdir: ../../another\n".to_vec()),
        (
            admin.join("HEAD"),
            b"ref: refs/heads/nonexistent\n".to_vec(),
        ),
        (admin.join("HEAD.lock"), Vec::new()),
        (
            admin.join("config.worktree"),
            b"[core]\nignorecase=true\n".to_vec(),
        ),
    ] {
        with_file(&f, &file, &bytes, || {
            audited(&f, &f.linked, || report.denied(linked(&owner, &f)))
        });
    }
    // A corrupt, moved endpoint cannot influence the explicit sibling
    // choice. It is never followed, even when it now points at the main.
    std::os::unix::fs::symlink(&f.main, &f.moved).unwrap();
    audited(&f, &f.linked, || {
        let proof = owner.review(&f, &f.linked, Some("linked")).unwrap();
        assert!(proof.grant.warnings.iter().any(|row| row.name == "moved"));
    });
    audited(&f, &f.moved, || {
        report.denied(owner.review(&f, &f.moved, Some("moved")))
    });
    assert!(take_calls().is_empty());
    report.finish("selected_faults");
}
