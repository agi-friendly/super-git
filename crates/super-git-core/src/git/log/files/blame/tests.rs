use super::*;
use crate::git::log::refs::Scope;
use crate::git::log::{read_desktop_log, LogRequest};

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Blame Fixture",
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
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
fn fixture() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-q", "-b", "main"]);
    temp
}
fn req(
    repo: &Path,
    token: &[u8],
    selection: Option<String>,
    range: Option<LineRange>,
) -> BlameRequest {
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
    BlameRequest {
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
        token: encode(token),
        member_id: page.member_id,
        range,
    }
}
fn commit(repo: &Path, message: &str) -> String {
    git(repo, &["add", "--all"]);
    git(repo, &["commit", "-qm", message]);
    git(repo, &["rev-parse", "HEAD"])
}
#[test]
fn rename_unicode_range_and_old_revision_ignore_worktree() {
    let t = fixture();
    let p = t.path();
    fs::write(
        p.join("길 안내.txt"),
        "first unique\nrepeat\nrepeat\nlast unique",
    )
    .unwrap();
    let root = commit(p, "root");
    git(p, &["mv", "길 안내.txt", "new\tname.txt"]);
    let renamed = commit(p, "rename");
    fs::write(
        p.join("new\tname.txt"),
        "first unique\nrepeat\nrepeat\nchanged unique",
    )
    .unwrap();
    let changed = commit(p, "change");
    let index = fs::read(p.join(".git/index")).unwrap();
    fs::write(p.join("new\tname.txt"), "disk only").unwrap();
    fs::write(
        p.join(".mailmap"),
        "Not Author <bad@example.invalid> <fixture@example.invalid>\n",
    )
    .unwrap();
    fs::write(p.join(".gitattributes"), "* diff=evil\n").unwrap();
    let result = inspect(req(p, b"new\tname.txt", None, None)).unwrap();
    assert_eq!(result.total_lines, Some(4));
    assert_eq!(result.lines.len(), 4);
    assert_eq!(result.lines[0].revision, root);
    assert_eq!(result.lines[0].author, "Blame Fixture");
    assert_eq!(
        result.lines[0].origin_token,
        encode("길 안내.txt".as_bytes())
    );
    assert_eq!(result.lines[3].revision, changed);
    assert_eq!(result.lines[3].text, "changed unique");
    assert_eq!(result.lines[1].text, result.lines[2].text);
    let selected = inspect(req(
        p,
        b"new\tname.txt",
        Some(renamed),
        Some(LineRange { first: 2, last: 4 }),
    ))
    .unwrap();
    assert_eq!(
        selected.lines.iter().map(|x| x.line).collect::<Vec<_>>(),
        vec![2, 3, 4]
    );
    assert_eq!(selected.lines[2].text, "last unique");
    assert_eq!(selected.lines[2].revision, root);
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(p.join("new\tname.txt")).unwrap(), b"disk only");
}
#[test]
fn merge_origin_and_guarded_row() {
    let t = fixture();
    let p = t.path();
    fs::write(p.join("file"), "alpha unique\nbeta unique\ngamma unique\n").unwrap();
    let _ = commit(p, "root");
    git(p, &["switch", "-qc", "side"]);
    fs::write(p.join("file"), "alpha unique\nbeta unique\nside gamma\n").unwrap();
    let side = commit(p, "side");
    git(p, &["switch", "-q", "main"]);
    fs::write(p.join("other"), "main change").unwrap();
    let _ = commit(p, "main");
    git(p, &["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let result = inspect(req(p, b"file", None, None)).unwrap();
    assert_eq!(result.lines[2].revision, side);
    let mut bad = req(p, b"file", None, None);
    bad.member_id.push('x');
    assert!(inspect(bad).is_err());
    let mut bad = req(p, b"file", None, None);
    bad.query.scope.snapshot = Some("bad".into());
    assert!(inspect(bad).is_err());
    assert!(inspect(req(p, b"file", Some("1".repeat(40)), None)).is_err());
    assert!(inspect(req(p, b"file", None, Some(LineRange { first: 0, last: 2 }))).is_err());
}
#[test]
fn unsupported_is_truthful() {
    use std::os::unix::fs::symlink;
    let t = fixture();
    let p = t.path();
    fs::write(p.join("binary"), b"\0a").unwrap();
    fs::write(p.join("big"), "x".repeat(MAX_BLOB as usize + 1)).unwrap();
    fs::write(p.join("lines"), "x\n".repeat(MAX_LINES + 1)).unwrap();
    fs::write(p.join("empty"), b"").unwrap();
    symlink("binary", p.join("link")).unwrap();
    commit(p, "root");
    for file in [b"binary".as_slice(), b"big", b"lines", b"empty", b"link"] {
        let result = inspect(req(p, file, None, None)).unwrap();
        assert!(result.lines.is_empty());
        assert!(result.notice.is_some());
    }
}
#[test]
fn strict_porcelain_rejects_wrong_content_or_position() {
    let sha = "a".repeat(40);
    let range = LineRange { first: 1, last: 1 };
    let valid =
        format!("{sha} 2 1 1\nauthor Fixture\nauthor-time 1\nfilename \"a\\377.txt\"\n\tx\n");
    assert_eq!(
        parse(valid.as_bytes(), &["x"], range, 40).unwrap()[0].origin_token,
        encode(b"a\xff.txt")
    );
    assert!(parse(valid.as_bytes(), &["y"], range, 40).is_err());
    assert!(parse(
        valid.replace("2 1 1", "2 2 1").as_bytes(),
        &["x"],
        range,
        40
    )
    .is_err());
}

#[test]
fn independent_git_oracle_matches_multiline_crlf_and_unicode_filename() {
    let t = fixture();
    let p = t.path();
    let name = "길 안내.txt";
    let raw = name.as_bytes();
    fs::write(p.join(name), "alpha\r\n\r\nrepeat\r\nrepeat\r\nlast").unwrap();
    commit(p, "initial");
    fs::write(p.join(name), "alpha\r\n\r\nrepeat\r\nrepeat\r\nchanged").unwrap();
    let selected = commit(p, "changed");
    let report = inspect(req(p, raw, None, None)).unwrap();
    // Separate ordinary Git porcelain oracle, parse only header triples.
    let direct = Command::new("git")
        .current_dir(p)
        .args([
            "--no-replace-objects",
            "blame",
            "--line-porcelain",
            "--root",
            "--no-textconv",
            &selected,
            "--",
        ])
        .arg(name)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(direct.status.success());
    let mut want_header = true;
    let mut expected = vec![];
    for record in direct.stdout.split(|b| *b == b'\n') {
        if record.is_empty() && want_header {
            continue;
        }
        if want_header {
            let text = std::str::from_utf8(record).unwrap();
            let mut parts = text.split(' ');
            let sha = parts.next().unwrap().to_owned();
            let original = parts.next().unwrap().parse::<usize>().unwrap();
            let line = parts.next().unwrap().parse::<usize>().unwrap();
            expected.push((sha, original, line));
            want_header = false;
        } else if record.starts_with(b"\t") {
            want_header = true;
        }
    }
    let actual: Vec<_> = report
        .lines
        .iter()
        .map(|x| (x.revision.clone(), x.origin_line, x.line))
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(report.lines[1].text, "\r");
    assert_eq!(report.lines[4].text, "changed");
    assert_eq!(report.lines[0].origin_token, encode(raw));
}

#[test]
fn object_store_denies_links_before_blame_and_detects_changes() {
    use std::os::unix::fs::symlink;
    let t = fixture();
    let p = t.path();
    fs::write(p.join("file"), "line\n").unwrap();
    commit(p, "root");
    let objects = p.join(".git/objects");
    let before = guard_objects(&objects).unwrap();
    let path = objects.join("info/synthetic");
    fs::write(&path, b"ordinary").unwrap();
    assert_ne!(guard_objects(&objects).unwrap(), before);
    fs::remove_file(&path).unwrap();
    symlink(p.join("file"), &path).unwrap();
    assert!(guard_objects(&objects).is_err());
    assert!(inspect(req(p, b"file", None, None)).is_err());
    fs::remove_file(&path).unwrap();
    fs::hard_link(p.join("file"), &path).unwrap();
    assert!(guard_objects(&objects).is_err());
    assert!(inspect(req(p, b"file", None, None)).is_err());
}
