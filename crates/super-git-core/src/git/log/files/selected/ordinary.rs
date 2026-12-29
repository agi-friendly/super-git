//! The standard log groups exact row grants by page. No selected commit
//! can authorize another source, an extra ancestor or an inferred rename.
use super::{
    display, encode, id, invalid, read_member_generation, refs, Budget, Change, Grant, Kind,
    Report, Request, Row, SelectedCommit, INVALID, MAX_COMMITS, MAX_PAGES, MAX_RAW, MAX_RESPONSE,
    MAX_ROWS, STOP,
};
use crate::git::local_commit::history;
use crate::git::log::PAGE_SIZE;
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

// Compare the original spelling, including on Windows. Only an exact
// registered member may share the verification of a page with another row.
fn same_log(a: &Grant, b: &Grant) -> bool {
    let (x, y) = (&a.query, &b.query);
    a.source == b.source
        && a.member_id == b.member_id
        && x.path.as_os_str() == y.path.as_os_str()
        && x.git_dir.as_os_str() == y.git_dir.as_os_str()
        && x.family == y.family
        && x.instance == y.instance
        && x.head == y.head
        && x.branch == y.branch
        && x.scope.kind == y.scope.kind
        && x.scope.name == y.scope.name
        && x.scope.snapshot == y.scope.snapshot
}

type Pages = BTreeMap<usize, Vec<usize>>;

fn group(selected: &[Grant]) -> Result<Pages> {
    if !(2..=MAX_COMMITS).contains(&selected.len()) {
        return Err(invalid(STOP).into());
    }
    let first = &selected[0];
    if first
        .member_id
        .strip_prefix("sha256:")
        .is_none_or(|s| !id(s, 64))
        || first
            .query
            .scope
            .snapshot
            .as_ref()
            .is_none_or(|s| !id(s, 64))
        || serde_json::to_vec(first)?.len() > 32 * 1024
    {
        return Err(invalid(STOP).into());
    }

    let mut pages = Pages::new();
    let mut distinct = BTreeSet::new();
    for (index, grant) in selected.iter().enumerate() {
        let query = &grant.query;
        let sha = query.selection.as_deref().ok_or_else(|| invalid(STOP))?;
        if !same_log(first, grant)
            || !id(sha, sha.len())
            || !distinct.insert(sha)
            || !query.offset.is_multiple_of(PAGE_SIZE)
            || query.offset >= 200_000
        {
            return Err(invalid(STOP).into());
        }
        pages.entry(query.offset).or_default().push(index);
    }
    if pages.len() > MAX_PAGES {
        return Err(invalid(STOP).into());
    }
    Ok(pages)
}

// Keep all parents until publication. Comparing only the first parent
// would miss a changed second edge of a merge with the same first edge.
fn observe(
    selected: &[Grant],
    pages: &Pages,
    budget: &Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<Vec<String>>> {
    let first = &selected[0];
    let generation = || read_member_generation(&first.query.path, &first.query.git_dir);
    let mut parents = vec![Vec::new(); selected.len()];
    let mut pending = pages.iter().peekable();
    while let Some((&offset, indices)) = pending.next() {
        budget.check(cancelled)?;
        if generation()? != first.member_id {
            return Err(invalid(STOP).into());
        }
        let mut query = first.query.clone();
        query.selection = None;
        query.offset = offset;
        // A range crossing a seam would otherwise walk a large graph twice
        // from the same tip. Share one bounded walk, never a previous proof.
        let adjacent = pending.next_if(|(next, _)| **next == offset + PAGE_SIZE);
        let commits = if let Some((&next, _)) = adjacent {
            refs::selected_pair(query, next)?
        } else {
            let page = refs::read(query)?;
            if page.shallow {
                return Err(invalid(STOP).into());
            }
            page.commits
        };
        budget.check(cancelled)?;
        if generation()? != first.member_id {
            return Err(invalid(STOP).into());
        }
        // The extra witness is never a row. Even within one read a selected
        // ID must belong to its own 100-row slice, in its original order.
        for &index in indices
            .iter()
            .chain(adjacent.into_iter().flat_map(|(_, ids)| ids))
        {
            let start = selected[index].query.offset - offset;
            let end = (start + PAGE_SIZE).min(commits.len());
            let sha = selected[index]
                .query
                .selection
                .as_deref()
                .ok_or_else(|| invalid(STOP))?;
            let row = commits
                .get(start..end)
                .ok_or_else(|| invalid(STOP))?
                .iter()
                .find(|row| row.sha == sha)
                .ok_or_else(|| invalid(STOP))?;
            if row.parents.len() > 64 || row.parents.iter().any(|p| !id(p, sha.len())) {
                return Err(invalid(INVALID).into());
            }
            parents[index].clone_from(&row.parents);
        }
    }
    Ok(parents)
}

/// Read 2–32 distinct positions from one native log. The native owner must
/// resolve its own tickets, enforce the worker deadline and check that the
/// selection is still current before displaying any part of the result.
pub fn inspect_log(input: Request, cancelled: impl Fn() -> bool) -> Result<Report> {
    let mut budget = Budget {
        start: Instant::now(),
        raw: MAX_RAW,
        events: 0,
        response: MAX_RESPONSE,
    };
    budget.check(&cancelled)?;
    let pages = group(&input.selected)?;
    let parents = observe(&input.selected, &pages, &budget, &cancelled)?;
    let mut rows = BTreeMap::new();
    let mut selected = Vec::with_capacity(input.selected.len());
    for (index, grant) in input.selected.iter().enumerate() {
        budget.check(&cancelled)?;
        let sha = grant
            .query
            .selection
            .as_deref()
            .ok_or_else(|| invalid(STOP))?;
        let (list, used) =
            history::selected_paths(&grant.query.path, sha, &parents[index], budget.raw, || {
                budget.check(&cancelled)
            })?;
        budget.raw = budget.raw.checked_sub(used).ok_or_else(|| invalid(STOP))?;
        selected.push(SelectedCommit {
            source: grant.source,
            member_id: grant.member_id.clone(),
            commit: list.sha,
            parent: list.parents.first().cloned(),
            parent_number: (!list.parents.is_empty()).then_some(1),
            parent_count: list.parents.len(),
        });
        for file in list.files {
            budget.check(&cancelled)?;
            let kind = match file.status.as_str() {
                "A" => Kind::Added,
                "M" => Kind::Modified,
                "D" => Kind::Deleted,
                "T" => Kind::TypeChanged,
                _ => return Err(invalid(INVALID).into()),
            };
            // Keep raw UTF-8 bytes distinct even if the display labels look
            // identical. Each event still belongs to one selected commit.
            let row = rows.entry(file.path).or_insert_with_key(|name| Row {
                source: grant.source,
                member_id: grant.member_id.clone(),
                token: encode(name.as_bytes()),
                label: display(name.as_bytes()),
                changes: Vec::new(),
            });
            budget.event(256 + row.token.len() + row.label.len() * 2)?;
            row.changes.push(Change {
                selected: index,
                kind,
                counterpart: None,
            });
            if rows.len() > MAX_ROWS {
                return Err(invalid(STOP).into());
            }
        }
    }
    if observe(&input.selected, &pages, &budget, &cancelled)? != parents {
        return Err(invalid(STOP).into());
    }
    let report = Report {
        selected,
        rows: rows.into_values().collect(),
    };
    if serde_json::to_vec(&report)?.len() > MAX_RESPONSE {
        return Err(invalid(STOP).into());
    }
    budget.check(&cancelled)?;
    Ok(report)
}
