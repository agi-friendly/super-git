//! Inspect a single pinned checkout inside the offline worker. The renderer
//! supplies a row from the current list. No path or draft enters this request.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use super_git_core::git::log::{
    self,
    working_diff::{self, Side},
    FileChange,
};

use crate::reader::{Checkout, Library, Repository};

#[cfg(target_os = "macos")]
pub(crate) mod settings;

pub(crate) mod candidate;

const MAX_ROWS: usize = 4096;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const LIMIT: &str = "This checkout exceeds the Changes reader limits. Status unknown.";
const STALE: &str = "The work target or its changes moved. Refresh Changes.";
const UNKNOWN: &str = "Cannot verify the index, working tree or Git filter rules. Status unknown.";
const UNSUPPORTED: &str = "This comparison is unavailable. Refresh Changes or inspect in Git.";

/// The native launch grant determines the scope. Never deserialize this from IPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Workspace,
    Practice,
    SyntheticLab,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    List {},
    Staged {
        snapshot: String,
        rows: Vec<usize>,
    },
    Candidate {
        snapshot: String,
        row: usize,
    },
    Working {
        snapshot: String,
        rows: Vec<usize>,
    },
    Diff {
        snapshot: String,
        row: usize,
        side: Side,
    },
}

impl Request {
    // These comparisons share the displayed list and the pinned native
    // profile. Neither can use a Practice slot or a standalone log grant.
    pub(crate) fn requires_content_pin(&self) -> bool {
        matches!(self, Self::Candidate { .. } | Self::Working { .. })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Reply {
    List {
        name: String,
        branch: Option<String>,
        head: Option<String>,
        snapshot: String,
        rows: Vec<FileChange>,
    },
    Staged {
        snapshot: String,
        rows: Vec<usize>,
        patches: Vec<String>,
        head: Option<String>,
        branch: Option<String>,
        // Only the native host may attach a still-current saved message.
        message: Option<String>,
    },
    Candidate {
        snapshot: String,
        row: usize,
        head: Option<String>,
        branch: Option<String>,
        assessment: candidate::Assessment,
        // Only the owning host can resolve and attach the saved draft.
        message: Option<String>,
    },
    Working {
        snapshot: String,
        rows: Vec<usize>,
        head: String,
        branch: String,
        files: Vec<working_diff::WorkingEdit>,
    },
    Diff {
        snapshot: String,
        row: usize,
        side: Side,
        patch: String,
    },
}

impl Reply {
    pub fn bounded(self) -> Result<Self, String> {
        if serde_json::to_vec(&self).map_err(|_| UNKNOWN)?.len() > MAX_BYTES {
            return Err(LIMIT.into());
        }
        Ok(self)
    }
}

pub fn check_scope(scope: Scope) -> Result<(), String> {
    if scope == Scope::Practice || !cfg!(target_os = "macos") {
        return Err("Working status unavailable for this window.".into());
    }
    Ok(())
}

// The approved lab checkout has a real index and no linked worktrees. The
// history reader does not inspect the index because it only needs objects.
fn check_lab(target: &Checkout) -> Result<(), String> {
    if !target.main
        || target.git_dir.as_os_str() != target.path.join(".git").as_os_str()
        || !matches!(
            std::fs::symlink_metadata(target.git_dir.join("worktrees")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        )
    {
        return Err(STALE.into());
    }
    let index = std::fs::symlink_metadata(target.git_dir.join("index")).map_err(|_| UNKNOWN)?;
    if !index.is_file() || index.len() > 8 * 1024 * 1024 {
        return Err(UNKNOWN.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if index.nlink() != 1 {
            return Err(UNKNOWN.into());
        }
    }
    Ok(())
}

fn status(
    target: &Checkout,
    pin: &Repository,
    include_changes: bool,
) -> Result<log::LogPage, String> {
    let page = log::read_desktop_log_at(
        log::LogRequest {
            path: target.path.clone(),
            family: Some(target.family.clone()),
            git_dir: Some(target.git_dir.clone()),
            cursor: None,
            selection: None,
            metadata_only: true,
            include_changes,
        },
        &target.path,
    )
    .map_err(|_| UNKNOWN)?;
    if page.path.as_os_str() != target.path.as_os_str()
        || page.git_dir.as_os_str() != target.git_dir.as_os_str()
        || page.family != target.family
        || page.instance != target.instance
        || page.member_id != target.member_id
        || page.branch != pin.branch
        || page.head != pin.head
    {
        return Err(STALE.into());
    }
    if page.changes_error.is_some() {
        return Err(UNKNOWN.into());
    }
    Ok(page)
}

// This binds positions to the exact status records, including both rename
// paths. The actual file contents are observed later by working_diff::inspect.
fn snapshot(pin: &Repository, rows: &[FileChange]) -> Result<String, String> {
    if rows.len() > MAX_ROWS {
        return Err(LIMIT.into());
    }
    let data = serde_json::to_vec(&("changes.v1", &pin.identity, &pin.head, &pin.branch, rows))
        .map_err(|_| UNKNOWN)?;
    if data.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    Ok(format!("{:x}", Sha256::digest(data)))
}

fn selected(rows: &[FileChange], row: usize, side: Side) -> Result<FileChange, String> {
    let found = rows.get(row).ok_or(STALE)?;
    let missing = match side {
        Side::Staged => matches!(found.index, ' ' | '?'),
        Side::Unstaged => found.worktree == ' ',
    };
    if found.conflict || missing || rows.iter().filter(|r| r.path == found.path).count() != 1 {
        return Err(UNSUPPORTED.into());
    }
    Ok(FileChange {
        path: found.path.clone(),
        original: found.original.clone(),
        index: found.index,
        worktree: found.worktree,
        conflict: found.conflict,
    })
}

fn comparison(page: &log::LogPage, change: FileChange, side: Side) -> working_diff::Request {
    working_diff::Request {
        path: page.path.clone(),
        git_dir: page.git_dir.clone(),
        family: page.family.clone(),
        instance: page.instance.clone(),
        member_id: page.member_id.clone(),
        head: page.head.clone(),
        branch: page.branch.clone(),
        change,
        side,
    }
}

fn patch(page: &log::LogPage, change: FileChange, side: Side) -> Result<String, String> {
    let path = change.path.clone();
    let result = working_diff::inspect(comparison(page, change, side)).map_err(|_| UNSUPPORTED)?;
    if result.side != side || result.path != path || result.patch.is_empty() {
        return Err(STALE.into());
    }
    Ok(result.patch)
}

pub(crate) fn working_selection(rows: &[FileChange], chosen: &[usize]) -> Result<(), String> {
    // Only whole tracked modifications have a regular file on both sides.
    // A partial answer could conceal a replacement or a second Git path.
    if !(1..=8).contains(&chosen.len()) || crate::preview::validate_rows(rows).is_err() {
        return Err(UNSUPPORTED.into());
    }
    for (pos, &id) in chosen.iter().enumerate() {
        let row = rows.get(id).ok_or(STALE)?;
        if chosen[..pos].contains(&id) || row.worktree != 'M' || !matches!(row.index, ' ' | 'M') {
            return Err(UNSUPPORTED.into());
        }
    }
    Ok(())
}

// Keep policy, account lookup and shadow staging out of this read.
// The native comparison test checks the same result against a sealed
// Stage plan without importing a writer into the ordinary application.
pub(crate) fn working_edits(
    page: &log::LogPage,
    rows: &[FileChange],
    chosen: &[usize],
    index: &[u8; 32],
) -> Result<Vec<working_diff::WorkingEdit>, String> {
    working_selection(rows, chosen)?;
    #[cfg(target_os = "macos")]
    settings::check_working_locks(&page.git_dir, page.branch.as_deref().ok_or(UNSUPPORTED)?)?;
    let requests = chosen
        .iter()
        .map(|&id| comparison(page, rows[id].clone(), Side::Unstaged))
        .collect();
    working_diff::inspect_working_set(requests, index).map_err(|_| UNSUPPORTED.into())
}

fn staged(rows: &[FileChange], chosen: &[usize]) -> Result<Vec<FileChange>, String> {
    // Each patch has its own Git-side recheck. Keep the whole review
    // inside the same bounded, cancellable worker without partial replies.
    // Kept and excluded rows are part of this comparison too. A second
    // entry at any displayed path would make those lists ambiguous.
    let mut seen = std::collections::BTreeSet::new();
    if !(1..=8).contains(&chosen.len())
        || rows
            .iter()
            .any(|r| r.conflict || !seen.insert(r.path.as_str()))
    {
        return Err(UNSUPPORTED.into());
    }
    let mut files = Vec::with_capacity(chosen.len());
    for (pos, &row) in chosen.iter().enumerate() {
        if chosen[..pos].contains(&row) {
            return Err(STALE.into());
        }
        files.push(selected(rows, row, Side::Staged)?);
    }
    Ok(files)
}

/// The caller also checks that the window still owns this pin and request
/// generation when returning a result from the one-shot worker.
pub fn read(
    scope: Scope,
    library: &Library,
    pin: &Repository,
    request: Request,
) -> Result<Reply, String> {
    check_scope(scope)?;
    if scope != Scope::SyntheticLab
        || matches!(request, Request::Staged { .. })
        || request.requires_content_pin()
    {
        return Err(UNKNOWN.into());
    }
    compare(library, pin, request, None)
}

// Run only in the dedicated child, with standard configuration sources.
// Never borrow the empty history HOME for a working-tree observation.
#[cfg(target_os = "macos")]
pub fn workspace(
    checkout: &Checkout,
    id: usize,
    request: Request,
    boundary: Option<&std::path::Path>,
) -> Result<Reply, String> {
    if request.requires_content_pin() && (!crate::STANDARD_ORGANIZER || boundary.is_some()) {
        return Err(UNSUPPORTED.into());
    }
    if let Request::Working { rows, .. } = &request {
        if !checkout.main
            || checkout.scope.is_some()
            || checkout.git_dir.as_os_str() != checkout.path.join(".git").as_os_str()
            || !(1..=8).contains(&rows.len())
        {
            return Err(UNSUPPORTED.into());
        }
    }
    let initial = settings::preflight(checkout)?;
    let settings = settings::capture()?;
    let library = Library::checkout_bound(checkout, id, boundary).map_err(|_| STALE)?;
    let repos = library.catalog();
    let [pin] = repos.as_slice() else {
        return Err(STALE.into());
    };
    if pin.id != id || pin.identity != checkout.identity {
        return Err(STALE.into());
    }
    let index = match initial {
        Some(digest) => digest,
        None if pin.head.is_none() => Sha256::digest(b"unborn").into(),
        None => return Err(UNKNOWN.into()),
    };
    if settings::preflight(checkout)? != initial || settings::capture()? != settings {
        return Err(STALE.into());
    }
    let answer = compare(&library, pin, request, Some(&index))?;
    library.location(id).map_err(|_| STALE)?;
    if let Reply::Working { branch, .. } = &answer {
        settings::check_working_locks(&checkout.git_dir, branch)?;
    }
    if settings::preflight(checkout)? != initial || settings::capture()? != settings {
        return Err(STALE.into());
    }
    Ok(answer)
}

fn compare(
    library: &Library,
    pin: &Repository,
    request: Request,
    index: Option<&[u8; 32]>,
) -> Result<Reply, String> {
    if let Request::Diff { snapshot, row, .. } = &request {
        if snapshot.len() != 64 || *row >= MAX_ROWS {
            return Err(STALE.into());
        }
    }
    let target = library.location(pin.id).map_err(|_| STALE)?;
    if !pin.available || pin.identity.is_empty() || target.identity != pin.identity {
        return Err(STALE.into());
    }
    if index.is_none() {
        check_lab(&target)?;
    }
    let mut page = status(&target, pin, true)?;
    let rows = page.changes.take().ok_or(UNKNOWN)?;
    let mut snapshot = snapshot(pin, &rows)?;
    if let Some(index) = index {
        // The same MM row can describe two different index versions.
        let mut hash = Sha256::new();
        hash.update(snapshot.as_bytes());
        hash.update(index);
        snapshot = format!("{:x}", hash.finalize());
    }
    let reply = match request {
        Request::List {} => Reply::List {
            name: target.name.clone(),
            branch: page.branch,
            head: page.head,
            snapshot,
            rows,
        },
        Request::Diff {
            snapshot: expected,
            row,
            side,
        } => {
            if expected != snapshot {
                return Err(STALE.into());
            }
            let change = selected(&rows, row, side)?;
            Reply::Diff {
                snapshot,
                row,
                side,
                patch: patch(&page, change, side)?,
            }
        }
        Request::Candidate {
            snapshot: expected,
            row,
        } => {
            if !crate::STANDARD_ORGANIZER || expected != snapshot {
                return Err(STALE.into());
            }
            let assessment = candidate::observe(&target, &page, &rows, row, index.ok_or(STALE)?)?;
            if status(&target, pin, true)?.changes.as_ref() != Some(&rows) {
                return Err(STALE.into());
            }
            Reply::Candidate {
                snapshot,
                row,
                head: page.head,
                branch: page.branch,
                assessment,
                message: None,
            }
        }
        Request::Working {
            snapshot: expected,
            rows: chosen,
        } => {
            if !crate::STANDARD_ORGANIZER || expected != snapshot {
                return Err(STALE.into());
            }
            let head = page.head.as_ref().ok_or(UNSUPPORTED)?;
            let branch = page
                .branch
                .as_ref()
                .filter(|b| **b == target.branch)
                .ok_or(UNSUPPORTED)?;
            let files = working_edits(&page, &rows, &chosen, index.ok_or(STALE)?)?;
            if status(&target, pin, true)?.changes.as_ref() != Some(&rows) {
                return Err(STALE.into());
            }
            Reply::Working {
                snapshot,
                rows: chosen,
                head: head.clone(),
                branch: branch.clone(),
                files,
            }
        }
        Request::Staged {
            snapshot: expected,
            rows: chosen,
        } => {
            if index.is_none() || expected != snapshot {
                return Err(STALE.into());
            }
            let files = staged(&rows, &chosen)?;
            let mut patches = Vec::with_capacity(files.len());
            let mut budget = 2 * 1024 * 1024usize;
            for file in files {
                // Each comparison is an independent read. Do not publish
                // a set assembled across two observed index versions.
                #[cfg(target_os = "macos")]
                if settings::preflight(&target)?.as_ref() != index {
                    return Err(STALE.into());
                }
                let text = patch(&page, file, Side::Staged)?;
                budget = budget.checked_sub(text.len()).ok_or(LIMIT)?;
                patches.push(text);
            }
            // An external edit can change the displayed exclusions while the
            // selected index entries remain identical. Drop the entire set.
            if status(&target, pin, true)?.changes.as_ref() != Some(&rows) {
                return Err(STALE.into());
            }
            Reply::Staged {
                snapshot,
                rows: chosen,
                patches,
                branch: page.branch,
                head: page.head,
                message: None,
            }
        }
    };
    status(&target, pin, false)?;
    if library.location(pin.id).map_err(|_| STALE)? != target {
        return Err(STALE.into());
    }
    if index.is_none() {
        check_lab(&target)?;
    }
    reply.bounded()
}

#[cfg(test)]
mod tests;
