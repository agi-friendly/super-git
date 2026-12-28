//! A local comparison belongs to one approved tab. The pinned checkout,
//! viewed ref and last log selection are never inputs to Git here.
use crate::reader::{Checkout, Library, Repository};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};
use super_git_core::git::log::{
    overview::{inspect_history, Overview, OverviewRequest},
    LogCommit,
};

#[cfg(unix)]
mod metadata;
#[cfg(test)]
mod tests;

const UNAVAILABLE: &str = "Cannot verify this checkout or its local history. Refresh the overview.";
const LIMIT: &str = "Local overview exceeds the history reader limits.";
const ROWS: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub repo: usize,
    pub revision: u64,
}

// Do not send paths, native identities, approval evidence, status or raw
// diagnostics back to the renderer. Names and paths use the live catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Summary {
    pub repo: usize,
    observed_at: u64,
    branch: Option<String>,
    head: Option<String>,
    pub(crate) tracking: String,
    pub(crate) upstream: Option<String>,
    pub(crate) upstream_tip: Option<String>,
    ahead: Option<u64>,
    behind: Option<u64>,
    ref_updated_at: Option<i64>,
    comparison_error: Option<String>,
    recent: Vec<Row>,
    incoming: Vec<Row>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    sha: String,
    subject: String,
    author: String,
    date: String,
}

pub fn inspect(library: &Library, id: usize) -> Result<Summary, String> {
    // inspect_history still requires the Unix generation contract. Never
    // omit the saved coordinates to trigger the first-lookup code path.
    if !cfg!(target_os = "macos") {
        return Err("This platform cannot verify a local overview yet.".into());
    }
    let checkout = library.location(id)?;
    let current = library
        .catalog()
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or(UNAVAILABLE)?;
    if !current.available
        || checkout.identity.is_empty()
        || checkout.identity != current.identity
        || checkout.family.is_empty()
        || checkout.instance.is_empty()
        || checkout.member_id.is_empty()
    {
        return Err(UNAVAILABLE.into());
    }
    #[cfg(unix)]
    metadata::verify(&checkout, &current)?;
    let result = inspect_history(OverviewRequest {
        path: checkout.path.clone(),
        git_dir: Some(checkout.git_dir.clone()),
        family: Some(checkout.family.clone()),
        instance: Some(checkout.instance.clone()),
        member_id: Some(checkout.member_id.clone()),
    })
    .map_err(|_| UNAVAILABLE)?;
    if library.location(id)? != checkout {
        return Err(UNAVAILABLE.into());
    }
    #[cfg(unix)]
    metadata::verify(&checkout, &current)?;
    summarize(&checkout, &current, result)
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn summarize(checkout: &Checkout, repo: &Repository, result: Overview) -> Result<Summary, String> {
    if checkout.path.as_os_str() != result.path.as_os_str()
        || checkout.git_dir.as_os_str() != result.git_dir.as_os_str()
        || checkout.family != result.family
        || checkout.instance != result.instance
        || checkout.member_id != result.member_id
        || repo.head != result.head
        || repo.branch != result.branch
        || result.head.as_deref().is_some_and(|sha| !oid(sha))
        || result.staged.is_some()
        || result.unstaged.is_some()
        || result.untracked.is_some()
        || result.conflicts.is_some()
    {
        return Err(UNAVAILABLE.into());
    }

    let tracked = matches!(result.tracking.as_str(), "local" | "remote");
    let compared = tracked && result.comparison_error.is_none();
    let has_tip = result.upstream_tip.is_some();
    let expected = if result.tracking == "local" {
        "refs/heads/"
    } else {
        "refs/remotes/"
    };
    if tracked != has_tip
        || (tracked
            && (result.branch.is_none()
                || result.head.is_none()
                || result
                    .upstream
                    .as_deref()
                    .is_none_or(|r| !r.starts_with(expected))))
        || result.upstream_tip.as_deref().is_some_and(|tip| {
            !oid(tip)
                || result
                    .head
                    .as_ref()
                    .is_none_or(|head| head.len() != tip.len())
        })
        || !matches!(
            result.tracking.as_str(),
            "local" | "remote" | "missing" | "unknown" | "none" | "detached" | "unborn"
        )
        || compared != result.ahead.is_some()
        || compared != result.behind.is_some()
        || result.behind.unwrap_or(0).min(ROWS as u64) != result.incoming.len() as u64
        || (!result.incoming.is_empty()
            && result.incoming.first().map(|r| &r.sha) != result.upstream_tip.as_ref())
        || ((!result.recent.is_empty() || result.comparison_error.is_none())
            && result.recent.first().map(|r| &r.sha) != result.head.as_ref())
    {
        return Err(UNAVAILABLE.into());
    }

    // Reading the local branch may succeed even if comparison is unsafe.
    // Preserve that evidence and never manufacture a zero or a fetch time.
    let mut seen = HashSet::new();
    let mut rows = |input: Vec<LogCommit>| -> Result<Vec<Row>, String> {
        if input.len() > ROWS {
            return Err(LIMIT.into());
        }
        input
            .into_iter()
            .map(|commit| {
                if !oid(&commit.sha)
                    || repo
                        .head
                        .as_ref()
                        .is_none_or(|head| head.len() != commit.sha.len())
                    || !seen.insert(commit.sha.clone())
                {
                    return Err(UNAVAILABLE.into());
                }
                Ok(Row {
                    sha: commit.sha,
                    subject: commit.subject,
                    author: commit.author,
                    date: commit.date,
                })
            })
            .collect()
    };
    let summary = Summary {
        repo: repo.id,
        observed_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| UNAVAILABLE)?
            .as_secs(),
        branch: result.branch,
        head: result.head,
        tracking: result.tracking,
        upstream: result.upstream,
        upstream_tip: result.upstream_tip,
        ahead: result.ahead,
        behind: result.behind,
        ref_updated_at: result.ref_updated_at,
        comparison_error: result.comparison_error.as_deref().map(|error| {
            match error {
                "Comparison unavailable in a shallow repository." => {
                    "Shallow history. Counts unavailable."
                }
                "The configured upstream ref is missing locally." => {
                    "Upstream ref missing locally."
                }
                "Cannot determine the configured upstream locally." => "Upstream unknown.",
                "Recent local history is unavailable." => "Recent local history unavailable.",
                _ => "Could not verify the local comparison.",
            }
            .into()
        }),
        recent: rows(result.recent)?,
        incoming: rows(result.incoming)?,
    };
    // Keep all 32 open tabs bounded even when individual commits have
    // exceptionally long subjects. Reject rather than truncate object IDs.
    if serde_json::to_vec(&summary).map_err(|_| UNAVAILABLE)?.len() > 512 * 1024 {
        return Err(LIMIT.into());
    }
    Ok(summary)
}
