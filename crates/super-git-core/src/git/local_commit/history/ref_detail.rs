//! Named and combined history prove row membership only. This route
//! never receives a work receipt and cannot grant verified status.
use std::path::Path;

use super::{commit_details, invalid, ChangedPaths, CommitDetails};
use crate::git::log::refs::{read, RefRequest};
use crate::Result;

pub fn inspect(request: RefRequest) -> Result<CommitDetails> {
    inspect_ref(request, commit_details)
}

pub fn changed_paths(request: RefRequest) -> Result<ChangedPaths> {
    ChangedPaths::project(inspect_ref(request, super::changed_paths::read_commit)?)
}

fn inspect_ref(
    request: RefRequest,
    load: fn(&Path, &str) -> Result<CommitDetails>,
) -> Result<CommitDetails> {
    let sha = request
        .selection
        .as_deref()
        .ok_or_else(|| invalid("Select a commit in the displayed page."))?;
    if !matches!(request.scope.kind.as_str(), "ref" | "all")
        || request.scope.snapshot.as_deref().is_none_or(str::is_empty)
    {
        return Err(invalid("Reopen the selected history before reading details.").into());
    }

    check_row(&request, sha)?;
    let details = load(&request.path, sha)?;
    check_row(&request, sha)?;
    Ok(details)
}

fn check_row(request: &RefRequest, sha: &str) -> Result<()> {
    // A saved selection may be reachable but outside the displayed page.
    // Only the exact row in this snapshot is eligible for the patch.
    let page = read(request.clone())?;
    if request.scope.snapshot.as_ref() != Some(&page.snapshot)
        || !page.selection_available
        || !page.commits.iter().any(|row| row.sha == sha)
    {
        return Err(invalid("The selected row is no longer on this page. Refresh the log.").into());
    }
    Ok(())
}
