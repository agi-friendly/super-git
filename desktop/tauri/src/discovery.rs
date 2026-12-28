//! One explicit search in an isolated worker. The host keeps the cursor and
//! scoped grants private. Neither a saved root nor a preview registers rows.
use std::path::{Path, PathBuf};

use crate::reader::Checkout;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
mod darwin;
#[cfg(windows)]
pub(crate) mod windows;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    root_id: String,
    walk_id: String,
    checked: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub root: PathBuf,
    pub root_id: String,
    pub entries: Vec<Checkout>,
    pub issues: Vec<Issue>,
    pub issue_count: usize,
    pub directories: usize,
    pub checked: usize,
    pub remaining: usize,
    pub partial: Option<String>,
    pub next: Option<Cursor>,
}

pub fn scan(root: &Path, prior: Option<&Cursor>) -> Result<Batch, String> {
    run(root, prior.map(|cursor| cursor.root_id.as_str()), prior)
}

pub fn scan_saved(root: &Path, root_id: &str) -> Result<Batch, String> {
    run(root, Some(root_id), None)
}

#[cfg(target_os = "macos")]
pub use darwin::{approval_witness, verify_root};

#[cfg(target_os = "macos")]
fn run(root: &Path, expected: Option<&str>, prior: Option<&Cursor>) -> Result<Batch, String> {
    use crate::reader::Library;
    use darwin::{Walk, CHANGED, TIMEOUT};
    use std::time::{Duration, Instant};

    const STEP: usize = 100;
    let deadline = Instant::now() + Duration::from_secs(15);
    let walk = Walk::collect(root, expected, deadline)?;
    let walk_id = walk.digest();
    let start = match prior {
        Some(cursor)
            if cursor.walk_id == walk_id
                && cursor.checked > 0
                && cursor.checked.is_multiple_of(STEP)
                && cursor.checked < walk.markers.len() =>
        {
            cursor.checked
        }
        Some(_) => return Err(CHANGED.into()),
        None => 0,
    };
    // Directory issues belong to the walk, not to each subsequent Git batch.
    let mut issues = if prior.is_none() {
        walk.issues.clone()
    } else {
        Default::default()
    };
    let mut entries = Vec::new();
    let mut checked = start;
    let mut timed_out = false;
    for marker in walk.markers.iter().skip(start).take(STEP) {
        if Instant::now() >= deadline {
            timed_out = true;
            break;
        }
        walk.recheck(marker)?;
        // Never use direct registration for a missing or refused scoped
        // checkout. That would allow a lookup outside the selected parent.
        let result = Library::preview_scoped(root, &marker.path, None);
        if Instant::now() >= deadline {
            timed_out = true;
            break;
        }
        checked += 1;
        match result {
            Ok(entry) => entries.push(entry),
            Err(reason) => issues.add(&marker.path, reason),
        }
    }
    if !timed_out {
        walk.recheck_all(deadline)?;
    }
    let root_id = walk.root_id;
    verify_root(root, &root_id)?;
    let remaining = walk.markers.len() - checked;
    let next = (!timed_out && remaining != 0).then(|| Cursor {
        root_id: root_id.clone(),
        walk_id,
        checked,
    });
    let partial = if timed_out {
        Some(TIMEOUT)
    } else {
        walk.partial
            .or((remaining != 0).then_some("Continue to check more worktrees."))
    };
    Ok(Batch {
        root: root.to_owned(),
        root_id,
        entries,
        issues: issues.rows,
        issue_count: issues.count,
        directories: walk.directories,
        checked,
        remaining,
        partial: partial.map(str::to_owned),
        next,
    })
}

// Direct selection has distinct authority. Until the engine can bind
// scoped pointers on Windows, never widen a parent search to that grant.
#[cfg(not(target_os = "macos"))]
const UNAVAILABLE: &str = "Parent search is unavailable here. Choose an exact checkout instead.";

#[cfg(not(target_os = "macos"))]
fn run(_: &Path, _: Option<&str>, _: Option<&Cursor>) -> Result<Batch, String> {
    Err(UNAVAILABLE.into())
}

#[cfg(not(target_os = "macos"))]
pub fn verify_root(_: &Path, _: &str) -> Result<(), String> {
    Err(UNAVAILABLE.into())
}

#[cfg(not(target_os = "macos"))]
pub fn approval_witness(_: &Path, _: &Checkout) -> Result<String, String> {
    Err(UNAVAILABLE.into())
}
