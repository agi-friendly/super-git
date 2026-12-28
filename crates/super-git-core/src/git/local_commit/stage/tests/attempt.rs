use std::fs;
use std::os::unix::fs::symlink;

use super::{git, index, preview, request, setup};
use crate::git::local_commit::stage::{execute_attempt, reconcile_attempt};

const FIRST: &str = "a759c468-82e9-4929-b3e3-a698523756dd";
const SECOND: &str = "4873462f-69e3-4bb2-8e97-438bf70f5e55";

#[test]
fn an_attempt_is_not_a_plan_or_an_approval() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "staged\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::write(repo.join("guide"), "working\n").unwrap();
    let input = request(repo, &["guide"]);
    let plan = preview(&input).unwrap().plan_id;
    let before = index(&input);
    for malformed in [
        "../other",
        "A759c468-82e9-4929-b3e3-a698523756dd",
        "a759c468-82e9-5929-b3e3-a698523756dd",
        "a759c468-82e9-4929-c3e3-a698523756dd",
    ] {
        assert!(execute_attempt(&input, &plan, true, true, malformed).is_err());
        assert!(reconcile_attempt(&input, &plan, malformed).is_err());
    }
    assert!(execute_attempt(&input, &plan, false, true, FIRST).is_err());
    assert!(execute_attempt(&input, &plan, true, false, FIRST).is_err());
    assert!(!input.git_dir.join("super-git-stage").exists());
    assert_eq!(index(&input), before);
}

#[test]
fn a_lost_reply_requires_this_attempt_and_this_actual_installation() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "chosen\n").unwrap();
    let input = request(repo, &["guide"]);
    let before = index(&input);
    let plan = preview(&input).unwrap().plan_id;
    let first = execute_attempt(&input, &plan, true, false, FIRST).unwrap();
    assert_eq!(reconcile_attempt(&input, &plan, FIRST).unwrap(), first);
    assert!(reconcile_attempt(&input, &plan, SECOND).is_err());
    assert!(reconcile_attempt(&input, &"e".repeat(64), FIRST).is_err());

    // Another profile can recreate the same plan and staged bytes. Its
    // receipt must never complete the first profile's in-flight operation.
    fs::write(input.git_dir.join("index"), &before).unwrap();
    assert_eq!(preview(&input).unwrap().plan_id, plan);
    assert!(execute_attempt(&input, &plan, true, false, FIRST).is_err());
    assert_eq!(index(&input), before);
    assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
    let second = execute_attempt(&input, &plan, true, false, SECOND).unwrap();
    assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
    let staged = index(&input);
    fs::write(repo.join("guide"), "edited later\n").unwrap();
    assert_eq!(reconcile_attempt(&input, &plan, SECOND).unwrap(), second);
    assert_eq!(fs::read(repo.join("guide")).unwrap(), b"edited later\n");
    assert_eq!(index(&input), staged);
    assert_eq!(git(repo, &["show", ":guide"]), "chosen");
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), input.head);

    // Reinstalling exactly the old bytes does not restore its provenance.
    let other = input.git_dir.join("equivalent-index");
    fs::write(&other, &staged).unwrap();
    fs::rename(other, input.git_dir.join("index")).unwrap();
    assert!(reconcile_attempt(&input, &plan, SECOND).is_err());
    assert_eq!(index(&input), staged);
}

#[test]
fn a_stale_or_busy_checkout_and_replaced_evidence_never_reconcile() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "chosen\n").unwrap();
    let mut input = request(repo, &["guide"]);
    let plan = preview(&input).unwrap().plan_id;
    let receipt = execute_attempt(&input, &plan, true, false, FIRST).unwrap();
    let staged = index(&input);
    let dir = input.git_dir.join("super-git-stage");
    let completed = dir.join(format!("attempt-{FIRST}.json"));
    let issued = dir.join(format!("attempt-{FIRST}.issued"));
    let data = fs::read(&completed).unwrap();
    let record: serde_json::Value = serde_json::from_slice(&data).unwrap();
    let backup = dir.join(record["backup"].as_str().unwrap());
    let commits = input.git_dir.join("super-git-commits");
    fs::create_dir(&commits).unwrap();
    for pending in [
        input.git_dir.join("index.lock"),
        input.git_dir.join("HEAD.lock"),
        dir.join("pending.json"),
        commits.join("pending.json"),
    ] {
        fs::write(&pending, "busy").unwrap();
        assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
        assert_eq!(fs::read(&pending).unwrap(), b"busy");
        fs::remove_file(&pending).unwrap();
    }
    for path in [issued, completed.clone(), backup] {
        let other = dir.join("quarantine");
        fs::hard_link(&path, &other).unwrap();
        assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
        fs::remove_file(&other).unwrap();
        fs::rename(&path, &other).unwrap();
        symlink(&other, &path).unwrap();
        assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
        fs::remove_file(&path).unwrap();
        fs::rename(&other, &path).unwrap();
    }
    assert_eq!(reconcile_attempt(&input, &plan, FIRST).unwrap(), receipt);
    let mut changed = record;
    changed["backup"] = "../index".into();
    fs::write(&completed, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
    fs::write(&completed, data).unwrap();
    git(repo, &["branch", "other"]);
    git(repo, &["symbolic-ref", "HEAD", "refs/heads/other"]);
    assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
    git(repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    assert_eq!(reconcile_attempt(&input, &plan, FIRST).unwrap(), receipt);
    input.member_id.clear();
    assert!(reconcile_attempt(&input, &plan, FIRST).is_err());
    assert_eq!(index(&input), staged);
}
