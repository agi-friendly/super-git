use std::fs;
use std::path::Path;
use std::process::Command;

use super::{execute, hash, preview, StageInput};
use crate::git::log::{read_desktop_log, LogRequest};

#[cfg(target_os = "macos")]
mod attempt;

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn setup() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.name", "Example"]);
    git(repo, &["config", "user.email", "stage@example.invalid"]);
    fs::write(repo.join("guide"), "base\n").unwrap();
    git(repo, &["add", "guide"]);
    git(repo, &["commit", "-qm", "base"]);
    temp
}

fn request(repo: &Path, paths: &[&str]) -> StageInput {
    let page = read_desktop_log(LogRequest {
        path: repo.into(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    StageInput {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        member_id: page.member_id,
        head: page.head.unwrap(),
        branch: page.branch.unwrap(),
        selected: paths.iter().map(|path| path.to_string()).collect(),
    }
}

#[cfg(unix)]
#[test]
fn direct_open_registration_discovery_and_tracking_agree_on_the_stage_target() {
    use crate::git::log::catalog::{discover, inspect_family, register, CatalogRequest};
    use serde_json::json;

    let temp = setup();
    let input = request(temp.path(), &["guide"]);
    let root = input.path.parent().unwrap();
    let direct = register(CatalogRequest {
        path: input.path.clone(),
    })
    .unwrap();
    let search = discover(root, &input.path).unwrap();
    assert_eq!(direct.entries, search.entries);
    let query = json!({
        "path": input.path, "family": input.family, "instance": input.instance,
        "git_dir": input.git_dir, "roots": [root]
    });
    let family = inspect_family(serde_json::from_value(query).unwrap()).unwrap();
    let tracked = serde_json::to_value(family).unwrap();
    let opened = serde_json::to_value(&input).unwrap();
    let registered = serde_json::to_value(&direct.entries[0]).unwrap();
    assert_eq!(tracked["entries"][0]["member_id"], opened["member_id"]);
    for key in ["path", "family", "instance", "git_dir", "branch"] {
        assert_eq!(registered[key], opened[key]);
        assert_eq!(tracked["entries"][0][key], opened[key]);
    }
}

#[test]
fn stage_requires_the_original_instance_even_when_every_git_byte_matches() {
    let temp = setup();
    let other = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "chosen\n").unwrap();
    let mut input = request(repo, &["guide"]);
    let mut legacy = serde_json::to_value(&input).unwrap();
    legacy.as_object_mut().unwrap().remove("instance");
    assert!(serde_json::from_value::<StageInput>(legacy).is_err());

    let before = index(&input);
    let ids = objects(repo);
    let refs = git(repo, &["for-each-ref"]);
    let plan = preview(&input).unwrap();
    assert_eq!(
        plan.plan_id,
        super::hash(&serde_json::to_vec(&("super-git.stage.v3", &input, &plan.review)).unwrap())
    );
    // Supply a stale instance without swapping or deleting the live checkout.
    let stale = request(other.path(), &["guide"]).instance;
    assert_ne!(stale, input.instance);
    for id in [String::new(), stale] {
        input.instance = id;
        for err in [
            preview(&input).unwrap_err(),
            execute(&input, &plan.plan_id, true, false).unwrap_err(),
            super::install::execute_locked(&input, &plan.plan_id).unwrap_err(),
        ] {
            assert!(err.to_string().contains("Repository identity changed"));
        }
        assert_eq!(index(&input), before);
        assert_eq!(objects(repo), ids);
        assert_eq!(git(repo, &["for-each-ref"]), refs);
        assert_eq!(fs::read(repo.join("guide")).unwrap(), b"chosen\n");
        assert!(!input.git_dir.join("index.lock").exists());
        assert!(!input.git_dir.join("super-git-stage").exists());
    }
}

#[test]
fn staging_needs_this_member_even_at_the_same_family_and_tip() {
    let temp = setup();
    let owner = tempfile::tempdir().unwrap();
    let linked = owner.path().join("linked");
    git(
        temp.path(),
        &["worktree", "add", "-qb", "review", linked.to_str().unwrap()],
    );
    fs::write(linked.join("guide"), "chosen\n").unwrap();
    let main = request(temp.path(), &["guide"]);
    let mut input = request(&linked, &["guide"]);
    assert_eq!(main.instance, input.instance);
    assert_eq!(main.head, input.head);
    assert_ne!(main.member_id, input.member_id);
    let mut old = serde_json::to_value(&input).unwrap();
    old.as_object_mut().unwrap().remove("member_id");
    assert!(serde_json::from_value::<StageInput>(old).is_err());
    let before = index(&input);
    let ids = objects(&linked);
    let refs = git(&linked, &["for-each-ref"]);
    assert!(preview(&input).unwrap().review.blockers.is_empty());
    for stale in [String::new(), main.member_id] {
        input.member_id = stale;
        for include_changes in [true, false] {
            assert!(super::verified_target(&input, include_changes).is_err());
        }
        assert!(preview(&input).is_err());
    }
    assert_eq!(index(&input), before);
    assert_eq!(objects(&linked), ids);
    assert_eq!(git(&linked, &["for-each-ref"]), refs);
    assert_eq!(fs::read(linked.join("guide")).unwrap(), b"chosen\n");
    assert!(!input.git_dir.join("super-git-stage").exists());
}

fn index(input: &StageInput) -> Vec<u8> {
    fs::read(input.git_dir.join("index")).unwrap()
}

fn objects(repo: &Path) -> String {
    // A ref walk would miss unreferenced blobs left by a preview that staged
    // into a temporary index but wrote to the real object database.
    git(
        repo,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
    )
}

fn assert_blocked(input: &StageInput) {
    let before = index(input);
    let ids = objects(&input.path);
    if let Ok(plan) = preview(input) {
        assert!(!plan.review.blockers.is_empty(), "accepted {input:?}");
        assert!(execute(input, &plan.plan_id, true, true).is_err());
    }
    assert_eq!(index(input), before);
    assert_eq!(objects(&input.path), ids);
}

#[test]
fn preview_writes_no_objects_and_stage_preserves_unselected_versions_and_refs() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "chosen\n").unwrap();
    fs::write(repo.join("other"), "already staged\n").unwrap();
    git(repo, &["add", "other"]);
    fs::write(repo.join("other"), "private edit\n").unwrap();
    fs::write(repo.join("note"), "private note\n").unwrap();

    let input = request(repo, &["guide"]);
    let before = index(&input);
    let ids = objects(repo);
    let refs = git(repo, &["for-each-ref"]);
    let plan = preview(&input).unwrap();
    let review = &plan.review;
    assert!(review.blockers.is_empty(), "{:?}", review.blockers);
    assert_eq!(review.paths, ["guide"]);
    assert_eq!(review.remaining_staged, ["other"]);
    assert!(review.overwrites.is_empty());
    assert!(review.matches_source_index(&hash(&before)));
    assert!(!review.matches_source_index(&hash(b"a different index")));
    assert!(review.patch.contains("-base\n+chosen"));
    assert!(!review.patch.contains("private"));
    assert_eq!(index(&input), before);
    assert_eq!(objects(repo), ids);

    assert!(execute(&input, &plan.plan_id, false, false).is_err());
    assert_eq!(index(&input), before);
    assert_eq!(objects(repo), ids);
    let receipt = execute(&input, &plan.plan_id, true, false).unwrap();
    assert_eq!(receipt.plan_id, plan.plan_id);
    assert_eq!(receipt.paths, review.paths);
    assert_eq!(git(repo, &["show", ":guide"]), "chosen");
    assert_eq!(git(repo, &["show", ":other"]), "already staged");
    assert_eq!(git(repo, &["ls-files"]), "guide\nother");
    assert_eq!(git(repo, &["for-each-ref"]), refs);
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), input.head);
    assert_eq!(fs::read(repo.join("guide")).unwrap(), b"chosen\n");
    assert_eq!(fs::read(repo.join("other")).unwrap(), b"private edit\n");
    assert_eq!(fs::read(repo.join("note")).unwrap(), b"private note\n");
    assert!(!input.git_dir.join("index.lock").exists());
}

#[test]
fn stage_deletion_and_new_file_treats_glob_characters_literally() {
    let temp = setup();
    let repo = temp.path();
    fs::remove_file(repo.join("guide")).unwrap();
    fs::write(repo.join("note[1]"), "published\n").unwrap();
    fs::write(repo.join("note1"), "private\n").unwrap();
    let input = request(repo, &["guide", "note[1]"]);
    let before = index(&input);
    let ids = objects(repo);
    let plan = preview(&input).unwrap();
    assert!(
        plan.review.blockers.is_empty(),
        "{:?}",
        plan.review.blockers
    );
    assert_eq!(plan.review.paths, ["guide", "note[1]"]);
    assert!(plan.review.patch.contains("-base"));
    assert!(plan.review.patch.contains("+published"));
    assert!(!plan.review.patch.contains("private"));
    assert_eq!(index(&input), before);
    assert_eq!(objects(repo), ids);

    execute(&input, &plan.plan_id, true, false).unwrap();
    assert_eq!(git(repo, &["ls-files"]), "note[1]");
    assert_eq!(git(repo, &["show", ":note[1]"]), "published");
    assert!(!repo.join("guide").exists());
    assert_eq!(fs::read(repo.join("note1")).unwrap(), b"private\n");
}

#[test]
fn replacement_requires_separate_consent_and_shows_index_to_worktree_patch() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "staged version\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::write(repo.join("guide"), "working version\n").unwrap();
    let input = request(repo, &["guide"]);
    let before = index(&input);
    let plan = preview(&input).unwrap();
    assert!(
        plan.review.blockers.is_empty(),
        "{:?}",
        plan.review.blockers
    );
    assert_eq!(plan.review.overwrites, ["guide"]);
    assert!(plan
        .review
        .patch
        .contains("-staged version\n+working version"));

    assert!(execute(&input, &plan.plan_id, true, false).is_err());
    assert!(execute(&input, &plan.plan_id, false, true).is_err());
    assert_eq!(index(&input), before);
    execute(&input, &plan.plan_id, true, true).unwrap();
    assert_eq!(git(repo, &["show", ":guide"]), "working version");
    assert_eq!(git(repo, &["show", "HEAD:guide"]), "base");
}

#[test]
fn replacing_a_staged_edit_cannot_silently_unstage_it() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "keep staged\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::write(repo.join("guide"), "base\n").unwrap();
    assert_blocked(&request(repo, &["guide"]));
    assert_eq!(git(repo, &["show", ":guide"]), "keep staged");
}

#[test]
fn same_status_and_length_do_not_authorize_new_bytes() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "first\n").unwrap();
    let input = request(repo, &["guide"]);
    let before = index(&input);
    let plan = preview(&input).unwrap();
    assert!(
        plan.review.blockers.is_empty(),
        "{:?}",
        plan.review.blockers
    );
    let status = git(repo, &["status", "--porcelain=v1"]);
    fs::write(repo.join("guide"), "later\n").unwrap();
    assert_eq!(git(repo, &["status", "--porcelain=v1"]), status);
    assert_ne!(preview(&input).unwrap().plan_id, plan.plan_id);
    assert!(execute(&input, &plan.plan_id, true, false).is_err());
    assert_eq!(index(&input), before);
    assert_eq!(fs::read(repo.join("guide")).unwrap(), b"later\n");
}

#[test]
fn stale_plan_cannot_discard_an_unrelated_index_change() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "next\n").unwrap();
    let input = request(repo, &["guide"]);
    let plan = preview(&input).unwrap();
    fs::write(repo.join("other"), "external\n").unwrap();
    git(repo, &["add", "other"]);
    let changed = index(&input);
    assert!(execute(&input, &plan.plan_id, true, false).is_err());
    assert_eq!(index(&input), changed);
    assert_eq!(git(repo, &["show", ":other"]), "external");
}

#[test]
fn empty_duplicate_ignored_and_unsupported_selections_reject_the_entire_batch() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "edit\n").unwrap();
    fs::write(repo.join("ignored"), "private").unwrap();
    fs::write(repo.join("binary"), b"not\0text").unwrap();
    fs::write(repo.join("filtered"), "raw\n").unwrap();
    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(repo.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(
        repo.join(".git/info/attributes"),
        "filtered filter=example\n",
    )
    .unwrap();
    git(repo, &["config", "filter.example.clean", "cat"]);
    assert_blocked(&request(repo, &[]));
    for path in ["", "guide", "ignored", "binary", "filtered", "../guide"] {
        assert_blocked(&request(repo, &["guide", path]));
    }
}

#[cfg(unix)]
#[test]
fn symlink_is_not_followed_or_staged() {
    let temp = setup();
    let repo = temp.path();
    std::os::unix::fs::symlink("guide", repo.join("alias")).unwrap();
    assert_blocked(&request(repo, &["alias"]));
    assert_eq!(
        fs::read_link(repo.join("alias")).unwrap(),
        Path::new("guide")
    );
}

#[test]
fn pending_operations_block_even_a_previously_approved_plan() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "edit\n").unwrap();
    let input = request(repo, &["guide"]);
    let before = index(&input);
    let plan = preview(&input).unwrap();
    for dir in ["super-git-commits", "super-git-stage"] {
        let parent = input.git_dir.join(dir);
        fs::create_dir_all(&parent).unwrap();
        let pending = parent.join("pending.json");
        fs::write(&pending, b"existing receipt").unwrap();
        assert_blocked(&input);
        assert!(execute(&input, &plan.plan_id, true, false).is_err());
        assert_eq!(fs::read(&pending).unwrap(), b"existing receipt");
        assert_eq!(index(&input), before);
        fs::remove_file(pending).unwrap();
    }
}

#[test]
fn competing_index_lock_is_never_taken_over_or_removed() {
    let temp = setup();
    let repo = temp.path();
    fs::write(repo.join("guide"), "edit\n").unwrap();
    let input = request(repo, &["guide"]);
    let before = index(&input);
    let ids = objects(repo);
    let plan = preview(&input).unwrap();
    let lock = input.git_dir.join("index.lock");
    fs::write(&lock, b"another writer").unwrap();
    assert!(execute(&input, &plan.plan_id, true, false).is_err());
    assert_eq!(fs::read(lock).unwrap(), b"another writer");
    assert_eq!(index(&input), before);
    assert_eq!(objects(repo), ids);
}

#[test]
fn linked_checkout_stages_only_its_own_index_including_zero_byte_files() {
    let temp = setup();
    let repo = temp.path();
    let sibling = tempfile::tempdir().unwrap();
    let linked = sibling.path().join("linked");
    git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ],
    );
    for path in [repo, &linked] {
        fs::write(path.join("empty"), "").unwrap();
    }
    let main = request(repo, &["empty"]);
    let side = request(&linked, &["empty"]);
    let main_index = index(&main);
    let side_index = index(&side);
    let plan = preview(&side).unwrap();
    assert!(
        plan.review.blockers.is_empty(),
        "{:?}",
        plan.review.blockers
    );
    assert!(execute(&main, &plan.plan_id, true, false).is_err());
    assert_eq!(index(&side), side_index);
    execute(&side, &plan.plan_id, true, false).unwrap();
    assert_eq!(git(&linked, &["ls-files"]), "empty\nguide");
    assert_eq!(git(&linked, &["cat-file", "-s", ":empty"]), "0");
    assert_eq!(index(&main), main_index);
    assert_eq!(git(repo, &["ls-files"]), "guide");
}

#[test]
fn installing_a_different_path_keeps_same_size_edits_visible() {
    // Simulate a timestamp resolution boundary without sleeping. Git has
    // to compare the contents because both versions have the same stat data.
    let temp = setup();
    let repo = temp.path();
    git(repo, &["config", "core.trustctime", "false"]);
    let file = repo.join("guide");
    let index = repo.join(".git/index");
    let stamp = std::time::SystemTime::now() - std::time::Duration::from_secs(5);
    let date = |path: &Path| fs::File::open(path).unwrap().set_modified(stamp).unwrap();
    fs::write(&file, "indexed\n").unwrap();
    date(&file);
    git(repo, &["add", "guide"]);
    fs::write(&file, "working\n").unwrap();
    date(&file);
    date(&index);
    fs::write(repo.join("another"), "new file\n").unwrap();

    let status = ["status", "--porcelain=v1", "--", "guide"];
    assert_eq!(git(repo, &status), "MM guide");
    let input = request(repo, &["another"]);
    let plan = preview(&input).unwrap();
    execute(&input, &plan.plan_id, true, false).unwrap();
    assert_eq!(git(repo, &status), "MM guide");
    assert_eq!(git(repo, &["show", ":guide"]), "indexed");
    assert!(git(repo, &["diff", "--cached", "--", "guide"]).contains("+indexed"));
    assert!(git(repo, &["diff", "--", "guide"]).contains("+working"));
}
