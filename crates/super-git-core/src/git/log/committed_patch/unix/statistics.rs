//! Numeric counts from a single committed parent edge, not a working diff.
//! Use the same private object view and exact checkout/page proof as export.
use super::{
    blob_sizes, check_time, common_directory, oid, parent, path_ok, run, stores, verify_row,
    Format, Request, View, LIMIT, MAX_BLOB, MAX_RAW, MAX_ROWS, STALE, TIME, UNSUPPORTED,
};
use crate::git::log::committed_patch::{Statistic, Statistics, StatisticsRequest};
use crate::git::log::invalid;
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::process::Command;
use std::time::Instant;

const RESPONSE: usize = 2 * 1024 * 1024;
type Key<'a> = (Option<&'a [u8]>, &'a [u8]);
type Counts = (Option<u64>, Option<u64>);

struct Raw<'a> {
    status: &'a str,
    gitlink: bool,
}

struct Rows<'a> {
    paths: BTreeMap<Key<'a>, Raw<'a>>,
    blobs: BTreeSet<String>,
}

fn check(deadline: Instant, cancelled: &impl Fn() -> bool) -> Result<()> {
    if cancelled() {
        return Err(invalid(STALE).into());
    }
    check_time(deadline)
}

fn raw_rows(raw: &[u8], width: usize) -> Result<Rows<'_>> {
    let mut rows = Rows {
        paths: BTreeMap::new(),
        blobs: BTreeSet::new(),
    };
    if raw.is_empty() {
        return Ok(rows);
    }
    let mut fields = raw
        .strip_suffix(&[0])
        .ok_or_else(|| invalid(UNSUPPORTED))?
        .split(|b| *b == 0);
    let mut sources = BTreeSet::new();
    let mut destinations = BTreeSet::new();
    while let Some(header) = fields.next() {
        if rows.paths.len() >= MAX_ROWS {
            return Err(invalid(LIMIT).into());
        }
        let text = std::str::from_utf8(header).map_err(|_| invalid(UNSUPPORTED))?;
        let words = text
            .strip_prefix(':')
            .ok_or_else(|| invalid(UNSUPPORTED))?
            .split(' ')
            .collect::<Vec<_>>();
        let [old_mode, new_mode, old, new, status] = words.as_slice() else {
            return Err(invalid(UNSUPPORTED).into());
        };
        let zero = |s: &str| s.len() == width && s.bytes().all(|b| b == b'0');
        let present = |m: &str, id: &str| {
            matches!(m, "100644" | "100755" | "120000" | "160000") && oid(id, width)
        };
        let valid = match *status {
            "A" => *old_mode == "000000" && zero(old) && present(new_mode, new),
            "D" => *new_mode == "000000" && zero(new) && present(old_mode, old),
            "M" | "T" | "R100" => present(old_mode, old) && present(new_mode, new),
            _ => false,
        };
        if !valid || (*status == "R100" && old != new) {
            return Err(invalid(UNSUPPORTED).into());
        }
        let first = fields
            .next()
            .filter(|p| path_ok(p))
            .ok_or_else(|| invalid(UNSUPPORTED))?;
        let second = if *status == "R100" {
            Some(
                fields
                    .next()
                    .filter(|p| path_ok(p) && *p != first)
                    .ok_or_else(|| invalid(UNSUPPORTED))?,
            )
        } else {
            None
        };
        let last = second.unwrap_or(first);
        if (*status != "A" && !sources.insert(first))
            || (*status != "D" && !destinations.insert(last))
        {
            return Err(invalid(UNSUPPORTED).into());
        }
        for (mode, id) in [(*old_mode, *old), (*new_mode, *new)] {
            // Gitlink IDs refer to another repository's commit, not a
            // blob in this checkout; its synthetic line count is not text.
            if !matches!(mode, "000000" | "160000") {
                rows.blobs.insert(id.to_owned());
            }
        }
        let key = (second.map(|_| first), last);
        if rows
            .paths
            .insert(
                key,
                Raw {
                    status,
                    gitlink: [*old_mode, *new_mode].contains(&"160000"),
                },
            )
            .is_some()
        {
            return Err(invalid(UNSUPPORTED).into());
        }
    }
    Ok(rows)
}

fn counts(first: &[u8], second: &[u8]) -> Result<Counts> {
    if first == b"-" && second == b"-" {
        return Ok((None, None));
    }
    let number = |s: &[u8]| {
        if s.is_empty() || (s.len() > 1 && s[0] == b'0') || !s.iter().all(u8::is_ascii_digit) {
            return Err(invalid(UNSUPPORTED));
        }
        std::str::from_utf8(s)
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n <= MAX_BLOB)
            .ok_or_else(|| invalid(LIMIT))
    };
    Ok((Some(number(first)?), Some(number(second)?)))
}

fn numstat(data: &[u8]) -> Result<BTreeMap<Key<'_>, Counts>> {
    let mut result = BTreeMap::new();
    if data.is_empty() {
        return Ok(result);
    }
    let mut fields = data
        .strip_suffix(&[0])
        .ok_or_else(|| invalid(UNSUPPORTED))?
        .split(|b| *b == 0);
    while let Some(record) = fields.next() {
        if result.len() >= MAX_ROWS {
            return Err(invalid(LIMIT).into());
        }
        let mut parts = record.splitn(3, |b| *b == b'\t');
        let added = parts.next().ok_or_else(|| invalid(UNSUPPORTED))?;
        let removed = parts.next().ok_or_else(|| invalid(UNSUPPORTED))?;
        let path = parts.next().ok_or_else(|| invalid(UNSUPPORTED))?;
        let key = if path.is_empty() {
            let first = fields
                .next()
                .filter(|p| path_ok(p))
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            let last = fields
                .next()
                .filter(|p| path_ok(p) && *p != first)
                .ok_or_else(|| invalid(UNSUPPORTED))?;
            (Some(first), last)
        } else {
            if !path_ok(path) {
                return Err(invalid(UNSUPPORTED).into());
            }
            (None, path)
        };
        if result.insert(key, counts(added, removed)?).is_some() {
            return Err(invalid(UNSUPPORTED).into());
        }
    }
    Ok(result)
}

fn token(path: &[u8]) -> String {
    let mut s = String::with_capacity(path.len() * 2);
    for byte in path {
        write!(s, "{byte:02x}").unwrap();
    }
    s
}

fn label(path: &[u8]) -> String {
    let mut label = String::new();
    for part in path.utf8_chunks() {
        label.extend(part.valid().escape_debug());
        for byte in part.invalid() {
            write!(label, "\\x{byte:02x}").unwrap();
        }
    }
    label
}

// Exact raw proof and numstat come from the same isolated Git invocation.
// Never match by decoded Unicode label or assume both lists have same order.
fn join(raw: &[u8], combined: &[u8], width: usize) -> Result<Vec<Statistic>> {
    let rows = raw_rows(raw, width)?;
    let numeric = combined.strip_prefix(raw).ok_or_else(|| invalid(STALE))?;
    let mut numbers = numstat(numeric)?;
    if rows.paths.len() != numbers.len() {
        return Err(invalid(UNSUPPORTED).into());
    }
    let mut result = Vec::new();
    let mut budget = RESPONSE;
    for ((original, path), raw) in rows.paths {
        let (mut added, mut removed) = numbers
            .remove(&(original, path))
            .ok_or_else(|| invalid(UNSUPPORTED))?;
        if raw.gitlink {
            added = None;
            removed = None;
        }
        let row = Statistic {
            status: raw.status.to_owned(),
            token: token(path),
            label: label(path),
            original_token: original.map(token),
            original_label: original.map(label),
            added,
            removed,
        };
        let cost = serde_json::to_vec(&row)?.len() + 1;
        if cost > budget {
            return Err(invalid(LIMIT).into());
        }
        budget -= cost;
        result.push(row);
    }
    if !numbers.is_empty() {
        return Err(invalid(UNSUPPORTED).into());
    }
    Ok(result)
}

fn comparison(view: &View, commit: &str, parent: Option<&str>, numeric: bool) -> Command {
    let mut cmd = view.command();
    cmd.arg(format!("--attr-source={commit}")).args([
        "diff-tree",
        "-r",
        "--no-commit-id",
        "--no-abbrev",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-relative",
        "--no-show-signature",
        "--no-notes",
        "--find-renames=100%",
        "--ignore-submodules=none",
        "--submodule=short",
        "--raw",
        "-z",
    ]);
    if numeric {
        cmd.arg("--numstat");
    }
    cmd.args([parent.unwrap_or("--root"), commit, "--"]);
    cmd
}

pub(in crate::git::log::committed_patch) fn read(
    input: StatisticsRequest,
    cancelled: impl Fn() -> bool,
) -> Result<Statistics> {
    let deadline = Instant::now() + TIME;
    check(deadline, &cancelled)?;
    let request = Request {
        query: input.query,
        member_id: input.member_id,
        parent: input.parent,
        format: Format::Raw,
    };
    let common = common_directory(&request)?;
    let selected = request
        .query
        .selection
        .as_deref()
        .filter(|s| oid(s, s.len()))
        .ok_or_else(|| invalid(STALE))?;
    let width = selected.len();
    let objects = stores(&common, width, deadline)?;
    check(deadline, &cancelled)?;
    let selection = verify_row(&request)?;
    let parent = parent(&selection, request.parent.as_deref(), Format::Raw)?;
    let view = View::create(&common, &selection, &request.query.path)?;
    check(deadline, &cancelled)?;
    if view.verify_commit(&selection.commit, width, deadline)? != selection.parents {
        return Err(invalid(STALE).into());
    }
    if let Some(id) = &parent {
        view.verify_commit(id, width, deadline)?;
    }
    check(deadline, &cancelled)?;
    let raw = run(
        comparison(&view, &selection.commit, parent.as_deref(), false),
        None,
        MAX_RAW,
        deadline,
    )?;
    let rows = raw_rows(&raw, width)?;
    check(deadline, &cancelled)?;
    if !rows.blobs.is_empty() {
        blob_sizes(&view, &rows.blobs, deadline)?;
    }
    check(deadline, &cancelled)?;
    let combined = run(
        comparison(&view, &selection.commit, parent.as_deref(), true),
        None,
        MAX_RAW * 2,
        deadline,
    )?;
    let rows = join(&raw, &combined, width)?;
    check(deadline, &cancelled)?;
    if common_directory(&request)? != common
        || stores(&common, width, deadline)? != objects
        || verify_row(&request)? != selection
    {
        return Err(invalid(STALE).into());
    }
    check(deadline, &cancelled)?;
    let result = Statistics {
        commit: selection.commit,
        parent,
        parent_count: selection.parents.len(),
        rows,
    };
    if serde_json::to_vec(&result)?.len() > RESPONSE {
        return Err(invalid(LIMIT).into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
