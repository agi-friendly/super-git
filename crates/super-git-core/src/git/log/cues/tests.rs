use std::fs;
use std::path::Path;
use std::process::Command;

use super::*;

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(path)
        .args([
            "-c",
            "user.name=Demo",
            "-c",
            "user.email=demo@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TEMPLATE_DIR", "")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

fn setup() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "-b", "main"]);
    fs::create_dir(repo.join("app")).unwrap();
    for name in [
        "app/a", "app/b", "app/c", "app/d", "app/e", "app/f", "apple",
    ] {
        fs::write(repo.join(name), name).unwrap();
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Initial"]);
    dir
}

fn query(repo: &Path, shas: Vec<String>) -> CuesRequest {
    let page = read_log(LogRequest {
        path: repo.to_owned(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .unwrap();
    CuesRequest {
        path: page.path,
        git_dir: page.git_dir,
        family: page.family,
        instance: page.instance,
        member_id: Some(page.member_id),
        head: page.head.unwrap(),
        branch: None,
        scope: None,
        upstream: None,
        upstream_tip: None,
        offset: 0,
        shas,
        prefixes: vec!["app/".into(), "app/a".into(), "app".into()],
    }
}

#[test]
fn batched_root_empty_and_merge_keep_order_and_count_each_path_once() {
    let temp = setup();
    let repo = temp.path();
    let root = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["commit", "--allow-empty", "-qm", "Empty"]);
    let empty = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["switch", "-qc", "side"]);
    git(repo, &["mv", "app/a", "moved"]);
    fs::write(repo.join("app/탭\t줄\n바꿈"), "odd").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "Move"]);
    git(repo, &["switch", "-q", "main"]);
    git(repo, &["rm", "app/f"]);
    git(repo, &["commit", "-qm", "Main change"]);
    git(repo, &["merge", "-q", "--no-ff", "-m", "Merge", "side"]);
    let merge = git(repo, &["rev-parse", "HEAD"]);

    let input = query(repo, vec![empty.clone(), merge.clone(), root.clone()]);
    let index = fs::read(input.git_dir.join("index")).unwrap();
    git(repo, &["config", "diff.external", "touch unwanted"]);
    git(repo, &["config", "diff.demo.textconv", "touch unwanted"]);
    git(repo, &["config", "filter.demo.clean", "touch unwanted"]);
    fs::write(repo.join(".gitattributes"), "* filter=demo diff=demo\n").unwrap();
    fs::write(repo.join("app/b"), "Local").unwrap();
    let rows = inspect(input.clone()).unwrap().rows;
    assert!(rows.iter().all(|row| row.error.is_none()), "{rows:?}");
    assert_eq!(
        rows.iter().map(|row| &row.sha).collect::<Vec<_>>(),
        [&empty, &merge, &root]
    );
    assert!(rows[0].matches.is_empty());
    assert_eq!(rows[1].matches, ["app/a", "app/탭\t줄\n바꿈"]);
    assert_eq!(rows[2].matched_count, 6);
    assert_eq!(rows[2].matches, ["app/a", "app/b", "app/c", "app/d"]);
    assert!(!repo.join("unwanted").exists());
    assert_eq!(fs::read(input.git_dir.join("index")).unwrap(), index);
}

#[test]
fn only_requested_page_members_and_complete_current_tips_are_accepted() {
    let temp = setup();
    let repo = temp.path();
    let root = git(repo, &["rev-parse", "HEAD"]);
    let mut tip = root.clone();
    for i in 0..100 {
        tip = git(
            repo,
            &[
                "commit-tree",
                "HEAD^{tree}",
                "-p",
                &tip,
                "-m",
                &format!("Page {i}"),
            ],
        );
    }
    git(repo, &["update-ref", "HEAD", &tip, &root]);
    let mut input = query(repo, vec![root]);
    assert!(inspect(input.clone()).is_err());
    input.offset = 100;
    assert_eq!(inspect(input.clone()).unwrap().rows[0].matched_count, 6);
    assert!(inspect(CuesRequest {
        shas: vec![tip],
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        offset: 1,
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        instance: "other".into(),
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        git_dir: repo.to_owned(),
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        head: "e".repeat(40),
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        shas: vec!["HEAD".into()],
        ..input
    })
    .is_err());
}

#[test]
fn incoming_requires_the_exact_ref_and_both_tips() {
    let temp = setup();
    let repo = temp.path();
    let head = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["switch", "-qc", "supply"]);
    git(repo, &["rm", "app/e"]);
    git(repo, &["commit", "-qm", "Remove"]);
    let tip = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["switch", "-q", "main"]);
    git(repo, &["branch", "--set-upstream-to=supply", "main"]);
    let mut input = query(repo, vec![tip.clone()]);
    assert!(inspect(input.clone()).is_err());
    input.upstream = Some("refs/heads/supply".into());
    assert!(inspect(input.clone()).is_err());
    input.upstream_tip = Some(tip.clone());
    assert_eq!(inspect(input.clone()).unwrap().rows[0].matches, ["app/e"]);
    assert!(inspect(CuesRequest {
        member_id: None,
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        shas: vec![head],
        ..input.clone()
    })
    .is_err());
    assert!(inspect(CuesRequest {
        offset: 100,
        ..input.clone()
    })
    .is_err());
    let new = git(
        repo,
        &["commit-tree", "supply^{tree}", "-p", &tip, "-m", "Next"],
    );
    git(repo, &["update-ref", "refs/heads/supply", &new, &tip]);
    assert!(inspect(input).is_err());
}

#[test]
fn prefix_validation_is_literal_and_component_bounded() {
    let temp = setup();
    let repo = temp.path();
    let mut input = query(repo, vec![git(repo, &["rev-parse", "HEAD"])]);
    for bad in [
        "",
        "/",
        "/root",
        "app//",
        "..",
        "app/../b",
        "./a",
        "a//b",
        "app\t",
        "app\n",
        "app\\dir",
        "app/*",
        "(?i)app",
        "^[a]",
        "C:/tmp",
        &"x".repeat(257),
    ] {
        input.prefixes = vec![bad.into()];
        assert!(validate(&input).is_err(), "{bad:?}");
    }
    input.prefixes = vec!["app".into(); 17];
    assert!(validate(&input).is_err());
    input.prefixes = vec!["APP".into(), "ap".into()];
    let row = inspect(input.clone()).unwrap().rows.remove(0);
    assert_eq!(row.matched_count, 0);
    assert_eq!(row.error, None);
    input.shas.push(input.shas[0].clone());
    assert!(validate(&input).is_err());
}

#[test]
fn unreadable_or_oversized_paths_cannot_produce_a_partial_match() {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let header = format!(":100644 100644 {a} {b} M\0");
    let batch = [a.clone(), b.clone()];
    for path in [vec![255], vec![b'a'; 4097]] {
        let mut bytes = format!("{a}\0{header}app/a\0{header}").into_bytes();
        bytes.extend(path);
        bytes.extend(format!("\0{b}\0{header}app/b\0").as_bytes());
        let result = parse(&bytes, &batch, &["app"]).unwrap();
        assert!(result[0].error.is_some());
        assert_eq!(result[0].matched_count, 0);
        assert!(result[0].matches.is_empty());
        assert_eq!(result[1].matches, ["app/b"]);
        bytes.pop();
        assert!(parse(&bytes, &batch, &["app"]).is_err());
    }
    let mut bytes = format!("{a}\0").into_bytes();
    while bytes.len() <= MAX_ROW + 1024 {
        bytes.extend(format!("{header}app/file-{}\0", bytes.len()).as_bytes());
    }
    bytes.extend(format!("{b}\0").as_bytes());
    let result = parse(&bytes, &batch, &["app"]).unwrap();
    assert!(result[0].error.is_some());
    assert_eq!(result[1].error, None);
}

#[test]
fn shallow_boundaries_are_not_synthetic_root_additions() {
    let temp = setup();
    let repo = temp.path();
    git(repo, &["commit", "--allow-empty", "-qm", "Boundary"]);
    let head = git(repo, &["rev-parse", "HEAD"]);
    let input = query(repo, vec![head.clone()]);
    fs::write(input.git_dir.join("shallow"), format!("{head}\n")).unwrap();
    let row = inspect(input).unwrap().rows.remove(0);
    assert!(row.error.is_some());
    assert!(row.matches.is_empty());
}

#[test]
fn grafted_parent_never_marks_unchanged_paths_as_added() {
    let temp = setup();
    let repo = temp.path();
    git(repo, &["config", "advice.graftFileDeprecated", "false"]);
    git(repo, &["commit", "--allow-empty", "-qm", "No actual edit"]);
    let sha = git(repo, &["rev-parse", "HEAD"]);
    let input = query(repo, vec![sha.clone()]);
    let row = inspect(input.clone()).unwrap().rows.remove(0);
    assert!(row.matches.is_empty() && row.error.is_none());
    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(repo.join(".git/info/grafts"), format!("{sha}\n")).unwrap();
    let row = inspect(input).unwrap().rows.remove(0);
    assert!(row.matches.is_empty() && row.error.is_some());
}

fn ref_query(mut input: CuesRequest, name: Option<&str>) -> CuesRequest {
    let mut scope = Scope {
        kind: if name.is_some() { "ref" } else { "all" }.into(),
        name: name.map(str::to_owned),
        snapshot: None,
    };
    let page = refs::read(RefRequest {
        path: input.path.clone(),
        git_dir: input.git_dir.clone(),
        family: input.family.clone(),
        instance: input.instance.clone(),
        head: (!input.head.is_empty()).then(|| input.head.clone()),
        branch: input.branch.clone(),
        scope: scope.clone(),
        offset: 0,
        selection: None,
    })
    .unwrap();
    scope.snapshot = Some(page.snapshot);
    input.scope = Some(scope);
    input
}

#[test]
fn named_cues_require_the_exact_current_snapshot_and_exclude_incoming_filters() {
    let temp = setup();
    let repo = temp.path();
    git(repo, &["switch", "-qc", "side"]);
    git(repo, &["rm", "app/f"]);
    git(repo, &["commit", "-qm", "Only side"]);
    let side = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["switch", "-q", "main"]);
    git(repo, &["branch", "--set-upstream-to=side"]);
    let mut input = query(repo, vec![side.clone()]);
    input.branch = Some("main".into());
    let scoped = ref_query(input.clone(), Some("refs/heads/side"));
    assert_eq!(inspect(scoped.clone()).unwrap().rows[0].matches, ["app/f"]);
    assert!(inspect(ref_query(input.clone(), Some("refs/heads/main"))).is_err());
    let mut mixed = scoped.clone();
    mixed.upstream = Some("refs/heads/side".into());
    mixed.upstream_tip = Some(side);
    assert!(inspect(mixed).is_err());
    let mut incomplete = scoped.clone();
    incomplete.scope.as_mut().unwrap().snapshot = None;
    assert!(inspect(incomplete).is_err());
    // Moving a branch can leave the selected SHA on the same page.
    let next = git(
        repo,
        &["commit-tree", "side^{tree}", "-p", "side", "-m", "Next"],
    );
    git(repo, &["update-ref", "refs/heads/side", &next]);
    assert!(inspect(scoped).is_err());
    assert!(inspect(ref_query(input, Some("refs/heads/side"))).is_ok());
}

#[test]
fn only_scoped_cues_accept_an_unborn_head() {
    let temp = setup();
    let repo = temp.path();
    let mut input = query(repo, vec![git(repo, &["rev-parse", "HEAD"])]);
    git(repo, &["switch", "--orphan", "new"]);
    input.head.clear();
    assert!(inspect(input.clone()).is_err());
    input.branch = Some("new".into());
    let result = inspect(ref_query(input, None)).unwrap();
    assert_eq!(result.rows[0].matched_count, 6);
}
