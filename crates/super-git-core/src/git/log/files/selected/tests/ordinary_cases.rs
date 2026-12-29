use super::*;

fn read(repo: &Path, ids: &[&str]) -> Report {
    inspect_log(
        Request {
            selected: grants(repo, 3, ids),
        },
        || false,
    )
    .unwrap()
}

#[test]
fn sparse_selection_keeps_reverted_paths_without_unselected_edits() {
    let d = setup();
    let repo = d.path();
    let file = repo.join("guide");
    fs::write(&file, "original\n").unwrap();
    commit(repo, "initial");
    fs::write(&file, "updated\n").unwrap();
    let change = commit(repo, "edit");
    fs::write(repo.join("omitted"), "other\n").unwrap();
    commit(repo, "unselected");
    fs::write(&file, "original\n").unwrap();
    let revert = commit(repo, "back to original");
    fs::write(&file, "index only\n").unwrap();
    git(repo, &["add", "guide"]);
    fs::write(&file, "disk only\n").unwrap();
    let index = fs::read(repo.join(".git/index")).unwrap();
    let report = read(repo, &[&revert, &change]);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].token, encode(b"guide"));
    assert_eq!(report.selected[0].commit, revert);
    assert_eq!(report.selected[1].commit, change);
    assert_eq!(report.rows[0].changes.len(), 2);
    for n in 0..2 {
        check_oracle(&report, n, repo);
        assert_eq!(report.rows[0].changes[n].selected, n);
    }
    assert_eq!(fs::read(file).unwrap(), b"disk only\n");
    assert_eq!(fs::read(repo.join(".git/index")).unwrap(), index);
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), revert);
}

#[test]
fn root_move_and_merge_use_only_exact_parent_one_paths() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("start"), "first\n").unwrap();
    let root = commit(repo, "root");
    git(repo, &["mv", "start", "끝 지점"]);
    let moved = commit(repo, "move");
    git(repo, &["checkout", "-qb", "side"]);
    fs::write(repo.join("new"), b"new").unwrap();
    commit(repo, "side");
    git(repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("not-selected"), b"main").unwrap();
    let parent = commit(repo, "other");
    git(repo, &["merge", "-q", "--no-ff", "side", "-m", "merge"]);
    let merge = git(repo, &["rev-parse", "HEAD"]);
    let report = read(repo, &[&merge, &moved, &root]);
    assert_eq!(report.selected[0].parent_count, 2);
    assert_eq!(report.selected[0].parent.as_deref(), Some(parent.as_str()));
    assert_eq!(report.selected[0].parent_number, Some(1));
    assert_eq!(report.selected[2].parent, None);
    assert_eq!(report.selected[2].parent_number, None);
    check_oracle(&report, 0, repo);
    check_oracle(&report, 2, repo);
    let paths = report
        .rows
        .iter()
        .map(|row| (&row.token, &row.changes))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(paths.len(), 3);
    // The actual raw spelling comes from Git, without OS normalization.
    let moved_name = output(repo, &["ls-tree", "--name-only", "-z", &moved], None);
    let new_path = encode(moved_name.strip_suffix(&[0]).unwrap());
    assert_eq!(paths[&encode(b"start")][0].kind, Kind::Deleted);
    assert_eq!(paths[&new_path][0].kind, Kind::Added);
    assert!(report
        .rows
        .iter()
        .flat_map(|row| &row.changes)
        .all(|event| event.counterpart.is_none()));
    let wrong_parent = vec![parent.clone()];
    assert!(crate::git::local_commit::history::selected_paths(
        repo,
        &merge,
        &wrong_parent,
        MAX_RAW,
        || Ok(())
    )
    .is_err());
    assert!(
        crate::git::local_commit::history::selected_paths(repo, &root, &[], 1, || Ok(())).is_err()
    );
}

#[test]
fn distinct_rows_must_belong_to_one_live_member_and_snapshot() {
    let d = setup();
    let repo = d.path();
    fs::write(repo.join("a"), "first").unwrap();
    let first = commit(repo, "first");
    fs::write(repo.join("a"), "next").unwrap();
    let second = commit(repo, "next");
    let pair = grants(repo, 3, &[&first, &second]);
    let denied = |selected| assert!(inspect_log(Request { selected }, || false).is_err());
    denied(vec![]);
    denied(vec![pair[0].clone()]);
    denied(vec![pair[0].clone(), pair[0].clone()]);
    for mutate in [
        |g: &mut Grant| g.source += 1,
        |g: &mut Grant| g.member_id = format!("sha256:{}", "a".repeat(64)),
        |g: &mut Grant| g.query.instance.push('0'),
        |g: &mut Grant| g.query.branch = None,
        |g: &mut Grant| g.query.scope.snapshot = Some("1".repeat(64)),
        |g: &mut Grant| g.query.scope.kind = "all".into(),
        |g: &mut Grant| g.query.offset = 1,
        |g: &mut Grant| g.query.offset = 200_000,
    ] {
        let mut batch = pair.clone();
        mutate(&mut batch[1]);
        denied(batch);
    }
    let attempts = AtomicUsize::new(0);
    assert!(inspect_log(
        Request {
            selected: pair.clone()
        },
        || attempts.fetch_add(1, Ordering::Relaxed) >= 4
    )
    .is_err());
    let mut absent = pair.clone();
    absent[1].query.selection = Some(git(repo, &["commit-tree", "HEAD^{tree}", "-m", "hidden"]));
    denied(absent);
    fs::write(repo.join("b"), "later").unwrap();
    commit(repo, "external change");
    denied(pair);
}

fn linear(repo: &Path, count: usize) {
    let mut input = String::new();
    for n in 1..=count {
        input.push_str(&format!(
            "commit refs/heads/main\ncommitter Test <test@example.invalid> {} +0000\ndata 1\nx\nM 100644 inline guide\ndata 1\n{}\n\n",
            1_700_000_000 + n, n % 10
        ));
    }
    input.push_str("done\n");
    output(
        repo,
        &["fast-import", "--quiet", "--done"],
        Some(input.as_bytes()),
    );
}

#[test]
fn the_extra_edge_is_never_a_granted_row_of_the_second_page() {
    let d = setup();
    let repo = d.path();
    linear(repo, 201);
    let history = git(repo, &["rev-list", "--topo-order", "HEAD"]);
    let rows = history.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 201);
    let mut pair = grants(repo, 1, &[rows[99], rows[199]]);
    pair[1].query.offset = 100;
    let mut query = pair[0].query.clone();
    query.selection = None;
    let joined = refs::selected_pair(query, 100).unwrap();
    assert!(joined
        .iter()
        .map(|r| r.sha.as_str())
        .eq(rows[..200].iter().copied()));
    let mut bad = pair.clone();
    bad[1].query.selection = Some(rows[200].to_owned());
    assert!(inspect_log(Request { selected: bad }, || false).is_err());
    // A third, explicitly selected page can authorize that edge.
    let mut last = pair[1].clone();
    last.query.offset = 200;
    last.query.selection = Some(rows[200].to_owned());
    pair.push(last);
    let valid = inspect_log(Request { selected: pair }, || false).unwrap();
    assert_eq!(valid.selected[2].commit, rows[200]);
}

#[test]
fn page_seam_preserves_selection_order_and_rejects_reachable_off_page_rows() {
    let d = setup();
    let repo = d.path();
    linear(repo, 101);
    let history = git(repo, &["rev-list", "--topo-order", "HEAD"]);
    let rows = history.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 101);
    let mut batch = grants(repo, 1, &rows[69..]);
    assert!(inspect_log(
        Request {
            selected: batch.clone()
        },
        || false
    )
    .is_err());
    batch.last_mut().unwrap().query.offset = 100;
    // Pairing cannot turn two disjoint page grants into one 200-row grant.
    let mut swapped = batch.clone();
    swapped[0].query.offset = 100;
    swapped.last_mut().unwrap().query.offset = 0;
    assert!(inspect_log(Request { selected: swapped }, || false).is_err());
    let mut query = batch[0].query.clone();
    assert!(refs::selected_pair(query.clone(), 100).is_err());
    query.selection = None;
    assert!(refs::selected_pair(query.clone(), 200).is_err());
    let joined = refs::selected_pair(query.clone(), 100).unwrap();
    assert_eq!(joined.len(), 101);
    let first = refs::read(query.clone()).unwrap();
    query.offset = 100;
    let second = refs::read(query.clone()).unwrap();
    assert_eq!(first.commits.len(), 100);
    assert_eq!(first.next_sha.as_ref(), Some(&joined[100].sha));
    assert_eq!(first.next_parents.as_ref(), Some(&joined[100].parents));
    assert_eq!(
        serde_json::to_value(joined).unwrap(),
        serde_json::to_value(
            first
                .commits
                .into_iter()
                .chain(second.commits)
                .collect::<Vec<_>>()
        )
        .unwrap()
    );
    assert!(refs::selected_pair(query, 200).is_err());
    let mut excess = batch.clone();
    let mut extra = batch[0].clone();
    extra.query.selection = Some(rows[68].to_string());
    excess.push(extra);
    assert!(inspect_log(Request { selected: excess }, || false).is_err());
    let report = inspect_log(Request { selected: batch }, || false).unwrap();
    assert_eq!(report.selected.len(), MAX_COMMITS);
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].changes.len(), MAX_COMMITS);
    assert_eq!(report.selected.last().unwrap().parent, None);
    assert!(report
        .selected
        .iter()
        .map(|c| c.commit.as_str())
        .eq(rows[69..].iter().copied()));
}
