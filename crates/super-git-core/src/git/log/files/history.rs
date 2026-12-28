//! Follow paths across the selected ancestry, with one comparison per real
//! parent. A request for a patch must match a row we can derive again.
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use super::{argument, check_path, command, display, Action, Files, Request};
use crate::git::log::{bounded_output, full_id, invalid, parse_log, LogCommit, LOG_FORMAT};
use crate::Result;
use serde::Serialize;

const COMMITS: usize = 64;
const EDGES: usize = 96;
const MAX_RAW: u64 = 8 * 1024 * 1024;
const MAX_PATCH: u64 = 1024 * 1024;
const INVALID: &str = "Cannot verify the local history of this path.";

#[derive(Serialize)]
pub(super) struct Row {
    revision: String,
    parent: Option<String>,
    parent_number: Option<usize>,
    parent_count: usize,
    subject: String,
    status: String,
    label: String,
    previous_label: Option<String>,
}

pub(super) fn read(
    input: &Request,
    path: &[u8],
    directory: bool,
    shallow: bool,
    result: &mut Files,
) -> Result<()> {
    let repo = &input.query.path;
    let start = Instant::now();
    let mut rows = ancestors(repo, &result.selection)?;
    let mut limited = rows.len() > COMMITS;
    rows.truncate(COMMITS);
    let mut budget = MAX_RAW;
    let mut display_budget = MAX_PATCH as usize;
    let mut edges = 0;
    let mut ambiguous = false;
    let mut paths = HashMap::from([(result.selection.as_str(), Some(path.to_vec()))]);

    // Topological order makes all incoming names known before a merge base
    // is visited. Do not invent a single lineage when the names disagree.
    'walk: for row in &rows {
        let Some(Some(name)) = paths.remove(row.sha.as_str()) else {
            continue;
        };
        // A shallow boundary has no visible parents but is not a root.
        if row.parents.is_empty() && shallow {
            continue;
        }
        for i in 0..row.parents.len().max(1) {
            if edges == EDGES || budget == 0 || start.elapsed() >= Duration::from_secs(8) {
                limited = true;
                break 'walk;
            }
            edges += 1;
            let parent = row.parents.get(i).map(String::as_str);
            let git = comparison(repo, &row.sha, parent, directory, false);
            let raw = bounded_output(git, None, budget)?;
            budget -= raw.len() as u64;
            let change = identify(&raw, &name, directory, row.sha.len())?;
            if change.uncertain {
                ambiguous = true;
            }
            if let Some(id) = parent {
                if directory || !matches!(change.status, Some("A" | "T")) {
                    let old = change.previous.unwrap_or(&name);
                    let inherited = paths.entry(id).or_insert_with(|| Some(old.to_vec()));
                    if inherited.as_deref() != Some(old) {
                        *inherited = None;
                        ambiguous = true;
                    }
                }
            }
            let Some(status) = change.status else {
                continue;
            };
            let label = display(&name);
            let previous_label = change.previous.map(display);
            // An octopus merge can repeat a long subject for every parent.
            let cost = 256
                + row.subject.len()
                + label.len()
                + previous_label.as_ref().map_or(0, String::len);
            if cost > display_budget {
                limited = true;
                break 'walk;
            }
            display_budget -= cost;
            if input.action == Action::Diff {
                if input.revision.as_ref() == Some(&row.sha) && input.parent.as_deref() == parent {
                    return patch(repo, row, parent, &name, &change, directory, result);
                }
                continue;
            }
            result.history.push(Row {
                revision: row.sha.clone(),
                parent: parent.map(String::from),
                parent_number: parent.map(|_| i + 1),
                parent_count: row.parents.len(),
                subject: row.subject.clone(),
                status: status.into(),
                label,
                previous_label,
            });
        }
    }
    if input.action == Action::Diff {
        return Err(
            invalid("Choose an available parent comparison in this path's history.").into(),
        );
    }
    let mut notes = Vec::new();
    if limited {
        notes.push("Partial history. Limit of 64 commits, 96 parent comparisons, time or preview size reached.");
    }
    if shallow {
        notes.push("Shallow history. Comparisons without visible parents are omitted.");
    }
    if ambiguous {
        notes.push("Ambiguous earlier names. Their ancestry is omitted.");
    }
    result.partial = !notes.is_empty();
    notes.push(if directory {
        "Folder history uses this exact path, without following folder renames."
    } else {
        "Follows only unambiguous, exact-content file renames."
    });
    result.notice = Some(notes.join(" "));
    Ok(())
}

fn ancestors(repo: &Path, selection: &str) -> Result<Vec<LogCommit>> {
    let mut git = command(repo);
    git.args([
        "log",
        "--topo-order",
        "--no-show-signature",
        "--no-notes",
        "--no-color",
        "--no-decorate",
        "--no-patch",
        "--no-ext-diff",
        "--no-textconv",
        "--encoding=UTF-8",
        "-z",
        LOG_FORMAT,
        &format!("--max-count={}", COMMITS + 1),
        selection,
        "--",
    ]);
    let data = bounded_output(git, None, MAX_PATCH)?;
    let rows = parse_log(&data)?;
    if rows.first().is_none_or(|row| row.sha != selection)
        || rows.len() > COMMITS + 1
        || rows.iter().any(|row| row.sha.len() != selection.len())
    {
        return Err(invalid(INVALID).into());
    }
    Ok(rows)
}

fn comparison(
    repo: &Path,
    revision: &str,
    parent: Option<&str>,
    directory: bool,
    patch: bool,
) -> Command {
    let mut git = command(repo);
    // Do not use attributes from a newer checkout or a local edit to render an older patch.
    git.arg(format!("--attr-source={revision}"));
    git.args([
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
        if directory {
            "--no-renames"
        } else {
            "--find-renames=100%"
        },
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
    git.args([parent.unwrap_or("--root"), revision, "--"]);
    git
}

fn patch(
    repo: &Path,
    row: &LogCommit,
    parent: Option<&str>,
    name: &[u8],
    change: &Change,
    directory: bool,
    result: &mut Files,
) -> Result<()> {
    let mut git = comparison(repo, &row.sha, parent, directory, true);
    if change.uncertain {
        return Err(invalid("Cannot isolate this path in the parent comparison.").into());
    }
    if !name.is_empty() {
        let mut literal = argument(name)?.into_os_string();
        if directory {
            literal.push("/");
        }
        git.arg(literal);
    }
    if let Some(old) = change.previous {
        git.arg(argument(old)?);
    }
    let data = bounded_output(git, None, MAX_PATCH + change.proof.len() as u64 + 1)
        .map_err(|_| invalid("Cannot verify this local patch within 1 MiB."))?;
    // Even a literal pathspec can select descendants when a file becomes
    // a folder. Verify every raw header, mode, object and filename from the
    // same invocation as the patch against this edge's unfiltered evidence.
    let raw = data
        .strip_prefix(change.proof.as_slice())
        .and_then(|tail| tail.strip_prefix(&[0]))
        .filter(|patch| patch.starts_with(b"diff --git "))
        .ok_or_else(|| invalid("Cannot isolate this path in the parent comparison."))?;
    result.text = String::from_utf8(raw.to_vec())
        .ok()
        .filter(|text| !text.contains('\0'));
    if result.text.is_none() {
        result.notice = Some("Binary or non-UTF-8 patch. No text preview.".into());
    }
    Ok(())
}

#[derive(Default)]
struct Change<'a> {
    status: Option<&'a str>,
    previous: Option<&'a [u8]>,
    uncertain: bool,
    proof: Vec<u8>,
}

// Only an R100 record with equal blob IDs and a unique source and destination
// may cross a filename boundary. Git's similarity guesses are not identity.
fn identify<'a>(raw: &'a [u8], name: &[u8], directory: bool, width: usize) -> Result<Change<'a>> {
    let mut change = Change::default();
    if raw.is_empty() {
        return Ok(change);
    }
    let data = raw.strip_suffix(&[0]).ok_or_else(|| invalid(INVALID))?;
    let mut fields = data.split(|b| *b == 0);
    let mut sources = HashMap::new();
    let mut destinations = HashMap::new();
    let mut added = None;
    while let Some(header) = fields.next() {
        let header = std::str::from_utf8(header).map_err(|_| invalid(INVALID))?;
        let parts = header.split(' ').collect::<Vec<_>>();
        let [mode, _, old, new, status] = parts.as_slice() else {
            return Err(invalid(INVALID).into());
        };
        if !mode.starts_with(':')
            || ![old, new].iter().all(|id| full_id(id) && id.len() == width)
            || !matches!(*status, "M" | "A" | "T" | "D" | "R100")
        {
            return Err(invalid(INVALID).into());
        }
        let mut path = || {
            let value = fields.next().ok_or_else(|| invalid(INVALID))?;
            check_path(value)?;
            Ok::<_, crate::SuperGitError>(value)
        };
        let first = path()?;
        let current = if *status == "R100" {
            if old != new || directory {
                return Err(invalid(INVALID).into());
            }
            path()?
        } else {
            first
        };
        let matched = if directory {
            name.is_empty()
                || current
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with(b"/"))
        } else {
            current == name
        };
        if matched {
            change.proof.extend_from_slice(header.as_bytes());
            change.proof.push(0);
            change.proof.extend_from_slice(first);
            change.proof.push(0);
            if *status == "R100" {
                change.proof.extend_from_slice(current);
                change.proof.push(0);
            }
        }
        if directory {
            if matched {
                change.status = Some("folder");
            }
            continue;
        }
        if matches!(*status, "D" | "R100") {
            *sources.entry(*old).or_insert(0) += 1;
        }
        if matches!(*status, "A" | "R100") {
            *destinations.entry(*new).or_insert(0) += 1;
        }
        if current == name {
            if change.status.is_some() {
                return Err(invalid(INVALID).into());
            }
            change.status = Some(status);
            if matches!(*status, "A" | "R100") {
                added = Some(*new);
                change.previous = (*status == "R100").then_some(first);
            }
        }
    }
    if let Some(oid) = added {
        if sources.contains_key(oid)
            && (sources.get(oid) != Some(&1) || destinations.get(oid) != Some(&1))
        {
            change.uncertain = true;
            change.status = Some("A");
            change.previous = None;
        }
    }
    Ok(change)
}
