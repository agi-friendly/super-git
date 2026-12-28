//! Seek without retaining author, date and subject for every skipped row.
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read};

use serde::{Deserialize, Serialize};

use super::{
    catalog, invalid, oid, parse_log, resolve, walk, walk_output, RefPage, RefRequest, LOG_FORMAT,
    PAGE_SIZE,
};
use crate::git::log::read_member_generation;
use crate::Result;

// The ordinary reader remains available beyond these explicit jump limits.
// Bound the duplicate set, the cost of lane updates and the input separately.
const MAX_COMMITS: usize = 200_000;
const MAX_LANES: usize = 256;
const MAX_LINE: u64 = 32 * 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const COMMIT_LIMIT: &str = "Jumps cover up to 200,000 commits. Choose a narrower branch or tag.";
const LANE_LIMIT: &str = "Jumps support up to 256 graph lanes. Choose a narrower branch or tag.";
const LINE_LIMIT: &str = "A graph row exceeds 32 KiB. Choose a narrower branch or tag.";
const BYTE_LIMIT: &str =
    "The graph exceeds the 32 MiB jump limit. Choose a narrower branch or tag.";
const INVALID: &str = "Incomplete or inconsistent history. Reload the log.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowRequest {
    member_id: String,
    kind: Destination,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Destination {
    Oldest,
    Selection,
    Page,
}

#[derive(Debug, Serialize)]
pub struct Window {
    pub offset: usize,
    pub total: usize,
    pub lanes: Vec<String>,
    pub member_id: String,
    pub shallow: bool,
    pub next_sha: Option<String>,
    pub next_parents: Option<Vec<String>>,
}

pub fn read_window(input: RefRequest, request: WindowRequest) -> Result<RefPage> {
    let valid = match request.kind {
        Destination::Oldest => input.offset == 0 && input.selection.is_none(),
        Destination::Selection => input.offset == 0 && input.selection.as_deref().is_some_and(oid),
        Destination::Page if input.offset >= MAX_COMMITS => {
            return Err(invalid(COMMIT_LIMIT).into())
        }
        Destination::Page => input.offset.is_multiple_of(PAGE_SIZE) && input.selection.is_none(),
    };
    if !valid || input.scope.snapshot.as_ref().is_none_or(String::is_empty) {
        return Err(invalid("A jump requires the original snapshot and one destination.").into());
    }
    if read_member_generation(&input.path, &input.git_dir)? != request.member_id {
        return Err(invalid("Checkout changed. Reopen the log.").into());
    }
    let (refs, boundary) = catalog(&input)?;
    let (snapshot, tips) = resolve(&input, &refs, boundary)?;
    if input.scope.snapshot.as_ref() != Some(&snapshot) {
        return Err(invalid("The selected history changed. Refresh the log.").into());
    }
    let length = tips
        .first()
        .ok_or_else(|| invalid("This history is empty."))?
        .len();
    if tips.iter().any(|tip| !oid(tip) || tip.len() != length)
        || input
            .selection
            .as_ref()
            .is_some_and(|id| id.len() != length)
    {
        return Err(invalid("A full commit ID is required.").into());
    }

    // Preserve the ordinary reader's Git order, including ties and shallow
    // boundaries. Never sort by date or pass a saved selection as a root.
    let (mut window, edges) = walk_output(
        &input.path,
        &[
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--no-decorate",
            "--no-patch",
            "--no-ext-diff",
            "--no-textconv",
            "--format=%H%x20%P",
            &format!("--max-count={}", MAX_COMMITS + 1),
        ],
        tips.join("\n") + "\n",
        |pipe| {
            scan(
                BufReader::new(pipe),
                &tips,
                input.offset,
                input.selection.as_deref(),
                request,
            )
        },
    )?;
    window.shallow = boundary.is_some();

    // Only IDs from the verified walk can reach this second command.
    let ids = edges
        .iter()
        .map(|edge| edge.sha.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let data = walk(
        &input.path,
        &[
            "log",
            "--no-walk=unsorted",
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
        ],
        ids,
    )?;
    let commits = parse_log(&data)?;
    if commits.len() != edges.len()
        || commits
            .iter()
            .zip(&edges)
            .any(|(commit, edge)| commit.sha != edge.sha || commit.parents != edge.parents)
    {
        return Err(invalid(INVALID).into());
    }
    let (after, current_boundary) = catalog(&input)?;
    if current_boundary != boundary
        || after != refs
        || read_member_generation(&input.path, &input.git_dir)? != window.member_id
    {
        return Err(invalid("History changed during the jump. Reload the log.").into());
    }
    Ok(RefPage {
        refs,
        snapshot,
        commits,
        next: window.next_sha.as_ref().map(|_| window.offset + PAGE_SIZE),
        next_sha: None,
        next_parents: None,
        shallow: window.shallow,
        window: Some(window),
        selection_available: true,
    })
}

struct Edge {
    sha: String,
    parents: Vec<String>,
}

// Match GraphRow exactly: a new tip starts on the right, its unseen
// parents replace it in order, and shared parents retain their lanes.
fn advance(lanes: &mut Vec<String>, edge: &Edge, tip: bool) -> io::Result<()> {
    let mut at = match lanes.iter().position(|id| id == &edge.sha) {
        Some(index) => {
            lanes.remove(index);
            index
        }
        None if tip => lanes.len(),
        None => return Err(invalid(INVALID)),
    };
    for parent in &edge.parents {
        if !lanes.contains(parent) {
            if lanes.len() == MAX_LANES {
                return Err(invalid(LANE_LIMIT));
            }
            lanes.insert(at, parent.clone());
            at += 1;
        }
    }
    Ok(())
}

fn scan(
    mut reader: impl BufRead,
    tips: &[&str],
    offset: usize,
    selection: Option<&str>,
    request: WindowRequest,
) -> io::Result<(Window, Vec<Edge>)> {
    let mut roots: HashSet<_> = tips.iter().copied().collect();
    let mut seen = HashSet::new();
    let mut lanes = Vec::new();
    let mut edges = Vec::with_capacity(PAGE_SIZE);
    let mut window = Window {
        offset: 0,
        total: 0,
        lanes: Vec::new(),
        member_id: request.member_id,
        shallow: false,
        next_sha: None,
        next_parents: None,
    };
    let mut found = false;
    let mut bytes = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let count = reader.by_ref().take(MAX_LINE + 1).read_line(&mut line)?;
        if count == 0 {
            break;
        }
        bytes += count;
        if count as u64 > MAX_LINE {
            return Err(invalid(LINE_LIMIT));
        }
        if bytes > MAX_BYTES {
            return Err(invalid(BYTE_LIMIT));
        }
        if window.total == MAX_COMMITS {
            return Err(invalid(COMMIT_LIMIT));
        }
        let (sha, parents) = line
            .strip_suffix('\n')
            .and_then(|s| s.split_once(' '))
            .ok_or_else(|| invalid(INVALID))?;
        let valid = |id: &str| id.len() == tips[0].len() && oid(id);
        if !valid(sha) || !seen.insert(sha.to_owned()) {
            return Err(invalid(INVALID));
        }
        let mut edge = Edge {
            sha: sha.to_owned(),
            parents: Vec::new(),
        };
        if !parents.is_empty() {
            for parent in parents.split(' ') {
                if !valid(parent) || seen.contains(parent) {
                    return Err(invalid(INVALID));
                }
                edge.parents.push(parent.to_owned());
            }
        }

        // Keep only the current candidate page and the first row beyond
        // it. Continue checking the graph to prove the reported total.
        if !found && window.total.is_multiple_of(PAGE_SIZE) {
            edges.clear();
            window.offset = window.total;
            window.lanes.clone_from(&lanes);
        }
        advance(&mut lanes, &edge, roots.remove(sha))?;
        found |= match request.kind {
            Destination::Oldest => false,
            Destination::Selection => selection == Some(sha),
            Destination::Page => offset == window.total,
        };
        if edges.len() < PAGE_SIZE {
            edges.push(edge);
        } else if window.next_sha.is_none() {
            window.next_sha = Some(edge.sha);
            window.next_parents = Some(edge.parents);
        }
        window.total += 1;
    }
    if !lanes.is_empty() || !roots.is_empty() || edges.is_empty() {
        return Err(invalid(INVALID));
    }
    if !found && !matches!(request.kind, Destination::Oldest) {
        return Err(invalid("This destination is outside the selected history."));
    }
    Ok((window, edges))
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;

    fn oldest() -> WindowRequest {
        WindowRequest {
            member_id: "member".into(),
            kind: Destination::Oldest,
        }
    }

    #[test]
    fn a_full_last_page_has_no_phantom_continuation() {
        let mut bytes = String::new();
        for number in (2..=100_000).rev() {
            writeln!(bytes, "{number:064x} {:064x}", number - 1).unwrap();
        }
        writeln!(bytes, "{:064x} ", 1).unwrap();
        let (window, page) = scan(
            bytes.as_bytes(),
            &[&format!("{:064x}", 100_000)],
            0,
            None,
            oldest(),
        )
        .unwrap();
        assert_eq!((window.offset, window.total), (99_900, 100_000));
        assert!(window.next_sha.is_none() && window.next_parents.is_none());
        assert_eq!(window.lanes, [format!("{:064x}", 100)]);
        assert_eq!(page.len(), PAGE_SIZE);
        assert_eq!(page[0].sha, window.lanes[0]);
        assert!(page[99].parents.is_empty());
    }

    #[test]
    fn jump_rejects_truncation_duplicates_unrelated_edges_and_overlong_records() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        for bytes in [
            format!("{a} {b}\n"),
            format!("{a} {b}\n{b} "),
            format!("{a} {b}\n{b} {a}\n"),
            format!("{a} {b}\n{b} \n{b} \n"),
            format!("{a} \n{b} \n"),
            format!("{a} {}\n", "a".repeat(MAX_LINE as usize)),
            format!("{a} {b}  {b}\n{b} \n"),
            format!("{a} HEAD\n"),
        ] {
            assert!(scan(bytes.as_bytes(), &[&a], 0, None, oldest()).is_err());
        }
    }

    #[test]
    fn jump_limits_explain_which_graph_bound_was_reached() {
        let tip = "a".repeat(40);
        let oversized = format!("{tip} {}\n", "a".repeat(MAX_LINE as usize));
        let error = scan(oversized.as_bytes(), &[&tip], 0, None, oldest())
            .err()
            .unwrap();
        assert_eq!(error.to_string(), LINE_LIMIT);
        let mut lanes = (0..MAX_LANES).map(|i| format!("{i:040x}")).collect();
        let edge = Edge {
            sha: tip,
            parents: vec!["b".repeat(40)],
        };
        assert_eq!(
            advance(&mut lanes, &edge, true).unwrap_err().to_string(),
            LANE_LIMIT
        );
    }

    #[test]
    fn graph_lanes_preserve_shared_parents_and_merge_order_at_a_page_boundary() {
        let mut bytes = String::new();
        for number in (3..=101).rev() {
            writeln!(bytes, "{number:040x} {:040x}", number - 1).unwrap();
        }
        writeln!(bytes, "{:040x} {:040x} {:040x}", 2, 1, 102).unwrap();
        writeln!(bytes, "{:040x} {:040x}", 102, 1).unwrap();
        writeln!(bytes, "{:040x} ", 1).unwrap();
        let (window, page) = scan(
            bytes.as_bytes(),
            &[&format!("{:040x}", 101)],
            0,
            None,
            oldest(),
        )
        .unwrap();
        assert_eq!(
            window.lanes,
            [format!("{:040x}", 1), format!("{:040x}", 102)]
        );
        assert_eq!(page[0].parents, [window.lanes[0].clone()]);
        assert_eq!(page[0].sha, window.lanes[1]);
    }
}
