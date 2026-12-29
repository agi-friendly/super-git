use std::collections::BTreeMap;
use std::process::Command;

use super::*;
use crate::git::log::{read_log, LogRequest};

mod policy;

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

fn mixed() -> (tempfile::TempDir, CommitInput) {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.name", "Example"]);
    git(repo, &["config", "user.email", "review@example.invalid"]);
    fs::write(repo.join("guide"), "base\n").unwrap();
    git(repo, &["add", "guide"]);
    git(repo, &["commit", "-qm", "Base"]);
    fs::write(repo.join("guide"), "staged\n").unwrap();
    fs::write(repo.join("other"), "retained\n").unwrap();
    git(repo, &["add", "guide", "other"]);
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
        work_id: None,
        head: page.head.unwrap(),
        branch: page.branch.unwrap(),
        message: String::new(),
        selected: vec!["guide".into()],
        scope: CommitScope::Selected,
    };
    (temp, input)
}

// Include the object database, journal paths and reflogs as well as the index.
fn contents(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files.extend(contents(&entry.path()));
        } else {
            files.insert(entry.path(), hash(&fs::read(entry.path()).unwrap()));
        }
    }
    files
}

#[test]
fn selected_content_matches_the_review_without_a_message_or_plan() {
    let (_temp, mut input) = mixed();
    let before = contents(&input.path);
    let observed = inspect_staged_content(&input).unwrap();
    assert!(observed.blockers.is_empty(), "{:?}", observed.blockers);
    assert_eq!(observed.staged_paths, ["guide"]);
    assert_eq!(observed.remaining_staged, ["other"]);
    assert_eq!(observed.excluded, ["guide"]);
    assert!(observed.staged_diff.contains("-base\n+staged\n"));
    assert!(observed.unstaged_diff.contains("-staged\n+later edit\n"));
    input.message = "Update guide".into();
    assert!(inspect_staged_content(&input).is_err());
    let plan = preview(&input).unwrap();
    assert_eq!(
        serde_json::to_value(&observed).unwrap(),
        serde_json::to_value(&plan.review).unwrap()
    );
    assert_eq!(contents(&input.path), before);
}

#[test]
fn content_review_rejects_wider_scope_and_preserves_policy_and_pending_blockers() {
    let (_temp, mut input) = mixed();
    git(&input.path, &["config", "commit.gpgSign", "true"]);
    for name in ["super-git-stage", "super-git-commits"] {
        let directory = input.git_dir.join(name);
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("pending.json"), "{}").unwrap();
    }
    let before = contents(&input.path);
    let review = inspect_staged_content(&input).unwrap();
    assert!(review.blockers.iter().any(|b| b.contains("commit.gpgSign")));
    assert!(review
        .blockers
        .iter()
        .any(|b| b.contains("Unfinished staging")));
    assert!(review
        .blockers
        .iter()
        .any(|b| b.contains("Unfinished local commit")));
    let plan = preview(&input).unwrap();
    assert!(plan
        .review
        .blockers
        .iter()
        .any(|b| Some(b.as_str()) == message_blocker("")));
    input.scope = CommitScope::All;
    assert!(inspect_staged_content(&input).is_err());
    input.scope = CommitScope::Selected;
    input.work_id = Some("735ca080-5936-437c-ada9-8a750204cb18".into());
    assert!(inspect_staged_content(&input).is_err());
    input.work_id = None;
    for selection in [
        vec![],
        vec![""],
        vec!["../guide"],
        vec!["/guide"],
        vec!["guide", "other"],
    ] {
        input.selected = selection.into_iter().map(String::from).collect();
        assert!(inspect_staged_content(&input).is_err());
    }
    input.selected = vec!["guide".into()];
    input.member_id = "stale".into();
    assert!(inspect_staged_content(&input).is_err());
    assert_eq!(contents(&input.path), before);
}
