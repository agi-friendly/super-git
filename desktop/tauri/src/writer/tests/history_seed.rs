//! Build real, sealed evidence before the read-only GUI check. No webview,
//! confirmation channel or pre-existing checkout participates in setup.
use super::*;
use std::os::unix::fs::PermissionsExt;
use super_git_core::git::local_commit::{self, stage, ReconcileInput};

#[test]
#[ignore = "explicit synthetic Writer Lab history fixture"]
fn generate() {
    fresh(true, "generate");
}

#[test]
#[ignore = "create a separate interactive Writer Lab example from scratch"]
fn manual_sample() {
    fresh(false, "manual_sample");
}

fn fresh(check: bool, test: &str) {
    assert_eq!(
        env::var("SG_BUILD_HISTORY_SAMPLE").as_deref(),
        Ok("synthetic-only")
    );
    let root = PathBuf::from(env::var_os("TMPDIR").expect("private external test directory"));
    changes::settings::require_local(&root).unwrap();
    crate::worker::check_scratch(&root).unwrap();
    // prepare() sets the offline environment for a single process. Even
    // the child must always create fresh examples, never inherit a target.
    if env::var_os("SG_HISTORY_SEED_CHILD").is_none() {
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                &format!("writer::tests::history_seed::{test}"),
                "--nocapture",
                "--test-threads=1",
            ])
            .env_clear()
            .env("PATH", "/usr/bin")
            .env("HOME", &root)
            .env("TMPDIR", &root)
            .env("SG_BUILD_HISTORY_SAMPLE", "synthetic-only")
            .env("SG_HISTORY_SEED_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let sandbox = tempfile::Builder::new()
        .prefix("history-sample-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(&root)
        .unwrap();
    let output = Command::new("/usr/bin/python3")
        .args([
            "-I",
            "-B",
            "-c",
            "import os, sys
os.umask(0o077)
sys.path.insert(0, os.getcwd())
import writer_lab
print(writer_lab.prepare(writer_lab.practice.dogfood_root(), check=sys.argv[1] == 'check'))",
            if check { "check" } else { "manual" },
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", sandbox.path())
        .env("TMPDIR", sandbox.path())
        .env("SUPER_GIT_DOGFOOD_ROOT", sandbox.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let profile = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim_end());
    let base = profile.parent().unwrap();
    assert_eq!(
        base.parent().unwrap(),
        sandbox.path().join("writer-lab/organizer/v1")
    );
    assert_eq!(profile.canonicalize().unwrap(), profile);
    let scratch = tempfile::Builder::new()
        .prefix("run-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(base)
        .unwrap();
    env::set_current_dir(scratch.path()).unwrap();
    for name in ["HOME", "SG_CHANGES_HOME"] {
        env::set_var(name, base.join("home"));
    }
    for name in ["XDG_CONFIG_HOME", "SG_CHANGES_XDG"] {
        env::set_var(name, base.join("xdg"));
    }
    for name in ["TMPDIR", "CFFIXED_USER_HOME"] {
        env::set_var(name, scratch.path());
    }
    env::set_var("SG_CHANGES_MODE", if check { "fixture" } else { "native" });
    prepare(&profile, check).unwrap();
    seed(&profile, check);
    if !check {
        // The optional manual example opens on Garden with Atlas pinned.
        // Only this generated pair is registered, never a launch argument.
        let lab = Lab::open(&profile);
        let snapshot = files(base);
        let page = lab
            .writer
            .read_history(
                &lab.manager,
                &lab.view,
                &lab.key,
                1,
                super::super::history::Request::List { offset: 0 },
            )
            .unwrap()
            .unwrap();
        let json = serde_json::to_value(page).unwrap();
        assert_eq!(json["total"], 4);
        let detail = lab
            .writer
            .read_history(
                &lab.manager,
                &lab.view,
                &lab.key,
                2,
                super::super::history::Request::Inspect {
                    ticket: json["ticket"].as_str().unwrap().to_owned(),
                    row: 2,
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(serde_json::to_value(detail).unwrap()["verified"], "commit");
        assert_eq!(files(base), snapshot);
    }
    env::set_current_dir(&root).unwrap();
    drop(scratch);
    let _ = sandbox.keep();
    println!("\nHistory sample: {}", base.display());
}

fn seed(profile: &Path, check: bool) {
    assert!(fs::read_dir(profile).unwrap().next().is_none());
    let manager = Organizer::open(profile, false, check).unwrap();
    let writer = Writer::open(&manager, check).unwrap();
    let mut journal = writer.journal.lock().unwrap();
    assert!(journal.latest().unwrap().is_none());
    let repos = profile.parent().unwrap().join("repos");
    let path = repos.join("Atlas");
    let sibling = files(&repos.join("Garden"));
    let mut rows = Library::preview_family(&path, Some(&repos)).unwrap();
    assert_eq!(rows.len(), 1);
    let checkout = rows.remove(0);
    validate_location(profile, &checkout).unwrap();
    assert_eq!(checkout.path, path);
    assert_eq!(checkout.branch, "main");
    changes::settings::verify_member(&checkout).unwrap();
    let initial = guard::capture(&checkout).unwrap();
    assert_eq!(git(&path, &["log", "-1", "--format=%s"]), b"Start Atlas\n");
    assert_eq!(git(&path, &["rev-list", "--count", "HEAD"]), b"1\n");
    assert_eq!(git(&path, &["show", "HEAD:map.txt"]), b"base\n");
    assert_eq!(git(&path, &["show", ":map.txt"]), b"staged\n");
    assert_eq!(git(&path, &["show", ":extra.txt"]), b"old\n");
    assert_eq!(git(&path, &["show", ":guide.md"]), b"guide\n");
    assert_eq!(fs::read(path.join("map.txt")).unwrap(), b"working\n");
    assert_eq!(fs::read(path.join("extra.txt")).unwrap(), b"new\n");
    initial.recheck(&checkout).unwrap();

    record(&mut journal, &checkout, Sample::Stage);
    assert_eq!(git(&path, &["show", ":extra.txt"]), b"new\n");
    record(&mut journal, &checkout, Sample::Commit);
    assert_eq!(git(&path, &["show", "HEAD:map.txt"]), b"staged\n");
    assert_eq!(git(&path, &["show", "HEAD:extra.txt"]), b"old\n");
    assert_eq!(fs::read(path.join("map.txt")).unwrap(), b"working\n");

    // The third attempt stopped before dispatch. The fourth has no
    // persisted result and must stay unresolved across history reads.
    let before = files(&path);
    record(&mut journal, &checkout, Sample::Cancelled);
    record(&mut journal, &checkout, Sample::Unresolved);
    assert!(journal.latest().unwrap().unwrap().outcome.is_none());
    assert_eq!(journal.page(0, 4).unwrap().0, 4);
    assert_eq!(files(&path), before);
    assert_eq!(files(&repos.join("Garden")), sibling);
    assert!(!profile.join("workspace.json").try_exists().unwrap());
}

enum Sample {
    Stage,
    Commit,
    Cancelled,
    Unresolved,
}

fn record(journal: &mut Journal, checkout: &Checkout, sample: Sample) {
    let (action, name) = match sample {
        Sample::Stage => (Kind::Stage, "extra.txt"),
        Sample::Commit => (Kind::Commit, "map.txt"),
        Sample::Cancelled | Sample::Unresolved => (Kind::Commit, "guide.md"),
    };
    changes::settings::verify_member(checkout).unwrap();
    let held = guard::capture(checkout).unwrap();
    let index = preflight::index(checkout).unwrap();
    let head = held.tip().unwrap().to_owned();
    environment::verify_objects(&checkout.path, &AtomicBool::new(false)).unwrap();
    let id = Uuid::new_v4().to_string();
    let paths = vec![name.to_owned()];
    let stage = preflight::stage_input(checkout, &head, &paths);
    let commit = preflight::commit_input(checkout, &head, &paths, MESSAGE, Some(&id));
    let plan = match action {
        Kind::Stage => {
            let p = stage::preview(&stage).unwrap();
            assert!(p.review.blockers.is_empty() && p.review.overwrites.is_empty());
            assert!(p.review.matches_source_index(&index));
            assert_eq!(p.review.paths, paths);
            assert!(p.review.patch.contains("-old\n+new\n"));
            p.plan_id
        }
        Kind::Commit => {
            let p = local_commit::preview(&commit).unwrap();
            assert!(p.review.blockers.is_empty());
            assert_eq!(p.review.index_hash, index);
            assert_eq!(p.review.staged_paths, paths);
            if matches!(sample, Sample::Commit) {
                assert!(p.review.staged_diff.contains("-base\n+staged\n"));
                assert!(p.review.unstaged_diff.contains("-staged\n+working\n"));
                assert_eq!(p.review.remaining_staged, ["extra.txt", "guide.md"]);
            }
            p.plan_id
        }
    };
    journal
        .begin(&Intent {
            id: id.clone(),
            action,
            checkout: checkout.clone(),
            head: head.clone(),
            plan: plan.clone(),
            paths,
            index: index.clone(),
        })
        .unwrap();
    held.recheck(checkout).unwrap();
    assert_eq!(preflight::index(checkout).unwrap(), index);
    let proof = match sample {
        Sample::Unresolved => return,
        Sample::Cancelled => Proof::NotApplied,
        Sample::Stage => {
            let receipt = stage::execute_attempt(&stage, &plan, true, false, &id).unwrap();
            assert_eq!(receipt.previous_index, index);
            assert_eq!(receipt.staged_index, preflight::index(checkout).unwrap());
            assert_eq!(
                stage::reconcile_attempt(&stage, &plan, &id).unwrap(),
                receipt
            );
            Proof::Staged {
                index: receipt.staged_index,
            }
        }
        Sample::Commit => {
            let receipt = local_commit::execute_with_outcome(&commit, &plan, true).unwrap();
            let query = ReconcileInput {
                path: commit.path,
                git_dir: commit.git_dir,
                family: commit.family,
                instance: commit.instance,
                work_id: commit.work_id,
                branch: commit.branch,
                head,
                plan_id: plan,
            };
            assert_eq!(
                local_commit::reconcile_attempt(&query, &checkout.member_id).unwrap(),
                receipt
            );
            assert_eq!(preflight::index(checkout).unwrap(), index);
            Proof::Committed {
                commit: receipt.commit,
                tree: receipt.tree,
            }
        }
    };
    environment::verify_objects(&checkout.path, &AtomicBool::new(false)).unwrap();
    let result = ResultRecord { id, proof };
    journal.finish(&result.id, &result).unwrap();
}
