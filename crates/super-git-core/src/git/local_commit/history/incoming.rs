//! Incoming rows belong to a cached upstream comparison. They do not
//! establish HEAD ancestry or verify a work receipt.
use std::path::PathBuf;

use serde::Deserialize;

use super::{commit_details, invalid, oid, CommitDetails};
use crate::git::log::overview::{inspect_history, OverviewRequest};
use crate::Result;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomingRequest {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub branch: String,
    pub head: String,
    pub upstream: String,
    pub upstream_tip: String,
    pub sha: String,
}

pub fn inspect(request: IncomingRequest) -> Result<CommitDetails> {
    let length = request.head.len();
    if !request.path.is_absolute()
        || !request.git_dir.is_absolute()
        || request.family.is_empty()
        || request.instance.is_empty()
        || request.member_id.is_empty()
        || request.branch.is_empty()
        || !matches!(length, 40 | 64)
        || !oid(&request.head, length)
        || !oid(&request.upstream_tip, length)
        || !oid(&request.sha, length)
    {
        return Err(invalid("An exact checkout and full incoming commit IDs are required.").into());
    }

    validate_snapshot(&request)?;
    let details = commit_details(&request.path, &request.sha)?;
    // A checkout switch or an external fetch during the diff invalidates
    // this view, even if the selected commit remains in the object store.
    validate_snapshot(&request)?;
    Ok(details)
}

fn validate_snapshot(request: &IncomingRequest) -> Result<()> {
    // Rediscover the configured tracking ref. Never pass a ref from the UI
    // to Git or allow an arbitrary commit beyond the displayed window.
    let tracking = if request.upstream.starts_with("refs/remotes/") {
        "remote"
    } else if request.upstream.starts_with("refs/heads/") {
        "local"
    } else {
        return Err(invalid("A full tracking ref is required.").into());
    };
    let current = inspect_history(OverviewRequest {
        path: request.path.clone(),
        family: Some(request.family.clone()),
        git_dir: Some(request.git_dir.clone()),
        instance: Some(request.instance.clone()),
        member_id: Some(request.member_id.clone()),
    })?;
    if current.path != request.path
        || current.git_dir != request.git_dir
        || current.family != request.family
        || current.instance != request.instance
        || current.member_id != request.member_id
        || current.branch.as_ref() != Some(&request.branch)
        || current.head.as_ref() != Some(&request.head)
        || current.tracking != tracking
        || current.upstream.as_ref() != Some(&request.upstream)
        || current.upstream_tip.as_ref() != Some(&request.upstream_tip)
        || current.comparison_error.is_some()
        || !current.incoming.iter().any(|row| row.sha == request.sha)
    {
        return Err(invalid(
            "Incoming history changed or the commit is unavailable. Refresh the overview.",
        )
        .into());
    }
    Ok(())
}
