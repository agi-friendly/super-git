//! A selected path's accumulated comparison is truthful only for one exact
//! contiguous first-parent chain. Never apply or replay selected commits;
//! gaps, branches, multiple sources and rename lineages show separate edges.
use super::{inspect, parse, Budget, Kind, Report, Request, Row, SelectedCommit, INVALID, STOP};
use crate::git::log::files::{argument, command, decode};
use crate::git::log::{bounded_output, invalid};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

mod ordinary;
pub use ordinary::read_log_row;

const MAX_RAW: u64 = 4 * 1024 * 1024;
const MAX_PATCH: usize = 1024 * 1024;
// Git's canonical empty tree object IDs for each storage format. Git treats
// this empty tree as a built-in object; no hash-object -w or write operation.
const EMPTY_SHA1: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const EMPTY_SHA256: &str = "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub selection: Request,
    pub source: usize,
    /// Must be a row returned by the exact selected union, not arbitrary path.
    pub token: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum View {
    Accumulated {
        source: usize,
        token: String,
        /// Full SHA of oldest selected commit's first parent; absent for root.
        base: Option<String>,
        revision: String,
        selected: Vec<SelectedCommit>,
        /// True if touched in selection but no difference between endpoints.
        no_net_changes: bool,
        text: Option<String>,
    },
    Separate {
        source: usize,
        token: String,
        reason: &'static str,
        edges: Vec<Edge>,
    },
}

#[derive(Debug, Serialize)]
pub struct Edge {
    pub commit: SelectedCommit,
    pub kind: Kind,
    pub counterpart: Option<String>,
    pub text: Option<String>,
}

// Returns oldest→newest order only if selected commits are exactly one
// chain with every first-parent link present, and no fork / cycle / hole.
fn chain(report: &Report) -> Option<Vec<SelectedCommit>> {
    let first = report.selected.first()?;
    let members: BTreeMap<_, _> = report
        .selected
        .iter()
        .map(|c| (c.commit.as_str(), c))
        .collect();
    if members.len() != report.selected.len()
        || report
            .selected
            .iter()
            .any(|c| c.source != first.source || c.member_id != first.member_id)
    {
        return None;
    }
    let parents: BTreeSet<_> = report
        .selected
        .iter()
        .filter_map(|c| c.parent.as_deref())
        .collect();
    let mut tips = report
        .selected
        .iter()
        .filter(|c| !parents.contains(c.commit.as_str()));
    let mut tip = tips.next()?;
    if tips.next().is_some() {
        return None;
    }
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(tip.commit.as_str()) {
            return None;
        }
        order.push(tip.clone());
        let Some(next) = tip.parent.as_deref().and_then(|p| members.get(p)) else {
            break;
        };
        tip = next;
    }
    if order.len() != report.selected.len() {
        return None;
    }
    order.reverse();
    Some(order)
}

fn comparison(
    repo: &Path,
    revision: &str,
    parent: &str,
    renames: bool,
    patch: bool,
) -> std::process::Command {
    let mut git = command(repo);
    git.arg(format!("--attr-source={revision}")).args([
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
        if renames {
            "--find-renames=100%"
        } else {
            "--no-renames"
        },
        "-l4096",
    ]);
    if patch {
        git.args([
            "--patch",
            "--full-index",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--unified=3",
        ]);
    }
    git.args([parent, revision, "--"]);
    git
}

// Return exactly one unfiltered raw record matching a selected path and,
// for rename, its exact counterpart. This proof must prefix the filtered
// patch from the same invocation; no descendant pathspec or extra record.
fn proof(
    raw: &[u8],
    width: usize,
    path: &[u8],
    counterpart: Option<&[u8]>,
    expected: Option<Kind>,
) -> Result<Option<Vec<u8>>> {
    let events = parse(raw, width)?;
    let Some(event) = events.iter().find(|event| event.path == path) else {
        return Ok(None);
    };
    if event.counterpart != counterpart || expected.is_some_and(|kind| kind != event.kind) {
        return Err(invalid(INVALID).into());
    }
    let raw = raw.strip_suffix(&[0]).ok_or_else(|| invalid(INVALID))?;
    let mut fields = raw.split(|b| *b == 0);
    let mut matched = None;
    while let Some(header) = fields.next() {
        let first = fields.next().ok_or_else(|| invalid(INVALID))?;
        let second = if header.ends_with(b" R100") {
            Some(fields.next().ok_or_else(|| invalid(INVALID))?)
        } else {
            None
        };
        if first == path || second == Some(path) {
            if matched.is_some() {
                return Err(invalid(INVALID).into());
            }
            let mut bytes = header.to_vec();
            bytes.push(0);
            bytes.extend(first);
            bytes.push(0);
            if let Some(second) = second {
                bytes.extend(second);
                bytes.push(0);
            }
            matched = Some(bytes);
        }
    }
    matched.ok_or_else(|| invalid(INVALID).into()).map(Some)
}

struct Comparison<'a> {
    repo: &'a Path,
    revision: &'a str,
    parent: &'a str,
    path: &'a [u8],
    counterpart: Option<&'a [u8]>,
    renames: bool,
    expected: Option<Kind>,
}

fn patch(
    compare: Comparison<'_>,
    budget: &mut Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<(bool, Option<String>)> {
    budget.check(cancelled)?;
    if budget.raw == 0 || budget.response == 0 {
        return Err(invalid(STOP).into());
    }
    let raw = bounded_output(
        comparison(
            compare.repo,
            compare.revision,
            compare.parent,
            compare.renames,
            false,
        ),
        None,
        budget.raw,
    )?;
    budget.raw -= raw.len() as u64;
    budget.check(cancelled)?;
    let Some(proof) = proof(
        &raw,
        compare.revision.len(),
        compare.path,
        compare.counterpart,
        compare.expected,
    )?
    else {
        return Ok((false, None));
    };
    let mut git = comparison(
        compare.repo,
        compare.revision,
        compare.parent,
        compare.renames,
        true,
    );
    git.arg(argument(compare.path)?);
    if let Some(other) = compare.counterpart {
        git.arg(argument(other)?);
    }
    let data = bounded_output(git, None, budget.response as u64 + proof.len() as u64 + 1)?;
    budget.check(cancelled)?;
    let bytes = data
        .strip_prefix(proof.as_slice())
        .and_then(|v| v.strip_prefix(&[0]))
        .filter(|v| v.starts_with(b"diff --git "))
        .ok_or_else(|| invalid(INVALID))?;
    if bytes.len() > budget.response {
        return Err(invalid(STOP).into());
    }
    budget.response -= bytes.len();
    Ok((
        true,
        String::from_utf8(bytes.to_vec())
            .ok()
            .filter(|s| !s.contains('\0')),
    ))
}

fn repo<'a>(input: &'a Query, commit: &SelectedCommit) -> Result<&'a Path> {
    input
        .selection
        .selected
        .iter()
        .find(|g| {
            g.source == commit.source
                && g.member_id == commit.member_id
                && g.query.selection.as_deref() == Some(commit.commit.as_str())
        })
        .map(|g| g.query.path.as_path())
        .ok_or_else(|| invalid(STOP).into())
}

fn empty(width: usize) -> Result<&'static str> {
    match width {
        40 => Ok(EMPTY_SHA1),
        64 => Ok(EMPTY_SHA256),
        _ => Err(invalid(INVALID).into()),
    }
}

// The example pairs R100 paths. Ordinary logs retain separate deletion
// and addition records, and must reproduce that exact status in each edge.
enum EdgePath<'a> {
    Paired(&'a [u8]),
    Literal(&'a [u8]),
}

fn separate(
    input: &Query,
    row: &Row,
    report: &Report,
    path: EdgePath<'_>,
    reason: &'static str,
    budget: &mut Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<View> {
    let (path, renames) = match path {
        EdgePath::Paired(path) => (path, true),
        EdgePath::Literal(path) => (path, false),
    };
    let mut edges = Vec::new();
    for event in &row.changes {
        let commit = report
            .selected
            .get(event.selected)
            .ok_or_else(|| invalid(INVALID))?;
        let counterpart = event.counterpart.as_deref().map(decode).transpose()?;
        let (found, text) = patch(
            Comparison {
                repo: repo(input, commit)?,
                revision: &commit.commit,
                parent: commit.parent.as_deref().unwrap_or("--root"),
                path,
                counterpart: counterpart.as_deref(),
                renames,
                expected: (!renames).then_some(event.kind),
            },
            budget,
            cancelled,
        )?;
        if !found {
            return Err(invalid(STOP).into());
        }
        edges.push(Edge {
            commit: commit.clone(),
            kind: event.kind,
            counterpart: event.counterpart.clone(),
            text,
        });
    }
    Ok(View::Separate {
        source: row.source,
        token: row.token.clone(),
        reason,
        edges,
    })
}

/// Read one verified union row again. The native host must additionally
/// bind the row to its selection ticket and run this in the cancellable
/// worker process. No net range when any unselected edge would be included.
pub fn read(input: Query, cancelled: impl Fn() -> bool) -> Result<View> {
    let mut budget = Budget {
        start: Instant::now(),
        raw: MAX_RAW,
        events: 0,
        response: MAX_PATCH,
    };
    let report = inspect(input.selection.clone(), &cancelled)?;
    budget.check(&cancelled)?;
    let path = decode(&input.token)?;
    let row = report
        .rows
        .iter()
        .find(|r| r.source == input.source && r.token == input.token)
        .ok_or_else(|| invalid(STOP))?;
    if row
        .changes
        .iter()
        .any(|c| matches!(c.kind, Kind::RenamedFrom | Kind::RenamedTo))
    {
        let result = separate(
            &input,
            row,
            &report,
            EdgePath::Paired(&path),
            "Renamed path: individual selected comparisons.",
            &mut budget,
            &cancelled,
        )?;
        return finish(result, &input, &report, &budget, &cancelled);
    }
    let Some(selected) = chain(&report) else {
        let result = separate(
            &input,
            row,
            &report,
            EdgePath::Paired(&path),
            "Selected commits are not one contiguous first-parent chain.",
            &mut budget,
            &cancelled,
        )?;
        return finish(result, &input, &report, &budget, &cancelled);
    };
    let result = accumulated(&input, row, &path, selected, &mut budget, &cancelled)?;
    finish(result, &input, &report, &budget, &cancelled)
}

fn accumulated(
    input: &Query,
    row: &Row,
    path: &[u8],
    selected: Vec<SelectedCommit>,
    budget: &mut Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<View> {
    let oldest = selected.first().ok_or_else(|| invalid(INVALID))?;
    let newest = selected.last().ok_or_else(|| invalid(INVALID))?;
    let base = oldest.parent.clone();
    let revision = newest.commit.clone();
    // A root-to-tip comparison needs the empty tree, not --root on a
    // non-root newest commit (which would show only its latest edge).
    let parent = base.as_deref().unwrap_or(empty(revision.len())?);
    let (found, text) = patch(
        Comparison {
            repo: repo(input, newest)?,
            revision: &revision,
            parent,
            path,
            counterpart: None,
            renames: false,
            expected: None,
        },
        budget,
        cancelled,
    )?;
    Ok(View::Accumulated {
        source: row.source,
        token: row.token.clone(),
        base,
        revision,
        selected,
        no_net_changes: !found,
        text,
    })
}

fn finish(
    result: View,
    input: &Query,
    before: &Report,
    budget: &Budget,
    cancelled: &impl Fn() -> bool,
) -> Result<View> {
    budget.check(cancelled)?;
    let after = inspect(input.selection.clone(), cancelled)?;
    budget.check(cancelled)?;
    if serde_json::to_vec(before)? != serde_json::to_vec(&after)? {
        return Err(invalid(STOP).into());
    }
    // JSON escaping and repeated commit metadata are bounded too.
    if serde_json::to_vec(&result)?.len() > 2 * MAX_PATCH {
        return Err(invalid(STOP).into());
    }
    Ok(result)
}
