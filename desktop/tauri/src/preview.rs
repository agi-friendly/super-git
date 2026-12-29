//! Read a whole-file review for the sealed Manager example. The worker
//! authenticates the example before calling this module. Neither the
//! generated plan nor a way to execute it crosses the display boundary.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use super_git_core::git::{
    local_commit::{self, stage, CommitInput, CommitScope},
    log::FileChange,
};

use crate::{
    changes::{self, Scope},
    reader::{Library, Repository},
};

#[cfg(test)]
mod tests;
#[cfg(unix)]
pub(crate) mod witness;

pub(crate) const HEAD: &str = "f47942f0d2e597549611eefa2accb3b69471cf6c";
const STALE: &str = "The example, its index or its files changed. Refresh Changes.";
const SELECTION: &str = "Choose 1 to 128 distinct files with the requested version.";
const UNSUPPORTED: &str = "Cannot verify a complete review of these example files.";
const LARGE: &str = "The review exceeds the display limit. Choose fewer files.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Version {
    Staged,
    Working,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub snapshot: String,
    pub rows: Vec<usize>,
    pub version: Version,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub snapshot: String,
    pub rows: Vec<usize>,
    pub version: Version,
    pub branch: String,
    pub head: String,
    pub paths: Vec<String>,
    pub overwrites: Vec<String>,
    pub remaining_staged: Vec<String>,
    pub patch: String,
    pub excluded: Vec<String>,
    pub excluded_patch: String,
    pub author: Option<String>,
    pub committer: Option<String>,
    pub blockers: Vec<String>,
    pub message: Option<String>,
}

fn status(library: &Library, pin: &Repository, expected: &str) -> Result<Vec<FileChange>, String> {
    match changes::read(Scope::SyntheticLab, library, pin, changes::Request::List {})? {
        changes::Reply::List { snapshot, rows, .. } if snapshot == expected => Ok(rows),
        _ => Err(STALE.into()),
    }
}

pub(crate) fn selected(request: &Request, rows: &[FileChange]) -> Result<Vec<String>, String> {
    validate_rows(rows)?;
    if !(1..=128).contains(&request.rows.len()) {
        return Err(SELECTION.into());
    }
    let mut paths = BTreeSet::new();
    for &id in &request.rows {
        let row = rows.get(id).ok_or(STALE)?;
        let present = match request.version {
            Version::Working => matches!(row.worktree, 'M' | 'D' | '?'),
            Version::Staged => matches!(row.index, 'A' | 'M' | 'D'),
        };
        if !present || !paths.insert(row.path.clone()) {
            return Err(SELECTION.into());
        }
    }
    Ok(paths.into_iter().collect())
}

pub(crate) fn validate_rows(rows: &[FileChange]) -> Result<(), String> {
    // A status row can represent a rename or share a path with another
    // state. Never turn a partial choice into an implicit second path.
    let mut names = BTreeSet::new();
    for row in rows {
        if row.conflict
            || row.original.is_some()
            || row
                .path
                .split('/')
                .any(|name| matches!(name, "" | "." | "..") || name.eq_ignore_ascii_case(".git"))
            || !names.insert(&row.path)
            || !matches!(
                (row.index, row.worktree),
                ('?', '?') | ('M' | 'A', ' ' | 'M' | 'D') | (' ', 'M' | 'D') | ('D', ' ')
            )
        {
            return Err(UNSUPPORTED.into());
        }
    }
    Ok(())
}

pub fn inspect(
    library: &Library,
    pin: &Repository,
    request: Request,
    message: Option<&str>,
) -> Result<Reply, String> {
    changes::check_scope(Scope::SyntheticLab)?;
    if request.snapshot.len() != 64
        || !pin.available
        || pin.head.as_deref() != Some(HEAD)
        || pin.branch.as_deref() != Some("main")
    {
        return Err(STALE.into());
    }
    let target = library.location(pin.id)?;
    if !target.main
        || !target.path.ends_with("repos/Map 1k")
        || target.identity != pin.identity
        || target.instance.is_empty()
        || target.member_id.is_empty()
    {
        return Err(STALE.into());
    }
    let rows = status(library, pin, &request.snapshot)?;
    let paths = selected(&request, &rows)?;
    // Porcelain status and its row digest can stay identical after a
    // same-size edit. Bind both sides of the review to the observed bytes.
    #[cfg(unix)]
    let before = witness::read(&target.path, &rows, request.version, &paths)?;
    let reply = match request.version {
        Version::Staged => {
            if message.is_some_and(|text| text.len() > 65_536 || text.contains('\0')) {
                return Err("The saved draft cannot fit a safe review.".into());
            }
            let input = CommitInput {
                path: target.path.clone(),
                git_dir: target.git_dir.clone(),
                member_id: target.member_id.clone(),
                family: target.family.clone(),
                instance: target.instance.clone(),
                branch: "main".into(),
                head: HEAD.into(),
                work_id: None,
                scope: CommitScope::Selected,
                selected: paths.clone(),
                // An absent current draft must keep the core's message
                // blocker. A placeholder would misrepresent readiness.
                message: message.unwrap_or_default().to_owned(),
            };
            let review = local_commit::preview(&input)
                .map_err(|_| UNSUPPORTED)?
                .review;
            #[cfg(unix)]
            if review.index_hash != before.index_hash() {
                return Err(STALE.into());
            }
            Reply {
                snapshot: request.snapshot,
                rows: request.rows,
                version: request.version,
                head: review.head,
                branch: review.branch,
                paths: review.staged_paths,
                overwrites: vec![],
                remaining_staged: review.remaining_staged,
                patch: review.staged_diff,
                excluded: review.excluded,
                excluded_patch: review.unstaged_diff,
                author: (!review.author.is_empty()).then_some(review.author),
                committer: (!review.committer.is_empty()).then_some(review.committer),
                blockers: review.blockers,
                message: message.map(str::to_owned),
            }
        }
        Version::Working => {
            // The core uses a disposable index and object directory for
            // this patch. Never install the result or publish its plan ID.
            let review = stage::preview(&stage::StageInput {
                path: target.path.clone(),
                git_dir: target.git_dir.clone(),
                member_id: target.member_id.clone(),
                family: target.family.clone(),
                instance: target.instance.clone(),
                branch: "main".into(),
                head: HEAD.into(),
                selected: paths.clone(),
            })
            .map_err(|_| UNSUPPORTED)?
            .review;
            Reply {
                snapshot: request.snapshot,
                rows: request.rows,
                version: request.version,
                head: review.head,
                branch: review.branch,
                paths: review.paths,
                overwrites: review.overwrites,
                remaining_staged: review.remaining_staged,
                patch: review.patch,
                excluded: vec![],
                excluded_patch: String::new(),
                author: None,
                committer: None,
                blockers: review.blockers,
                message: None,
            }
        }
    };
    if reply.head != HEAD
        || reply.branch != "main"
        || reply.paths != paths
        || reply.patch.is_empty()
        || library.location(pin.id)? != target
        || status(library, pin, &reply.snapshot)? != rows
    {
        return Err(STALE.into());
    }
    #[cfg(unix)]
    if witness::read(&target.path, &rows, reply.version, &paths)? != before {
        return Err(STALE.into());
    }
    if serde_json::to_vec(&reply).map_err(|_| UNSUPPORTED)?.len() > 4 * 1024 * 1024 {
        return Err(LARGE.into());
    }
    Ok(reply)
}
