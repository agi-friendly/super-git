mod ordinary_cases;
mod ordinary_diff;

use super::*;
use crate::git::log::{read_desktop_log, refs::Scope, LogRequest};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

fn output(repo: &Path, args: &[&str], input: Option<&[u8]>) -> Vec<u8> {
    let mut child = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(data) = input {
        child.stdin.take().unwrap().write_all(data).unwrap();
    }
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    result.stdout
}

fn git(repo: &Path, args: &[&str]) -> String {
    String::from_utf8(output(repo, args, None))
        .unwrap()
        .trim_end()
        .into()
}

fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main", "--template="]);
    d
}

fn commit(repo: &Path, message: &str) -> String {
    git(repo, &["add", "--all"]);
    git(repo, &["commit", "-qm", message]);
    git(repo, &["rev-parse", "HEAD"])
}

fn grants(repo: &Path, source: usize, selections: &[&str]) -> Vec<Grant> {
    let page = read_desktop_log(LogRequest {
        path: repo.into(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: false,
        include_changes: false,
    })
    .unwrap();
    let query = RefRequest {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        head: page.head,
        branch: page.branch,
        scope: Scope {
            kind: "head".into(),
            name: None,
            snapshot: page.snapshot,
        },
        offset: 0,
        selection: None,
    };
    selections
        .iter()
        .map(|sha| {
            let mut query = query.clone();
            query.selection = Some((*sha).into());
            Grant {
                source,
                member_id: page.member_id.clone(),
                query,
            }
        })
        .collect()
}

fn oracle(repo: &Path, parent: Option<&str>, commit: &str) -> BTreeMap<Vec<u8>, Kind> {
    let raw = output(
        repo,
        &[
            "diff-tree",
            "-r",
            "--no-commit-id",
            "--name-status",
            "-z",
            "--find-renames=100%",
            parent.unwrap_or("--root"),
            commit,
            "--",
        ],
        None,
    );
    let mut result = BTreeMap::new();
    if let Some(raw) = raw.strip_suffix(&[0]) {
        let mut fields = raw.split(|b| *b == 0);
        while let Some(status) = fields.next() {
            let path = fields.next().unwrap().to_vec();
            let kind = match status {
                b"A" => Kind::Added,
                b"D" => Kind::Deleted,
                b"M" => Kind::Modified,
                b"T" => Kind::TypeChanged,
                b"R100" => {
                    result.insert(path, Kind::RenamedFrom);
                    result.insert(fields.next().unwrap().to_vec(), Kind::RenamedTo);
                    continue;
                }
                _ => panic!("unknown oracle status {status:?}"),
            };
            result.insert(path, kind);
        }
    }
    result
}

fn check_oracle(report: &Report, index: usize, repo: &Path) {
    let selected = &report.selected[index];
    let expected = oracle(repo, selected.parent.as_deref(), &selected.commit);
    let actual = report
        .rows
        .iter()
        .flat_map(|row| {
            row.changes
                .iter()
                .filter(move |event| event.selected == index)
                .map(move |event| (super::super::decode(&row.token).unwrap(), event.kind))
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(actual, expected);
}

#[test]
fn sparse_union_renames_deletes_root_unicode_and_identical_sha_distinct_sources() {
    let d = setup();
    let repo = d.path();
    fs::create_dir(repo.join("dir")).unwrap();
    fs::write(repo.join("dir/길.txt"), b"original").unwrap();
    fs::write(repo.join("same"), b"base").unwrap();
    let root = commit(repo, "root");
    fs::write(repo.join("not-selected"), b"only omitted").unwrap();
    let _omitted = commit(repo, "omit");
    fs::rename(repo.join("dir/길.txt"), repo.join("renamed")).unwrap();
    fs::write(repo.join("same"), b"edit").unwrap();
    let selected = commit(repo, "rename edit");
    fs::remove_file(repo.join("renamed")).unwrap();
    let deleted = commit(repo, "delete");
    let clone = tempfile::tempdir().unwrap();
    git(
        clone.path(),
        &["clone", "-q", "--no-hardlinks", repo.to_str().unwrap(), "."],
    );
    let mut choices = grants(repo, 1, &[&root, &selected, &deleted]);
    choices.extend(grants(clone.path(), 2, &[&selected]));
    let index = fs::read(repo.join(".git/index")).unwrap();
    fs::write(repo.join("same"), b"working").unwrap();
    let report = inspect(Request { selected: choices }, || false).unwrap();
    for i in 0..4 {
        check_oracle(&report, i, if i == 3 { clone.path() } else { repo });
    }
    assert!(!report.rows.iter().any(|r| r.label == "not-selected"));
    assert_eq!(report.rows.iter().filter(|r| r.label == "same").count(), 2);
    assert_eq!(
        report
            .rows
            .iter()
            .find(|r| r.source == 1 && r.label == "renamed")
            .unwrap()
            .changes
            .len(),
        2
    );
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(repo.join("same")).unwrap(), b"working");
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), deleted);
}

#[test]
fn merge_first_parent_explicit_and_sparse_branch_rows() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("base"), b"root").unwrap();
    let root = commit(repo, "root");
    git(repo, &["checkout", "-qb", "feature"]);
    fs::write(repo.join("feature"), b"feature").unwrap();
    let feature = commit(repo, "feature");
    git(repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("main"), b"main").unwrap();
    let main = commit(repo, "main");
    git(repo, &["merge", "-q", "--no-ff", "feature", "-m", "Merge"]);
    let merge = git(repo, &["rev-parse", "HEAD"]);
    let report = inspect(
        Request {
            selected: grants(repo, 0, &[&feature, &root, &merge]),
        },
        || false,
    )
    .unwrap();
    assert_eq!(report.selected[2].parent.as_deref(), Some(main.as_str()));
    assert_eq!(report.selected[2].parent_number, Some(1));
    assert_eq!(report.selected[2].parent_count, 2);
    for i in 0..3 {
        check_oracle(&report, i, repo);
    }
    assert!(!report.rows.iter().any(|row| row.label == "main"));
}

#[test]
fn reject_duplicates_unselected_stale_and_cancelled() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("file"), b"one").unwrap();
    let head = commit(repo, "initial");
    let g = grants(repo, 1, &[&head]).remove(0);
    assert!(inspect(
        Request {
            selected: vec![g.clone(), g.clone()]
        },
        || false
    )
    .is_err());
    let mut wrong = g.clone();
    wrong.query.selection = Some(git(
        repo,
        &["commit-tree", "HEAD^{tree}", "-m", "Unreferenced"],
    ));
    assert!(inspect(
        Request {
            selected: vec![wrong]
        },
        || false
    )
    .is_err());
    let mut wrong = g.clone();
    wrong.member_id = "a".repeat(64);
    assert!(inspect(
        Request {
            selected: vec![wrong]
        },
        || false
    )
    .is_err());
    assert!(inspect(
        Request {
            selected: vec![g.clone()]
        },
        || true
    )
    .is_err());
    let calls = AtomicUsize::new(0);
    assert!(inspect(
        Request {
            selected: vec![g.clone()]
        },
        || calls.fetch_add(1, Ordering::Relaxed) > 4
    )
    .is_err());
    fs::write(repo.join("file"), b"new").unwrap();
    commit(repo, "new");
    assert!(inspect(Request { selected: vec![g] }, || false).is_err());
}

#[test]
fn invalid_utf8_git_tree_and_literal_controls_are_lossless() {
    let d = setup();
    let repo = d.path();
    let oid = String::from_utf8(output(
        repo,
        &["hash-object", "-w", "--stdin"],
        Some(b"content"),
    ))
    .unwrap();
    let mut tree = format!("100644 blob {}\t", oid.trim()).into_bytes();
    tree.extend(b"\xff\tfile\0");
    let tree = String::from_utf8(output(repo, &["mktree", "-z"], Some(&tree))).unwrap();
    let sha = git(repo, &["commit-tree", tree.trim(), "-m", "Raw path"]);
    git(repo, &["update-ref", "refs/heads/main", &sha]);
    let report = inspect(
        Request {
            selected: grants(repo, 0, &[&sha]),
        },
        || false,
    )
    .unwrap();
    check_oracle(&report, 0, repo);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].token, "ff0966696c65");
    assert_eq!(report.rows[0].label, "\\xff\\tfile");
}

#[test]
fn raw_parser_rejects_malformed_paths_status_and_bounds() {
    let oid = "a".repeat(40);
    let null = "0".repeat(40);
    let header = format!(":000000 100644 {null} {oid} A\0");
    let mut raw = header.as_bytes().to_vec();
    raw.extend(b"../bad\0");
    assert!(parse(&raw, 40).is_err());
    let mut raw = header.as_bytes().to_vec();
    raw.extend(b"valid");
    assert!(parse(&raw, 40).is_err());
    let mut raw = Vec::new();
    for i in 0..=MAX_EVENTS {
        raw.extend(header.as_bytes());
        raw.extend(format!("file{i}\0").as_bytes());
    }
    assert!(parse(&raw, 40).is_err());
    let bad = format!(":100644 100644 {oid} {oid} X\0file\0");
    assert!(parse(bad.as_bytes(), 40).is_err());
}

fn selected_diff(repo: &Path, picks: &[&str], path: &[u8]) -> diff::View {
    diff::read(
        diff::Query {
            selection: Request {
                selected: grants(repo, 0, picks),
            },
            source: 0,
            token: encode(path),
        },
        || false,
    )
    .unwrap()
}

#[test]
fn contiguous_accumulated_diff_exact_endpoints_and_revert() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("file"), b"first\n").unwrap();
    let first = commit(repo, "first");
    fs::write(repo.join("file"), b"middle\n").unwrap();
    let middle = commit(repo, "middle");
    fs::write(repo.join("file"), b"last\n").unwrap();
    let last = commit(repo, "last");
    let diff::View::Accumulated {
        base,
        revision,
        selected,
        no_net_changes,
        text,
        ..
    } = selected_diff(repo, &[&last, &middle], b"file")
    else {
        panic!()
    };
    assert_eq!(base.as_deref(), Some(first.as_str()));
    assert_eq!(revision, last);
    assert_eq!(
        selected
            .iter()
            .map(|s| s.commit.as_str())
            .collect::<Vec<_>>(),
        vec![&middle, &last]
    );
    assert!(!no_net_changes);
    let oracle = output(
        repo,
        &[
            "diff",
            "--full-index",
            "--no-renames",
            &first,
            &last,
            "--",
            "file",
        ],
        None,
    );
    assert_eq!(text.unwrap().as_bytes(), oracle);
    let diff::View::Accumulated {
        base,
        no_net_changes,
        text,
        ..
    } = selected_diff(repo, &[&first, &middle, &last], b"file")
    else {
        panic!()
    };
    assert!(base.is_none());
    assert!(!no_net_changes);
    assert!(text.unwrap().contains("+last"));
    fs::write(repo.join("file"), b"first\n").unwrap();
    let revert = commit(repo, "revert");
    let diff::View::Accumulated {
        no_net_changes,
        text,
        ..
    } = selected_diff(repo, &[&middle, &last, &revert], b"file")
    else {
        panic!()
    };
    assert!(no_net_changes && text.is_none());
    // Two selected commits: A introduces an edit, B reverts A. Preserve
    // both touches in the union even though the accumulated patch is empty.
    fs::write(repo.join("file"), b"change\n").unwrap();
    let a = commit(repo, "A");
    fs::write(repo.join("file"), b"first\n").unwrap();
    let b = commit(repo, "Revert A");
    let union = inspect(
        Request {
            selected: grants(repo, 0, &[&a, &b]),
        },
        || false,
    )
    .unwrap();
    assert_eq!(union.rows.len(), 1);
    assert_eq!(union.rows[0].changes.len(), 2);
    assert!(matches!(
        selected_diff(repo, &[&a, &b], b"file"),
        diff::View::Accumulated {
            no_net_changes: true,
            text: None,
            ..
        }
    ));
}

#[test]
fn sparse_and_rename_selected_diffs_are_separate_verified_edges() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("file"), b"first\n").unwrap();
    let first = commit(repo, "first");
    fs::write(repo.join("file"), b"omitted\n").unwrap();
    let _omitted = commit(repo, "omitted");
    fs::write(repo.join("file"), b"last\n").unwrap();
    let last = commit(repo, "last");
    let diff::View::Separate { edges, reason, .. } = selected_diff(repo, &[&first, &last], b"file")
    else {
        panic!()
    };
    assert!(reason.contains("not one contiguous"));
    assert_eq!(edges.len(), 2);
    assert!(edges[0].text.as_deref().unwrap().contains("+first"));
    assert!(edges[1]
        .text
        .as_deref()
        .unwrap()
        .contains("-omitted\n+last"));
    fs::rename(repo.join("file"), repo.join("other")).unwrap();
    let renamed = commit(repo, "rename");
    let diff::View::Separate { edges, reason, .. } =
        selected_diff(repo, &[&last, &renamed], b"other")
    else {
        panic!()
    };
    assert!(reason.contains("Renamed"));
    assert_eq!(edges.len(), 1);
    assert_eq!(
        edges[0].counterpart.as_deref(),
        Some(encode(b"file").as_str())
    );
    assert!(edges[0]
        .text
        .as_deref()
        .unwrap()
        .contains("rename from file\nrename to other"));
}

#[test]
fn selected_diff_rejects_unrelated_path_and_cross_repo_never_combines() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("file"), b"one\n").unwrap();
    let first = commit(repo, "first");
    fs::write(repo.join("file"), b"two\n").unwrap();
    let second = commit(repo, "second");
    let clone = tempfile::tempdir().unwrap();
    git(
        clone.path(),
        &["clone", "-q", "--no-hardlinks", repo.to_str().unwrap(), "."],
    );
    let mut picks = grants(repo, 0, &[&first, &second]);
    picks.extend(grants(clone.path(), 1, &[&second]));
    let query = diff::Query {
        selection: Request { selected: picks },
        source: 0,
        token: encode(b"file"),
    };
    assert!(
        matches!(diff::read(query.clone(),||false).unwrap(),diff::View::Separate{edges,..} if edges.len()==2)
    );
    let mut wrong = query.clone();
    wrong.token = encode(b"not selected");
    assert!(diff::read(wrong, || false).is_err());
    assert!(diff::read(query, || true).is_err());
}

#[test]
fn sha256_root_range_and_type_change_are_verified() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path();
    git(
        repo,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--template=",
            "--object-format=sha256",
        ],
    );
    fs::write(repo.join("file"), b"target\n").unwrap();
    let first = commit(repo, "first");
    fs::remove_file(repo.join("file")).unwrap();
    std::os::unix::fs::symlink("target", repo.join("file")).unwrap();
    let last = commit(repo, "type change");
    let report = inspect(
        Request {
            selected: grants(repo, 0, &[&first, &last]),
        },
        || false,
    )
    .unwrap();
    check_oracle(&report, 0, repo);
    check_oracle(&report, 1, repo);
    assert_eq!(report.rows[0].changes[1].kind, Kind::TypeChanged);
    let diff::View::Accumulated {
        base,
        revision,
        text,
        ..
    } = selected_diff(repo, &[&first, &last], b"file")
    else {
        panic!()
    };
    assert!(base.is_none());
    assert_eq!(revision, last);
    assert!(text.unwrap().contains("new file mode 120000"));
}
