//! Only the pinned Atlas checkout may change. The parent harness also
//! compares Garden, the saved draft and the selected tab after this case.
use super::*;
use sha2::{Digest, Sha256};
use super_git_core::git::local_commit::stage;

const CHOSEN: [&str; 2] = ["extra.txt", "map.txt"];

fn pair(lab: &Lab) -> Box<Preview> {
    // Click order differs from the canonical order shown in the approval.
    let review = lab.preview_paths(Kind::Stage, &["map.txt", "extra.txt"]);
    assert_eq!(review.overwrites, ["map.txt"]);
    assert_eq!(review.remaining_staged, ["guide.md"]);
    assert!(review.patch.contains("-old\n+new\n"));
    assert!(review.patch.contains("-staged\n+working\n"));
    assert!(!review.patch.contains("guide.md"));
    assert!(review.message.is_none());
    review
}

fn refused(lab: &Lab, path: &Path) {
    let before = files(path);
    let review = pair(lab);
    // prompt::tests covers both individual answers. Here a declined
    // replacement must cancel the whole batch, including the plain edit.
    assert!(matches!(
        lab.ask(request(&review), |kind, replace, text, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(replace);
            assert!(text.contains(concat!(
                "\nSelected\nextra.txt\nmap.txt\n",
                "\nReplaces existing staged versions\nmap.txt\n",
                "\nStays staged\nguide.md\n"
            )));
            false
        }),
        Ok(Reply::Cancelled)
    ));
    assert!(lab.read(request(&review)).is_err());

    let cancelled = pair(lab);
    assert!(matches!(lab.read(Request::Cancel {}), Ok(Reply::Cancelled)));
    assert!(lab.read(request(&cancelled)).is_err());
    let expired = pair(lab);
    lab.writer
        .owner
        .lock()
        .unwrap()
        .review
        .as_mut()
        .unwrap()
        .expire();
    assert!(lab.read(request(&expired)).is_err());
    assert_eq!(files(path), before);

    // A competing writer can take index.lock during the second question.
    // Its file must still belong to that writer after the new validation.
    let stale = pair(lab);
    let lock = path.join(".git/index.lock");
    assert!(lab
        .ask(request(&stale), |kind, replace, _, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(replace);
            fs::File::create_new(&lock).unwrap();
            true
        })
        .is_err());
    assert_eq!(fs::read(&lock).unwrap(), b"");
    fs::remove_file(lock).unwrap();
    assert!(lab.read(request(&stale)).is_err());
    assert!(matches!(lab.read(Request::State {}), Ok(Reply::Ready)));
    assert_eq!(files(path), before);
}

pub(super) fn exercise(lab: Lab, profile: &Path, path: &Path) {
    let workspace = fs::read(profile.join("workspace.json")).unwrap();
    refused(&lab, path);
    let refs = git(path, &["show-ref"]);
    let old = fs::read(path.join(".git/index")).unwrap();
    assert_eq!(git(path, &["show", ":map.txt"]), b"staged\n");
    assert_eq!(git(path, &["show", ":extra.txt"]), b"old\n");
    let review = pair(&lab);
    let Reply::Record {
        display,
        outcome: "verified",
        index: Some(index),
        commit: None,
        tree: None,
        token: None,
    } = lab
        .ask(request(&review), |kind, replace, _, _| {
            assert_eq!(kind, Kind::Stage);
            assert!(replace);
            true
        })
        .unwrap()
    else {
        panic!("missing verified two-file staging result")
    };
    assert_eq!(display.action, Kind::Stage);
    assert_eq!(display.paths, CHOSEN);
    assert_eq!(display.target, path.to_str().unwrap());
    assert_eq!(git(path, &["show-ref"]), refs);
    assert_eq!(
        git(path, &["rev-parse", "HEAD"]),
        format!("{}\n", display.head).as_bytes()
    );
    assert_eq!(
        git(
            path,
            &["diff", "--cached", "--no-renames", "--name-only", "-z"]
        ),
        b"extra.txt\0guide.md\0map.txt\0"
    );
    for (name, expected) in [
        ("extra.txt", "new\n"),
        ("map.txt", "working\n"),
        ("guide.md", "guide\n"),
    ] {
        assert_eq!(
            git(path, &["show", &format!(":{name}")]),
            expected.as_bytes()
        );
        assert_eq!(fs::read(path.join(name)).unwrap(), expected.as_bytes());
    }
    assert_eq!(fs::read(path.join("메모.txt")).unwrap(), b"note\n");

    // Compare the intent, terminal record and original index bytes with
    // the attempt-specific completion file, independently of the UI reply.
    let installed = fs::read(path.join(".git/index")).unwrap();
    assert_ne!(installed, old);
    assert_eq!(index, format!("{:x}", Sha256::digest(&installed)));
    let attempt = lab
        .writer
        .journal
        .lock()
        .unwrap()
        .latest()
        .unwrap()
        .unwrap();
    let intent = attempt.intent;
    let result = attempt.outcome.unwrap();
    assert_eq!(intent.action, Kind::Stage);
    assert_eq!(intent.checkout.path, path);
    assert_eq!(intent.head, display.head);
    assert_eq!(result.id, intent.id);
    assert!(matches!(result.proof, Proof::Staged { index: ref hash } if hash == &index));
    assert_eq!(intent.paths, CHOSEN);
    assert_eq!(intent.index, format!("{:x}", Sha256::digest(&old)));
    let input = preflight::stage_input(&intent.checkout, &intent.head, &intent.paths);
    let receipt = stage::reconcile_attempt(&input, &intent.plan, &intent.id).unwrap();
    assert_eq!(receipt.previous_index, intent.index);
    assert_eq!(receipt.staged_index, index);
    assert_eq!(receipt.paths, CHOSEN);
    let directory = path.join(".git/super-git-stage");
    let record: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(format!("attempt-{}.json", intent.id))).unwrap(),
    )
    .unwrap();
    assert_eq!(record["receipt"], serde_json::json!(receipt));
    let backup = record["backup"].as_str().unwrap();
    assert!(backup.starts_with("before-") && backup.ends_with(".index") && !backup.contains('/'));
    assert_eq!(fs::read(directory.join(backup)).unwrap(), old);

    let after = files(path);
    assert!(lab.read(request(&review)).is_err());
    drop(lab);
    let next = Lab::open(profile);
    assert!(next.read(request(&review)).is_err());
    assert!(matches!(
        next.verify("recorded"),
        Reply::Record { outcome: "verified", index: Some(hash), .. } if hash == index
    ));
    let (total, attempts, _) = next.writer.journal.lock().unwrap().page(0, 2).unwrap();
    assert_eq!(total, 1);
    assert_eq!(attempts[0].intent.id, intent.id);
    assert_eq!(fs::read(profile.join("workspace.json")).unwrap(), workspace);
    assert_eq!(files(path), after);
}
