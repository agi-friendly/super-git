//! A row number is meaningful only inside the exact report shown to this
//! window. Derive the path in the worker, never from a rendered label.
use super::super::inspect_log;
use super::*;
use sha2::{Digest, Sha256};
use std::time::Duration;

const MERGE: &str = "A merge is selected. Each comparison uses parent 1.";
const GAP: &str = "Selected commits are not one contiguous first-parent chain.";
const AMBIGUOUS: &str = "Path history is ambiguous. Showing individual selected comparisons.";

fn verified(selection: &Request, expected: &[u8; 32], stop: &impl Fn() -> bool) -> Result<Report> {
    if stop() {
        return Err(invalid(STOP).into());
    }
    let report = inspect_log(selection.clone(), stop)?;
    let digest: [u8; 32] = Sha256::digest(serde_json::to_vec(&report)?).into();
    if &digest != expected || stop() {
        return Err(invalid(STOP).into());
    }
    Ok(report)
}

fn literal(token: &str) -> Result<Vec<u8>> {
    let bytes = decode(token)?;
    let name = std::str::from_utf8(&bytes).map_err(|_| invalid(INVALID))?;
    // Git for Windows translates some names before applying even a literal
    // pathspec. Never try variants, device names, ADS or short-name aliases.
    #[cfg(windows)]
    if name.split('/').any(|part| {
        !crate::git::log::windows_identity::ordinary_dos_component(part)
            || part.contains('~')
            || part.encode_utf16().count() > 255
    }) {
        return Err(invalid(INVALID).into());
    }
    if name
        .split('/')
        .any(|part| part.eq_ignore_ascii_case(".git"))
    {
        return Err(invalid(INVALID).into());
    }
    argument(&bytes)?;
    Ok(bytes)
}

// A deletion followed by a new lifetime cannot be presented as an edit.
// Paired additions/deletions in one commit could be a move. Keep them as
// separate raw paths even when their contents happen to be identical.
fn ambiguous(report: &Report, row: &Row, order: &[SelectedCommit]) -> bool {
    let mut deleted = false;
    for commit in order {
        let Some(event) = row
            .changes
            .iter()
            .find(|event| report.selected[event.selected].commit == commit.commit)
        else {
            continue;
        };
        if deleted {
            return true;
        }
        let opposite = match event.kind {
            Kind::Modified => continue,
            Kind::Added => Kind::Deleted,
            Kind::Deleted => {
                deleted = true;
                Kind::Added
            }
            _ => return true,
        };
        if report.rows.iter().any(|other| {
            other
                .changes
                .iter()
                .any(|change| change.selected == event.selected && change.kind == opposite)
        }) {
            return true;
        }
    }
    false
}

/// Only the native owner may supply positions, digest and row. The worker
/// must enforce its hard process limit in addition to cooperative cancellation.
pub fn read_log_row(
    selection: Request,
    expected: [u8; 32],
    row_index: usize,
    cancelled: impl Fn() -> bool,
) -> Result<View> {
    let start = Instant::now();
    let stop = || cancelled() || start.elapsed() >= Duration::from_secs(20);
    let mut budget = Budget {
        start,
        raw: MAX_RAW,
        events: 0,
        response: MAX_PATCH,
    };
    let before = verified(&selection, &expected, &stop)?;
    let row = before.rows.get(row_index).ok_or_else(|| invalid(INVALID))?;
    let path = literal(&row.token)?;
    // A literal directory pathspec can include descendants. Check the
    // entire union before even an empty endpoint diff is considered.
    for other in &before.rows {
        let candidate = decode(&other.token)?;
        let (prefix, full) = if path.len() <= candidate.len() {
            (&path, &candidate)
        } else {
            (&candidate, &path)
        };
        if full
            .strip_prefix(prefix.as_slice())
            .is_some_and(|tail| tail.starts_with(b"/"))
        {
            return Err(invalid(INVALID).into());
        }
    }
    let input = Query {
        selection,
        source: row.source,
        token: row.token.clone(),
    };
    let outcome = if before.selected.iter().any(|commit| commit.parent_count > 1) {
        Err(MERGE)
    } else {
        match chain(&before) {
            None => Err(GAP),
            Some(order) if ambiguous(&before, row, &order) => Err(AMBIGUOUS),
            Some(order) => Ok(order),
        }
    };
    let result = match outcome {
        Ok(order) => accumulated(&input, row, &path, order, &mut budget, &stop)?,
        Err(reason) => separate(
            &input,
            row,
            &before,
            EdgePath::Literal(&path),
            reason,
            &mut budget,
            &stop,
        )?,
    };
    budget.check(&stop)?;
    let after = verified(&input.selection, &expected, &stop)?;
    let current = after.rows.get(row_index).ok_or_else(|| invalid(STOP))?;
    if current.token != row.token
        || current.source != row.source
        || current.member_id != row.member_id
        || serde_json::to_vec(&result)?.len() > 2 * MAX_PATCH
        || stop()
    {
        return Err(invalid(STOP).into());
    }
    Ok(result)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::git::log::files::encode;

    #[test]
    fn reject_names_that_cannot_be_proven_as_windows_literals() {
        for name in [
            r"a\b",
            "D:stream",
            "x/.git/name",
            "abc.",
            "a/b ",
            "AUX.rs",
            "con",
            "X~1",
        ] {
            assert!(literal(&encode(name.as_bytes())).is_err());
        }
        let path = "별빛 산책/a.txt".as_bytes();
        assert_eq!(literal(&encode(path)).unwrap(), path);
    }
}
