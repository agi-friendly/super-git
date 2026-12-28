use super::*;
use crate::git::local_commit::{reconcile, reconcile_attempt, CommitScope, ReconcileInput};
use crate::git::log::{read_log, LogRequest};

const ATTEMPT: &str = "735ca080-5936-437c-ada9-8a750204cb18";

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
}

fn staged() -> (tempfile::TempDir, CommitInput, ReconcileInput) {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.name", "Example"]);
    git(repo, &["config", "user.email", "review@example.invalid"]);
    git(repo, &["commit", "--allow-empty", "-qm", "Base"]);
    fs::write(repo.join("guide"), "reviewed\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::write(repo.join("guide"), "later edit\n").unwrap();
    let page = read_log(LogRequest {
        path: repo.into(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    let input = CommitInput {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        member_id: page.member_id,
        work_id: Some(ATTEMPT.into()),
        head: page.head.unwrap(),
        branch: page.branch.unwrap(),
        message: "Update guide".into(),
        selected: vec!["guide".into()],
        scope: CommitScope::Selected,
    };
    let query = ReconcileInput {
        path: input.path.clone(),
        git_dir: input.git_dir.clone(),
        family: input.family.clone(),
        instance: input.instance.clone(),
        work_id: input.work_id.clone(),
        head: input.head.clone(),
        branch: input.branch.clone(),
        plan_id: preview(&input).unwrap().plan_id,
    };
    (temp, input, query)
}

#[test]
fn attempt_requires_the_exact_completed_tip_generation_and_current_binding() {
    let (_temp, input, mut query) = staged();
    let member = &input.member_id;
    assert!(execute(&input, &query.plan_id, false).is_err());
    assert!(reconcile_attempt(&query, member).is_err());
    let receipt = execute(&input, &query.plan_id, true).unwrap();
    let dir = input.git_dir.join("super-git-commits");
    let proof = dir.join(format!("{}.binding", query.plan_id));
    let original = fs::read(&proof).unwrap();
    let index = fs::read(input.git_dir.join("index")).unwrap();
    let log = fs::read(input.git_dir.join("logs/HEAD")).unwrap();
    assert_eq!(reconcile_attempt(&query, member).unwrap(), receipt);
    assert!(reconcile_attempt(&query, "").is_err());
    assert!(reconcile_attempt(&query, "replaced").is_err());
    query.work_id = Some("735ca080-5936-437c-ada9-8a750204cb19".into());
    assert!(reconcile_attempt(&query, member).is_err());
    query.work_id.clone_from(&input.work_id);
    let stage = input.git_dir.join("super-git-stage");
    fs::create_dir(&stage).unwrap();
    for busy in [
        dir.join("pending.json"),
        stage.join("pending.json"),
        input.git_dir.join("index.lock"),
        input.git_dir.join("HEAD.lock"),
    ] {
        fs::write(&busy, "{}").unwrap();
        assert!(reconcile_attempt(&query, member).is_err());
        assert_eq!(fs::read(&busy).unwrap(), b"{}");
        fs::remove_file(busy).unwrap();
    }
    let legacy = serde_json::to_vec(&(
        "super-git.work-commit-binding.v1",
        &input.path,
        &input.git_dir,
        &input.family,
        &input.instance,
        ATTEMPT,
        &receipt,
    ))
    .unwrap();
    fs::write(&proof, hash(&legacy)).unwrap();
    assert_eq!(reconcile(&query).unwrap(), receipt);
    assert!(reconcile_attempt(&query, member).is_err());
    fs::write(proof, original).unwrap();
    assert_eq!(reconcile_attempt(&query, member).unwrap(), receipt);
    assert_eq!(fs::read(input.git_dir.join("logs/HEAD")).unwrap(), log);
    assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), index);
    assert_eq!(fs::read(input.path.join("guide")).unwrap(), b"later edit\n");
    git(&input.path, &["commit", "--allow-empty", "-qm", "Later"]);
    assert!(reconcile_attempt(&query, member).is_err());
}

#[test]
fn a_matching_older_request_is_not_a_native_attempt() {
    let (_temp, input, mut query) = staged();
    let receipt = execute(&input, &query.plan_id, true).unwrap();
    let proof = input
        .git_dir
        .join("super-git-commits")
        .join(format!("{}.binding", query.plan_id));
    for id in [
        None,
        Some("735ca080-5936-137c-ada9-8a750204cb18"),
        Some("735ca080-5936-437c-0da9-8a750204cb18"),
        Some("735CA080-5936-437C-ADA9-8A750204CB18"),
    ] {
        query.work_id = id.map(str::to_owned);
        let digest = binding(
            &input.path,
            &input.git_dir,
            &input.family,
            &input.instance,
            &input.member_id,
            id,
            &receipt,
        )
        .unwrap();
        fs::write(&proof, digest).unwrap();
        assert_eq!(reconcile(&query).unwrap(), receipt);
        assert!(reconcile_attempt(&query, &input.member_id).is_err());
    }
}

#[test]
fn losing_the_index_lock_blocks_publication_and_preserves_its_replacement() {
    let (_temp, input, query) = staged();
    let lock = IndexLock::acquire(&input).unwrap();
    let review = preview(&input).unwrap().review;
    let receipt = prepare_objects(&input, &review, &query.plan_id, &lock).unwrap();
    let path = input.git_dir.join("index.lock");
    let index = fs::read(input.git_dir.join("index")).unwrap();
    fs::rename(&path, input.git_dir.join("old-lock")).unwrap();
    assert!(lock.verify(&input).is_err());
    File::create_new(&path).unwrap();
    let mut progress = Progress::BeforeUpdate;
    assert!(advance(&input, &receipt, &mut progress, &lock).is_err());
    assert!(progress == Progress::BeforeUpdate);
    drop(lock);
    assert!(path.is_file());
    verify_head(&input, &input.head).unwrap();
    assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), index);
    assert!(!input.git_dir.join("super-git-commits").exists());
}
