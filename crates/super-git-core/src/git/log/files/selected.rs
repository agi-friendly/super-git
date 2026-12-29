//! Union of paths changed by exact selected commit rows, not a net diff.
//! The native caller must derive each grant from an authorized displayed row.
//! Root compares with the empty tree; merge compares with parent 1 (shown
//! explicitly). R100 links two paths touched by Git's exact rename pairing,
//! not inferred history. Non-identical renames remain add/delete.
use super::{check_path, command, display, encode, refs, RefRequest};
use crate::git::log::{bounded_output, full_id, invalid, read_member_generation};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

pub const MAX_COMMITS: usize = 32;
const MAX_SOURCES: usize = 8;
const MAX_PAGES: usize = 16;
const MAX_ROWS: usize = 4096;
const MAX_EVENTS: usize = 8192;
const MAX_RAW: u64 = 4 * 1024 * 1024;
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const STOP: &str =
    "Selected files unavailable: changed selection, unsupported history or read limit.";
const INVALID: &str = "Cannot verify the selected committed files.";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    /// Native workspace source identifier, not a renderer-supplied repo.
    pub source: usize,
    pub member_id: String,
    pub query: RefRequest,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub selected: Vec<Grant>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectedCommit {
    pub source: usize,
    pub member_id: String,
    pub commit: String,
    pub parent: Option<String>,
    pub parent_number: Option<usize>,
    pub parent_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Added,
    Modified,
    Deleted,
    TypeChanged,
    RenamedFrom,
    RenamedTo,
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    /// Index into the verified selected commit list.
    pub selected: usize,
    pub kind: Kind,
    pub counterpart: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub source: usize,
    pub member_id: String,
    /// Full raw Git path (hex). Never use display label as identity.
    pub token: String,
    pub label: String,
    pub changes: Vec<Change>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub selected: Vec<SelectedCommit>,
    pub rows: Vec<Row>,
}

struct Page {
    query: RefRequest,
    member: String,
    selected: Vec<(usize, String)>,
}
struct Budget {
    start: Instant,
    raw: u64,
    events: usize,
    response: usize,
}

impl Budget {
    fn check(&self, cancelled: &impl Fn() -> bool) -> Result<()> {
        if cancelled() || self.start.elapsed() >= Duration::from_secs(20) {
            return Err(invalid(STOP).into());
        }
        Ok(())
    }

    fn event(&mut self, cost: usize) -> Result<()> {
        if self.events >= MAX_EVENTS || cost > self.response {
            return Err(invalid(STOP).into());
        }
        self.events += 1;
        self.response -= cost;
        Ok(())
    }
}

fn id(value: &str, width: usize) -> bool {
    full_id(value) && value.len() == width && !value.bytes().all(|b| b == b'0')
}

// Revalidate the complete granted page before and after comparison. A stale
// later repository must invalidate the entire result, never yield partial.
fn verify(
    page: &Page,
    budget: &Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<SelectedCommit>> {
    budget.check(cancelled)?;
    let generation = || read_member_generation(&page.query.path, &page.query.git_dir);
    if generation()? != page.member {
        return Err(invalid(STOP).into());
    }
    let rows = refs::read(page.query.clone())?;
    budget.check(cancelled)?;
    if rows.shallow || generation()? != page.member {
        return Err(invalid(STOP).into());
    }
    let mut commits = Vec::new();
    for (source, selection) in &page.selected {
        let row = rows
            .commits
            .iter()
            .find(|row| row.sha == *selection)
            .ok_or_else(|| invalid(STOP))?;
        if row.parents.len() > 64
            || row
                .parents
                .iter()
                .any(|parent| !id(parent, selection.len()))
        {
            return Err(invalid(INVALID).into());
        }
        commits.push(SelectedCommit {
            source: *source,
            member_id: page.member.clone(),
            commit: selection.clone(),
            parent: row.parents.first().cloned(),
            parent_number: (!row.parents.is_empty()).then_some(1),
            parent_count: row.parents.len(),
        });
    }
    Ok(commits)
}

fn same(a: &SelectedCommit, b: &SelectedCommit) -> bool {
    a.source == b.source
        && a.member_id == b.member_id
        && a.commit == b.commit
        && a.parent == b.parent
        && a.parent_count == b.parent_count
}

fn compare(
    page: &Page,
    commit: &SelectedCommit,
    budget: &mut Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<u8>> {
    budget.check(cancelled)?;
    if budget.raw == 0 {
        return Err(invalid(STOP).into());
    }
    let mut git = command(&page.query.path);
    git.arg(format!("--attr-source={}", commit.commit)).args([
        "-c",
        "core.bigFileThreshold=256k",
        "-c",
        "diff.algorithm=myers",
        "diff-tree",
        "-r",
        "--no-commit-id",
        "--no-abbrev",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--ignore-submodules=none",
        "--submodule=short",
        "--no-relative",
        "--no-show-signature",
        "--no-notes",
        "--raw",
        "-z",
        "--find-renames=100%",
        "-l4096",
        commit.parent.as_deref().unwrap_or("--root"),
        &commit.commit,
        "--",
    ]);
    let raw = bounded_output(git, None, budget.raw)?;
    budget.raw -= raw.len() as u64;
    budget.check(cancelled)?;
    Ok(raw)
}

#[derive(Debug)]
struct Event<'a> {
    path: &'a [u8],
    kind: Kind,
    counterpart: Option<&'a [u8]>,
}

fn parse(raw: &[u8], width: usize) -> Result<Vec<Event<'_>>> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let records = raw.strip_suffix(&[0]).ok_or_else(|| invalid(INVALID))?;
    let mut fields = records.split(|b| *b == 0);
    let mut seen = BTreeSet::new();
    let mut events = Vec::new();
    while let Some(header) = fields.next() {
        let text = std::str::from_utf8(header).map_err(|_| invalid(INVALID))?;
        let parts = text.split(' ').collect::<Vec<_>>();
        let [old_mode, new_mode, old, new, status] = parts.as_slice() else {
            return Err(invalid(INVALID).into());
        };
        let mode = |m: &str| matches!(m, "000000" | "100644" | "100755" | "120000" | "160000");
        let old_mode = old_mode.strip_prefix(':').ok_or_else(|| invalid(INVALID))?;
        let valid_oid = |oid: &str, m: &str| {
            full_id(oid) && oid.len() == width && oid.bytes().all(|b| b == b'0') == (m == "000000")
        };
        if !mode(old_mode)
            || !mode(new_mode)
            || !valid_oid(old, old_mode)
            || !valid_oid(new, new_mode)
        {
            return Err(invalid(INVALID).into());
        }
        let mut next_path = || {
            let path = fields.next().ok_or_else(|| invalid(INVALID))?;
            check_path(path)?;
            if !seen.insert(path) {
                return Err(invalid(INVALID).into());
            }
            Ok::<_, crate::SuperGitError>(path)
        };
        let path = next_path()?;
        let kind = match *status {
            "A" if old_mode == "000000" && *new_mode != "000000" => Kind::Added,
            "D" if *new_mode == "000000" && old_mode != "000000" => Kind::Deleted,
            "M" if old_mode != "000000" && *new_mode != "000000" => Kind::Modified,
            "T" if old_mode != "000000" && *new_mode != "000000" => Kind::TypeChanged,
            "R100" if old == new && old_mode != "000000" && *new_mode != "000000" => {
                let other = next_path()?;
                events.push(Event {
                    path,
                    kind: Kind::RenamedFrom,
                    counterpart: Some(other),
                });
                events.push(Event {
                    path: other,
                    kind: Kind::RenamedTo,
                    counterpart: Some(path),
                });
                if events.len() > MAX_EVENTS {
                    return Err(invalid(STOP).into());
                }
                continue;
            }
            _ => return Err(invalid(INVALID).into()),
        };
        events.push(Event {
            path,
            kind,
            counterpart: None,
        });
        if events.len() > MAX_EVENTS {
            return Err(invalid(STOP).into());
        }
    }
    Ok(events)
}

/// Native worker only. Cooperative deadline/cancel at each bounded read;
/// the enclosing worker must enforce its process-tree deadline and revoke
/// stale renderer requests before publication. No partially successful list.
pub fn inspect(input: Request, cancelled: impl Fn() -> bool) -> Result<Report> {
    if !cfg!(unix) || input.selected.is_empty() || input.selected.len() > MAX_COMMITS {
        return Err(invalid(STOP).into());
    }
    let mut budget = Budget {
        start: Instant::now(),
        raw: MAX_RAW,
        events: 0,
        response: MAX_RESPONSE,
    };
    let mut pages = BTreeMap::<String, Page>::new();
    let mut sources = BTreeMap::<usize, (String, std::path::PathBuf, std::path::PathBuf)>::new();
    let mut members = BTreeMap::<String, usize>::new();
    let mut order = Vec::new();
    let mut distinct = BTreeSet::new();
    for grant in input.selected {
        budget.check(&cancelled)?;
        let mut query = grant.query;
        let selection = query
            .selection
            .take()
            .filter(|s| id(s, s.len()))
            .ok_or_else(|| invalid(STOP))?;
        if query.offset >= 200_000
            || query.scope.snapshot.as_ref().is_none_or(|s| !id(s, 64))
            || grant
                .member_id
                .strip_prefix("sha256:")
                .is_none_or(|s| !id(s, 64))
            || !distinct.insert((grant.source, selection.clone()))
        {
            return Err(invalid(STOP).into());
        }
        let location = (
            grant.member_id.clone(),
            query.path.clone(),
            query.git_dir.clone(),
        );
        if sources
            .get(&grant.source)
            .is_some_and(|old| old != &location)
            || members
                .get(&grant.member_id)
                .is_some_and(|old| *old != grant.source)
        {
            return Err(invalid(STOP).into());
        }
        sources.insert(grant.source, location);
        members.insert(grant.member_id.clone(), grant.source);
        // A canonical serialized native query is used only as a grouping key.
        let key = serde_json::to_string(&(grant.source, &grant.member_id, &query))
            .map_err(|_| invalid(STOP))?;
        if key.len() > 32 * 1024 {
            return Err(invalid(STOP).into());
        }
        let page = pages.entry(key.clone()).or_insert(Page {
            query,
            member: grant.member_id,
            selected: Vec::new(),
        });
        page.selected.push((grant.source, selection.clone()));
        order.push((key, selection));
    }
    if sources.len() > MAX_SOURCES || pages.len() > MAX_PAGES {
        return Err(invalid(STOP).into());
    }
    let mut verified = HashMap::new();
    for (key, page) in &pages {
        for selected in verify(page, &budget, &cancelled)? {
            verified.insert((key.clone(), selected.commit.clone()), selected);
        }
    }
    let selected: Vec<_> = order
        .iter()
        .map(|key| verified.get(key).cloned().ok_or_else(|| invalid(STOP)))
        .collect::<std::io::Result<_>>()?;
    let mut rows = BTreeMap::<(usize, Vec<u8>), Row>::new();
    for (index, ((key, _), commit)) in order.iter().zip(&selected).enumerate() {
        let page = pages.get(key).ok_or_else(|| invalid(STOP))?;
        let raw = compare(page, commit, &mut budget, &cancelled)?;
        for event in parse(&raw, commit.commit.len())? {
            budget.check(&cancelled)?;
            let token = encode(event.path);
            let label = display(event.path);
            let counterpart = event.counterpart.map(encode);
            budget.event(
                256 + token.len() + label.len() * 2 + counterpart.as_ref().map_or(0, String::len),
            )?;
            let row = rows
                .entry((commit.source, event.path.to_vec()))
                .or_insert(Row {
                    source: commit.source,
                    member_id: commit.member_id.clone(),
                    token,
                    label,
                    changes: Vec::new(),
                });
            row.changes.push(Change {
                selected: index,
                kind: event.kind,
                counterpart,
            });
            if rows.len() > MAX_ROWS {
                return Err(invalid(STOP).into());
            }
        }
    }
    for (key, page) in &pages {
        for commit in verify(page, &budget, &cancelled)? {
            if !verified
                .get(&(key.clone(), commit.commit.clone()))
                .is_some_and(|old| same(old, &commit))
            {
                return Err(invalid(STOP).into());
            }
        }
    }
    budget.check(&cancelled)?;
    let report = Report {
        selected,
        rows: rows.into_values().collect(),
    };
    if serde_json::to_vec(&report)
        .map_err(|_| invalid(STOP))?
        .len()
        > MAX_RESPONSE
    {
        return Err(invalid(STOP).into());
    }
    Ok(report)
}

#[cfg(all(test, unix))]
mod tests;

pub mod diff;
mod ordinary;
pub use ordinary::inspect_log;
