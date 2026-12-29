//! Compare a complete bounded index and the original one-page walk to one
//! independent Git stream per fixture. Timings are observations, not gates.
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use super::super::catalog::inspect_primary;
use super::tests::{fixture_git, take_calls, STORE};
use super::{bounded_output, build_index, git_program, read, Page, LIMIT, PAGE_SIZE};

fn packed_dag(root: &Path, count: usize) {
    fixture_git(
        root,
        &[
            "init",
            "-q",
            "--template=",
            "-b",
            "main",
            "--object-format=sha1",
        ],
        None,
    );
    // Each diamond ends in a merge, including the first row after a page
    // seam. Sharing one empty tree keeps even 100k commits in the object cap.
    let mut input = Vec::new();
    for n in 1..=count {
        let branch = if n % 4 == 3 { "side" } else { "main" };
        let subject = format!("행 {n}");
        let time = 1_700_000_000 + n;
        writeln!(input, "commit refs/heads/{branch}\nmark :{n}").unwrap();
        writeln!(input, "author A <a@example.invalid> {time} -0800").unwrap();
        writeln!(
            input,
            "committer C <c@example.invalid> {} +0900",
            time + 86_400
        )
        .unwrap();
        writeln!(input, "data {}\n{subject}", subject.len()).unwrap();
        if n % 4 == 3 {
            writeln!(input, "from :{}", n - 2).unwrap();
        } else if n.is_multiple_of(4) {
            writeln!(input, "merge :{}", n - 1).unwrap();
        }
        writeln!(input).unwrap();
    }
    writeln!(input, "done").unwrap();
    fixture_git(root, &["fast-import", "--quiet", "--done"], Some(input));
    fixture_git(root, &["pack-refs", "--all", "--prune"], None);
    assert!(root.join(".git/packed-refs").is_file());
    assert!(root.join(".git/objects/pack").read_dir().unwrap().any(|e| {
        e.unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "pack")
    }));
}

fn oracle(root: &Path) -> String {
    // Only the controlled fixture uses tab-separated fields. Neither the
    // production parser nor its NUL framing participates in the reference.
    let mut cmd = Command::new(git_program());
    cmd.current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "log",
            "--topo-order",
            "--format=%H%x09%P%x09%s%x09%an%x09%aI%x09%cn%x09%cI%x09%cs%x09%ct",
            "HEAD",
            "--",
        ]);
    String::from_utf8(bounded_output(cmd, None, 32 * 1024 * 1024).unwrap()).unwrap()
}

fn check_page(page: &Page, rows: &[&str], offset: usize, oldest: bool) {
    let start = if oldest {
        rows.len() - PAGE_SIZE
    } else {
        offset
    };
    assert_eq!(page.offset, start);
    if oldest || page.total.is_some() {
        assert_eq!(page.total, Some(rows.len()));
    }
    assert_eq!(page.commits.len(), PAGE_SIZE);
    for (row, expected) in page.commits.iter().zip(&rows[start..]) {
        let actual = format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            row.sha,
            row.parents.join(" "),
            row.subject,
            row.author,
            row.authored_at,
            row.committer,
            row.committed_at,
            row.date,
            row.timestamp
        );
        assert_eq!(&actual, expected);
    }
    let end = start + PAGE_SIZE;
    if let Some(next) = rows.get(end) {
        let mut fields = next.split('\t');
        assert_eq!(page.next, Some(end));
        assert_eq!(page.next_sha.as_deref(), fields.next());
        let parents = fields.next().unwrap();
        assert_eq!(parents.split(' ').count(), 2);
        assert_eq!(page.next_parents.as_ref().unwrap().join(" "), parents);
    } else {
        assert_eq!(page.next, None);
        assert_eq!(page.next_sha, None);
        assert_eq!(page.next_parents, None);
    }
}

fn check_private_walk(oldest: bool) -> usize {
    let calls = take_calls();
    if oldest {
        assert_eq!(calls, ["cat-file", "fsck", "rev-list", "log"]);
    } else {
        assert_eq!(calls, ["cat-file", "fsck", "log"]);
    }
    STORE.with_borrow_mut(|last| assert!(!last.take().unwrap().exists()));
    calls.len()
}

#[test]
fn packed_merge_dag_against_git() {
    drop(take_calls());
    let visits = [
        (0, false),
        (PAGE_SIZE, false),
        (0, true),
        (PAGE_SIZE, false),
    ];
    for count in [1_000, 10_000, 100_000] {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().canonicalize().unwrap().join("DAG");
        fs::create_dir(&root).unwrap();
        packed_dag(&root, count);
        let reference = oracle(&root);
        let rows: Vec<_> = reference.lines().collect();
        assert_eq!(rows.len(), count);
        let merges = rows
            .iter()
            .filter(|row| row.split('\t').nth(1).unwrap().contains(' '))
            .count();
        assert_eq!(merges, count / 4);
        let slot = root.join(".git/worktrees/opaque");
        fs::create_dir_all(&slot).unwrap();
        for marker in ["HEAD", "commondir", "gitdir"] {
            fs::write(slot.join(marker), b"opaque\0never resolved").unwrap();
        }
        let grant = inspect_primary(&root).unwrap();
        assert_eq!(grant.slots.len(), 1);
        assert_eq!(grant.head, rows[0].split('\t').next().unwrap());

        let mut cold = Vec::new();
        let mut cold_calls = 0;
        for (offset, oldest) in visits {
            let start = Instant::now();
            let page = read(&grant, offset, oldest).unwrap();
            cold.push(start.elapsed().as_micros());
            cold_calls += check_private_walk(oldest);
            check_page(&page, &rows, offset, oldest);
        }
        let start = Instant::now();
        let built = build_index(&grant);
        let build_us = start.elapsed().as_micros();
        let build_calls = check_private_walk(false);
        eprintln!(
            "primary-dag commits={count} merges={merges} oracle_bytes={} cold_git={cold_calls} \
             cold_first_next_oldest_return_us={cold:?} build_git={build_calls} build_us={build_us}",
            reference.len()
        );
        if count == 100_000 {
            assert!(matches!(built, Err(crate::SuperGitError::Io(e)) if e.to_string() == LIMIT));
            assert_eq!(inspect_primary(&root).unwrap(), grant);
            eprintln!("primary-dag commits={count} index=refused_limit warm=unavailable");
            continue;
        }
        let start = Instant::now();
        let index = built.unwrap().bind(&grant).unwrap();
        let bind_us = start.elapsed().as_micros();
        assert_eq!(index.len(), count);
        let retained = index.retained_bytes();
        assert!((1..=4 * 1024 * 1024).contains(&retained));
        let mut warm = Vec::new();
        for (offset, oldest) in visits {
            let start = Instant::now();
            let page = index.page(&grant, offset, oldest).unwrap();
            warm.push(start.elapsed().as_micros());
            check_page(&page, &rows, offset, oldest);
        }
        let mut walk_us = 0;
        for offset in (0..count).step_by(PAGE_SIZE) {
            let start = Instant::now();
            let page = index.page(&grant, offset, false).unwrap();
            walk_us += start.elapsed().as_micros();
            check_page(&page, &rows, offset, false);
        }
        assert!(take_calls().is_empty());
        assert_eq!(inspect_primary(&root).unwrap(), grant);
        eprintln!(
            "primary-dag commits={count} bind_us={bind_us} retained_bytes={retained} warm_git=0 \
             warm_first_next_oldest_return_us={warm:?} all_pages={} all_pages_us={walk_us}",
            count / PAGE_SIZE
        );
    }
}
