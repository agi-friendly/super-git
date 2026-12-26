use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tempfile::TempDir;

use super::super::{bare, check_integrity, git, pack_files, private_directory};
use super::prepare;

fn fixture() -> (TempDir, PathBuf, PathBuf) {
    let root = private_directory(&fs::canonicalize(std::env::temp_dir()).unwrap()).unwrap();
    let common = root.path().join("client/.git");
    let baseline = root.path().join("baseline.git");
    bare(&common, "private").unwrap();
    (root, common, baseline)
}

fn run(repo: &Path, args: &[&str], input: &[u8]) -> String {
    let mut child = git(repo)
        .args([
            "-c",
            "user.name=Example",
            "-c",
            "user.email=demo@example.invalid",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{args:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn commit(repo: &Path, contents: &str, parent: Option<&str>) -> String {
    let blob = run(repo, &["hash-object", "-w", "--stdin"], contents.as_bytes());
    let entry = format!("100644 blob {blob}\tfile\n");
    let tree = run(repo, &["mktree"], entry.as_bytes());
    let mut args = vec!["commit-tree", &tree, "-m", "Example"];
    if let Some(parent) = parent {
        args.extend(["-p", parent]);
    }
    run(repo, &args, &[])
}

fn inventory(repo: &Path) -> BTreeSet<String> {
    run(
        repo,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
        &[],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

#[test]
fn includes_exactly_the_tip_closures_even_when_private_work_shares_a_pack() {
    let (_root, common, baseline) = fixture();
    let shared = commit(&common, "shared", None);
    let prefix = "same line\n".repeat(2000);
    let first = commit(&common, &format!("{prefix}first"), Some(&shared));
    let second = commit(&common, &format!("{prefix}second"), Some(&shared));
    let private = commit(&common, &format!("{prefix}private"), Some(&first));
    for (name, oid) in [
        ("refs/heads/private", &private),
        ("refs/remotes/origin/first", &first),
        ("refs/remotes/origin/second", &second),
    ] {
        run(&common, &["update-ref", name, oid], &[]);
    }
    run(
        &common,
        &["tag", "-a", "private-tag", "-m", "Local only", &first],
        &[],
    );
    run(&common, &["repack", "-ad"], &[]);
    let refs = run(&common, &["show-ref"], &[]);
    let before = inventory(&common);
    let expected = run(
        &common,
        &[
            "rev-list",
            "--objects",
            "--no-object-names",
            &first,
            &second,
            "--",
        ],
        &[],
    )
    .lines()
    .map(str::to_owned)
    .collect::<BTreeSet<_>>();
    assert!(expected.len() < before.len());
    prepare(&common, &[first.clone(), second], &baseline).unwrap();
    assert_eq!(refs, run(&common, &["show-ref"], &[]));
    assert_eq!(before, inventory(&common));
    // A source moved out of the way must not affect access to this copy.
    fs::rename(&common, common.with_file_name("moved")).unwrap();
    assert_eq!(run(&baseline, &["rev-parse", "HEAD"], &[]), first);
    assert_eq!(inventory(&baseline), expected);
    assert!(!baseline.join("objects/info/alternates").exists());
    let files = pack_files(&baseline.join("objects/pack")).unwrap();
    // Both nearly identical blobs must count in full against the size limit.
    assert!(fs::metadata(&files[0]).unwrap().len() >= 2 * prefix.len() as u64);
    for path in files {
        assert_eq!(fs::metadata(path).unwrap().nlink(), 1);
    }
    check_integrity(&baseline, true).unwrap();
}

#[test]
fn only_complete_commit_ids_can_seed_a_private_baseline() {
    let (_root, common, baseline) = fixture();
    let base = commit(&common, "base", None);
    let blob = run(&common, &["rev-parse", &format!("{base}:file")], &[]);
    for ids in [
        vec![],
        vec![base.clone(); 5],
        vec!["--all".into()],
        vec![base[..12].into()],
        vec![format!("{base}\n--all")],
        vec!["f".repeat(40)],
        vec![blob],
    ] {
        assert!(prepare(&common, &ids, &baseline).is_err());
        assert!(!baseline.exists());
    }
    fs::create_dir(&baseline).unwrap();
    fs::write(baseline.join("keep"), "untouched").unwrap();
    assert!(prepare(&common, &[base], &baseline).is_err());
    assert_eq!(fs::read(baseline.join("keep")).unwrap(), b"untouched");
}

#[test]
fn refuses_substituted_shallow_and_partial_history() {
    let (_root, common, baseline) = fixture();
    let base = commit(&common, "base", None);
    let tip = commit(&common, "tip", Some(&base));
    let ids = [tip.clone()];
    for name in [
        "shallow",
        "info/grafts",
        "objects/info/alternates",
        "objects/pack/partial.promisor",
    ] {
        let path = common.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &base).unwrap();
        assert!(prepare(&common, &ids, &baseline).is_err());
        fs::remove_file(path).unwrap();
    }
    run(&common, &["config", "remote.origin.promisor", "true"], &[]);
    assert!(prepare(&common, &ids, &baseline).is_err());
    run(
        &common,
        &["config", "--unset", "remote.origin.promisor"],
        &[],
    );
    run(
        &common,
        &["update-ref", &format!("refs/replace/{tip}"), &base],
        &[],
    );
    assert!(prepare(&common, &ids, &baseline).is_err());
    assert!(!baseline.exists());
}

#[test]
fn missing_or_corrupt_ancestor_never_leaves_a_usable_baseline() {
    let (_root, common, baseline) = fixture();
    let base = commit(&common, "base", None);
    let ids = [commit(&common, "tip", Some(&base))];
    let path = common.join("objects").join(&base[..2]).join(&base[2..]);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&path, b"corrupt").unwrap();
    assert!(prepare(&common, &ids, &baseline).is_err());
    fs::remove_file(path).unwrap();
    assert!(prepare(&common, &ids, &baseline).is_err());
    assert!(!baseline.exists());
}
