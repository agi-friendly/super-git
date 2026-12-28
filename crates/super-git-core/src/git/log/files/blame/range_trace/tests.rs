use super::*;
use crate::git::log::refs::Scope;
use crate::git::log::{read_desktop_log, LogRequest};
fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Trace Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TEMPLATE_DIR", "")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}
fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    git(t.path(), &["init", "-q", "-b", "main", "--template="]);
    t
}
fn commit(repo: &Path, message: &str) -> String {
    git(repo, &["add", "--all"]);
    git(repo, &["commit", "-qm", message]);
    git(repo, &["rev-parse", "HEAD"])
}
fn req(
    repo: &Path,
    path: &str,
    selection: Option<String>,
    first: usize,
    last: usize,
) -> TraceRequest {
    let page = read_desktop_log(LogRequest {
        path: repo.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: false,
        include_changes: false,
    })
    .unwrap();
    TraceRequest {
        query: RefRequest {
            path: page.path,
            git_dir: page.git_dir,
            family: page.family,
            instance: page.instance,
            selection: selection.or_else(|| page.head.clone()),
            head: page.head,
            branch: page.branch,
            scope: Scope {
                kind: "head".into(),
                name: None,
                snapshot: page.snapshot,
            },
            offset: 0,
        },
        member_id: page.member_id,
        token: encode(path.as_bytes()),
        range: LineRange { first, last },
    }
}
#[test]
fn actual_linear_exact_range_and_rename_boundary() {
    let t = fixture();
    let p = t.path();
    fs::write(p.join("old:길.txt"), "alpha\nrepeat\nrepeat\nzeta\n").unwrap();
    let root = commit(p, "root");
    git(p, &["mv", "old:길.txt", "new:길.txt"]);
    let renamed = commit(p, "rename");
    fs::write(p.join("new:길.txt"), "alpha\nrepeat\nchanged\nzeta\n").unwrap();
    let changed = commit(p, "change");
    fs::write(p.join("other"), "unrelated").unwrap();
    let later = commit(p, "later");
    let index = fs::read(p.join(".git/index")).unwrap();
    fs::write(p.join("new:길.txt"), "dirty").unwrap();
    let result = inspect(req(p, "new:길.txt", Some(changed.clone()), 2, 3)).unwrap();
    assert!(result.available);
    assert_eq!(result.boundary, Some(Boundary::PathIntroduction));
    assert_eq!(
        result.changes,
        vec![
            Edge {
                revision: changed.clone(),
                parent: Some(renamed.clone())
            },
            Edge {
                revision: renamed.clone(),
                parent: Some(root.clone())
            },
        ]
    );
    // Independent ordinary Git oracle. A pure rename is treated as a path
    // introduction by --no-renames; no old-path line ancestry is claimed.
    let oracle = git(
        p,
        &[
            "log",
            "--no-patch",
            "--no-renames",
            "--format=%H %P",
            "-L",
            "2,3:new:길.txt",
            &changed,
        ],
    );
    assert_eq!(oracle, format!("{changed} {renamed}\n{renamed} {root}"));
    assert!(!result
        .changes
        .iter()
        .any(|edge| edge.revision == later || edge.revision == root));
    assert!(result
        .notice
        .contains("Rename/copy ancestry is not followed"));
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(p.join("new:길.txt")).unwrap(), b"dirty");
    let initial = inspect(req(p, "old:길.txt", Some(root.clone()), 2, 3)).unwrap();
    assert_eq!(initial.boundary, Some(Boundary::RootCommit));
    assert_eq!(
        initial.changes,
        vec![Edge {
            revision: root,
            parent: None
        }]
    );
    assert!(inspect(req(p, "new:길.txt", None, 1, 99)).is_err());
}
#[test]
fn actual_merge_refused_even_when_git_line_log_would_hide_merge() {
    let t = fixture();
    let p = t.path();
    fs::write(p.join("file"), "alpha\nbeta\ngamma\n").unwrap();
    commit(p, "root");
    git(p, &["switch", "-qc", "side"]);
    fs::write(p.join("file"), "alpha\nside\ngamma\n").unwrap();
    commit(p, "side");
    git(p, &["switch", "-q", "main"]);
    fs::write(p.join("other"), "other").unwrap();
    commit(p, "main");
    git(p, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let result = inspect(req(p, "file", None, 2, 2)).unwrap();
    assert!(!result.available);
    assert!(result.changes.is_empty());
    assert!(result.notice.contains("non-linear"));
    let mut bad = req(p, "file", None, 1, 1);
    bad.member_id.push('x');
    assert!(inspect(bad).is_err());
}
#[test]
fn historical_blob_budget_refuses_small_selected_file_with_oversize_ancestor() {
    let t = fixture();
    let p = t.path();
    fs::write(p.join("file"), vec![b'x'; MAX_HISTORICAL_BLOB as usize + 1]).unwrap();
    commit(p, "large");
    fs::write(p.join("file"), "small now\n").unwrap();
    commit(p, "small");
    assert!(inspect(req(p, "file", None, 1, 1)).is_err());
}
#[test]
fn machine_chain_and_trace_rows_fail_closed() {
    let ids = (0..201)
        .map(|i| format!("{:040x}", i + 1))
        .collect::<Vec<_>>();
    let chain = ids
        .iter()
        .enumerate()
        .map(|(i, id)| format!("{} {}\n", id, ids.get(i + 1).map_or("", String::as_str)))
        .collect::<String>();
    assert!(linear_chain(chain.as_bytes(), &ids[0]).unwrap().is_none());
    let chain = format!("{} {}\n{} \n", ids[0], ids[1], ids[1]);
    let chain = linear_chain(chain.as_bytes(), &ids[0]).unwrap().unwrap();
    let malformed = format!("{} {}\n", ids[0], ids[2]);
    assert!(trace_rows(malformed.as_bytes(), &chain).is_err());
    let malformed = format!("{} \n{} {}\n", ids[1], ids[0], ids[1]);
    assert!(trace_rows(malformed.as_bytes(), &chain).is_err());
    let too_large = format!("{} blob {}\n", ids[0], MAX_HISTORICAL_BLOB + 1);
    assert!(object_sizes(too_large.as_bytes(), 40).is_err());
}

#[test]
fn path_type_change_is_explicit_boundary_not_link_ancestry() {
    use std::os::unix::fs::symlink;
    let t = fixture();
    let p = t.path();
    fs::write(p.join("outside"), "stored text\n").unwrap();
    symlink("outside", p.join("file")).unwrap();
    let root = commit(p, "link");
    fs::remove_file(p.join("file")).unwrap();
    fs::write(p.join("file"), "outside\nnew text\n").unwrap();
    let regular = commit(p, "regular");
    let result = inspect(req(p, "file", None, 1, 2)).unwrap();
    assert!(result.available);
    assert_eq!(result.boundary, Some(Boundary::TypeChange));
    assert_eq!(
        result.changes,
        vec![Edge {
            revision: regular,
            parent: Some(root)
        }]
    );
}
