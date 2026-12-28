//! The log owns the checkout, ref snapshot and page. Cues annotate those
//! rows only. A checkpoint is a user's separate decision about the whole scope.
use crate::reader::{Library, ReadRequest};
use crate::revision;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use super_git_core::git::log::{checkpoint, cues, refs};

#[cfg(test)]
mod tests;
mod viewer;
pub use viewer::{Plan, Reply, State, Viewer};

const INVALID: &str = "Review this scope again from the current log.";
const CHANGED: &str = "The checkout or history changed. Reload the log.";
const INCOMPLETE: &str = "Could not verify the complete local history.";
const LIMIT: &str = "Too many reference details for a checkpoint. Choose a narrower scope.";

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Paths {
        ticket: String,
        prefixes: Vec<String>,
    },
    Compare {
        ticket: String,
    },
    Mark {
        ticket: String,
        review: String,
    },
    Forget {
        ticket: String,
        review: String,
    },
}

impl Request {
    pub fn ticket(&self) -> &str {
        match self {
            Self::Paths { ticket, .. }
            | Self::Compare { ticket }
            | Self::Mark { ticket, .. }
            | Self::Forget { ticket, .. } => ticket,
        }
    }

    pub fn is_paths(&self) -> bool {
        matches!(self, Self::Paths { .. })
    }
}

// Private worker messages. The renderer cannot supply a commit list, a
// baseline, an arbitrary Git path or a revision expression.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Anchor {
    pub row: revision::Anchor,
    pub rows: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Action {
    // Rechecking the same roots must still require a new worker answer.
    nonce: String,
    task: Task,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Task {
    Paths(Vec<String>),
    Compare(Option<Stamp>),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Stamp {
    version: u8,
    key: String,
    roots: Vec<checkpoint::Root>,
    witness: String,
}

impl Stamp {
    fn check_size(&self) -> Result<(), String> {
        // Leave room for the page, grant and protocol in a 64 KiB request.
        if serde_json::to_vec(self).map_err(|_| INVALID)?.len() > 32 * 1024 {
            return Err(LIMIT.into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Output {
    query: String,
    evidence: Evidence,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
enum Evidence {
    Paths(Vec<Match>),
    Compare(Comparison),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Match {
    sha: String,
    matches: Vec<String>,
    matched_count: usize,
    error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Comparison {
    current: Option<Stamp>,
    state: String,
    reason: Option<String>,
    new_ids: Vec<String>,
}

fn digest(value: impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(&value).map_err(|_| INVALID)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn verify_page(query: &refs::RefRequest, rows: &[String]) -> Result<(), String> {
    let page = refs::read(query.clone()).map_err(|_| CHANGED)?;
    if query.scope.snapshot.as_ref() != Some(&page.snapshot)
        || !page.commits.iter().map(|c| &c.sha).eq(rows)
    {
        return Err(CHANGED.into());
    }
    Ok(())
}

pub fn inspect(
    library: &Library,
    identity: &str,
    anchor: Anchor,
    action: Action,
) -> Result<Output, String> {
    let row = &anchor.row;
    if identity.is_empty()
        || row.identity != identity
        || anchor.rows.first() != Some(&row.selection)
        || anchor.rows.len() > 100
    {
        return Err(INVALID.into());
    }
    let scope = ReadRequest {
        repo: row.repo,
        scope: row.scope.clone(),
        snapshot: Some(row.snapshot.clone()),
        offset: row.offset,
        mode: "window".into(),
    }
    .checked_scope()?;
    let checkout = library.location(row.repo)?;
    if checkout.identity != identity {
        return Err(CHANGED.into());
    }
    let mut request = refs::RefRequest {
        path: checkout.path.clone(),
        git_dir: checkout.git_dir.clone(),
        family: checkout.family.clone(),
        instance: checkout.instance.clone(),
        branch: row.branch.clone(),
        head: row.head.clone(),
        scope,
        offset: row.offset,
        selection: None,
    };
    let query = digest((&anchor, &action))?;
    let evidence = match action.task {
        Task::Paths(prefixes) => {
            // The core's HEAD cue API predates snapshot-bound pages. Bind the
            // exact branch and shallow boundary around that older read too.
            let head = request.scope.kind == "head";
            if head {
                verify_page(&request, &anchor.rows)?;
            }
            let result = cues::inspect(cues::CuesRequest {
                path: checkout.path.clone(),
                git_dir: checkout.git_dir.clone(),
                family: checkout.family.clone(),
                instance: checkout.instance.clone(),
                member_id: Some(checkout.member_id.clone()),
                head: row.head.clone().unwrap_or_default(),
                branch: if head { None } else { row.branch.clone() },
                scope: (!head).then(|| request.scope.clone()),
                upstream: None,
                upstream_tip: None,
                offset: row.offset,
                shas: anchor.rows.clone(),
                prefixes,
            })
            .map_err(|_| "Changed paths unverified. Check the paths or reload the log.")?;
            if head {
                verify_page(&request, &anchor.rows)?;
            }
            Evidence::Paths(
                result
                    .rows
                    .into_iter()
                    .map(|hit| Match {
                        sha: hit.sha,
                        matches: hit.matches,
                        matched_count: hit.matched_count,
                        error: hit.error.map(str::to_owned),
                    })
                    .collect(),
            )
        }
        Task::Compare(baseline) => {
            // The user's approval is for all roots, never the selected row
            // alone. Keep the browsing snapshot even on a later page.
            request.offset = 0;
            let baseline = baseline
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| INVALID)?;
            let result = checkpoint::read(checkpoint::CheckpointRequest { request, baseline })
                .map_err(|_| INCOMPLETE)?;
            if result.snapshot != row.snapshot {
                return Err(CHANGED.into());
            }
            let current = result.current.map(|record| Stamp {
                version: record.version,
                key: record.key,
                roots: record.roots,
                witness: record.witness,
            });
            if let Some(stamp) = &current {
                stamp.check_size()?;
            }
            Evidence::Compare(Comparison {
                current,
                state: result.state.to_owned(),
                reason: result.reason.map(str::to_owned),
                new_ids: result.new_ids,
            })
        }
    };
    if library.location(row.repo)? != checkout {
        return Err(CHANGED.into());
    }
    Ok(Output { query, evidence })
}
