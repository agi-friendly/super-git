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

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    List {},
    Diff {
        snapshot: String,
        row: usize,
        side: Side,
    },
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
    Diff {
        snapshot: String,
        row: usize,
        side: Side,
        patch: String,
    },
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

fn selected(mut rows: Vec<FileChange>, row: usize, side: Side) -> Result<FileChange, String> {
    let found = rows.get(row).ok_or(STALE)?;
    let missing = match side {
        Side::Staged => matches!(found.index, ' ' | '?'),
        Side::Unstaged => found.worktree == ' ',
    };
    if found.conflict || missing || rows.iter().filter(|r| r.path == found.path).count() != 1 {
        return Err(UNSUPPORTED.into());
    }
    Ok(rows.swap_remove(row))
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
    if scope != Scope::SyntheticLab {
        return Err(UNKNOWN.into());
    }
    compare(library, pin, request, None)
}

// Run only in the dedicated child, with standard configuration sources.
// Never borrow the empty history HOME for a working-tree observation.
#[cfg(target_os = "macos")]
pub fn workspace(checkout: &Checkout, id: usize, request: Request) -> Result<Reply, String> {
    let initial = settings::preflight(checkout)?;
    let settings = settings::capture()?;
    let library = Library::checkout_bound(checkout, id, None).map_err(|_| STALE)?;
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
    let page = status(&target, pin, true)?;
    let rows = page.changes.ok_or(UNKNOWN)?;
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
            let change = selected(rows, row, side)?;
            let path = change.path.clone();
            let result = working_diff::inspect(working_diff::Request {
                path: page.path,
                git_dir: page.git_dir,
                family: page.family,
                instance: page.instance,
                member_id: page.member_id,
                head: page.head,
                branch: page.branch,
                change,
                side,
            })
            .map_err(|_| UNSUPPORTED)?;
            if result.side != side || result.path != path {
                return Err(STALE.into());
            }
            Reply::Diff {
                snapshot,
                row,
                side,
                patch: result.patch,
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
    if serde_json::to_vec(&reply).map_err(|_| UNKNOWN)?.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    Ok(reply)
}

#[cfg(test)]
mod tests;
