//! Only an observed ref and a server-issued page ticket can initiate a read.
//! A ticket belongs to one window and one checkout snapshot, never a Git path.
use crate::reader::{Page, ReadRequest, Repository};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const INVALID: &str = "This navigation is unavailable. Reload the log.";
const DRIFT: &str = "History changed. Reload the log before continuing.";
pub const CANCELED: &str = "History request cancelled.";

#[derive(Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    Open { repo: usize, scope: String },
    Next { ticket: String },
    Previous { ticket: String },
    Newest { ticket: String },
    Oldest { ticket: String },
    Restore { ticket: String },
}
#[derive(Serialize)]
pub struct Reply {
    ticket: String,
    page: Page,
}

#[derive(Default)]
pub struct Navigation {
    names: HashMap<usize, HashSet<String>>,
    current: Option<History>,
    pub saved: Option<(usize, crate::workspace::Reading)>,
}
struct History {
    repo: usize,
    identity: String,
    scope: String,
    snapshot: String,
    head: Option<String>,
    branch: Option<String>,
    shallow: bool,
    total: Option<usize>,
    grants: HashMap<usize, Grant>,
}

type Witness = [u8; 32];

struct Grant {
    ticket: String,
    rows: Vec<String>,
    first: Option<Witness>,
    next: Option<Witness>,
}

fn witness(sha: &str, parents: &[String]) -> Witness {
    // Parent order matters on merge edges. Keep a fixed cost per page even
    // for commits with a large number of parents.
    let mut hash = Sha256::new();
    for id in std::iter::once(sha).chain(parents.iter().map(String::as_str)) {
        hash.update(id.as_bytes());
        hash.update([0]);
    }
    hash.finalize().into()
}

fn validate_page(page: &Page) -> Result<Grant, String> {
    let end = page.offset.checked_add(page.commits.len()).ok_or(DRIFT)?;
    let valid_next = match (
        page.next,
        page.next_sha.as_ref(),
        page.next_parents.as_ref(),
    ) {
        (None, None, None) => true,
        (Some(next), Some(_), Some(_)) => next == end && page.commits.len() == 100,
        _ => false,
    };
    if !valid_next
        || page.snapshot.is_empty()
        || page.offset >= 200_000
        || !page.offset.is_multiple_of(100)
        || page.commits.len() > 100
        || (page.offset != 0 && page.commits.is_empty())
        || page.total.is_some_and(|n| {
            if page.next.is_none() {
                end != n
            } else {
                end >= n
            }
        })
    {
        return Err(DRIFT.into());
    }
    Ok(Grant {
        ticket: uuid::Uuid::new_v4().to_string(),
        rows: page.commits.iter().map(|c| c.sha.clone()).collect(),
        first: page
            .commits
            .first()
            .map(|row| witness(&row.sha, &row.parents)),
        next: page
            .next_sha
            .as_deref()
            .zip(page.next_parents.as_ref())
            .map(|(sha, p)| witness(sha, p)),
    })
}

impl Navigation {
    pub fn signal_anchor(&self, ticket: &str) -> Result<crate::signals::Anchor, String> {
        let row = self.anchor(ticket, 0)?;
        let grant = self
            .current
            .as_ref()
            .and_then(|h| h.grants.get(&row.offset))
            .ok_or(INVALID)?;
        Ok(crate::signals::Anchor {
            row,
            rows: grant.rows.clone(),
        })
    }

    pub(crate) fn single_anchor(
        &self,
        ticket: &str,
        row: usize,
    ) -> Result<crate::revision::Anchor, String> {
        // A shallow boundary must not be displayed as an added root tree.
        if ticket.len() != 36 || row >= 100 || self.current.as_ref().is_none_or(|h| h.shallow) {
            return Err(INVALID.into());
        }
        self.anchor(ticket, row)
    }

    pub fn anchor(&self, ticket: &str, row: usize) -> Result<crate::revision::Anchor, String> {
        let history = self.current.as_ref().ok_or(INVALID)?;
        let (&offset, grant) = history
            .grants
            .iter()
            .find(|(_, g)| g.ticket == ticket)
            .ok_or(INVALID)?;
        let selection = grant.rows.get(row).ok_or(INVALID)?.clone();
        Ok(crate::revision::Anchor {
            repo: history.repo,
            identity: history.identity.clone(),
            scope: history.scope.clone(),
            snapshot: history.snapshot.clone(),
            head: history.head.clone(),
            branch: history.branch.clone(),
            offset,
            selection,
        })
    }

    // Persist the native row, not a SHA or offset supplied by the webview.
    pub fn reading(
        &self,
        ticket: &str,
        row: usize,
        first: usize,
        pixel: f64,
    ) -> Result<(usize, crate::workspace::Reading), String> {
        let live = self.current.as_ref().ok_or(INVALID)?;
        let (&base, grant) = live
            .grants
            .iter()
            .find(|(_, g)| g.ticket == ticket)
            .ok_or(INVALID)?;
        let sha = grant.rows.get(row).ok_or(INVALID)?.clone();
        if !live
            .grants
            .get(&(first / 100 * 100))
            .is_some_and(|g| first % 100 < g.rows.len())
            || !pixel.is_finite()
            || !(0.0..30.0).contains(&pixel)
        {
            return Err(INVALID.into());
        }
        Ok((
            live.repo,
            crate::workspace::Reading {
                scope: live.scope.clone(),
                sha,
                offset: base + row,
                first,
                pixel,
            },
        ))
    }

    pub fn plan(&self, action: &Action, repos: &[Repository]) -> Result<ReadRequest, String> {
        if let Action::Open { repo, scope } = action {
            if !repos
                .iter()
                .find(|entry| entry.id == *repo)
                .is_some_and(|entry| entry.id == *repo && entry.available)
                || scope.len() > 1024
                || (!matches!(scope.as_str(), "HEAD" | "ALL")
                    && !self
                        .saved
                        .as_ref()
                        .is_some_and(|(id, hint)| id == repo && hint.scope == *scope)
                    && !self
                        .names
                        .get(repo)
                        .is_some_and(|names| names.contains(scope)))
            {
                return Err(INVALID.into());
            }
            return Ok(ReadRequest {
                repo: *repo,
                scope: scope.clone(),
                snapshot: None,
                offset: 0,
                mode: "page".into(),
            });
        }
        let history = self.current.as_ref().ok_or(INVALID)?;
        let ticket = match action {
            Action::Open { .. } => return Err(INVALID.into()),
            Action::Next { ticket }
            | Action::Previous { ticket }
            | Action::Restore { ticket }
            | Action::Oldest { ticket }
            | Action::Newest { ticket } => ticket,
        };
        let (&base, grant) = history
            .grants
            .iter()
            .find(|(_, g)| &g.ticket == ticket)
            .ok_or(INVALID)?;
        let (mode, offset) = match action {
            Action::Next { .. } if grant.next.is_some() && base + 100 < 200_000 => {
                ("page", base + 100)
            }
            Action::Previous { .. } if base >= 100 => ("window", base - 100),
            Action::Newest { .. } => ("window", 0),
            Action::Oldest { .. } => ("oldest", 0),
            Action::Restore { .. } if base == 0 => {
                let (repo, saved) = self.saved.as_ref().ok_or(INVALID)?;
                if *repo != history.repo || saved.scope != history.scope || saved.offset >= 200_000
                {
                    return Err(INVALID.into());
                }
                ("window", saved.offset / 100 * 100)
            }
            _ => return Err(INVALID.into()),
        };
        Ok(ReadRequest {
            repo: history.repo,
            scope: history.scope.clone(),
            snapshot: Some(history.snapshot.clone()),
            offset,
            mode: mode.into(),
        })
    }

    pub fn publish(
        &mut self,
        request: &ReadRequest,
        mut page: Page,
        repo: &Repository,
        display_id: &str,
    ) -> Result<Reply, String> {
        if page.repo != request.repo
            || page.scope != request.scope
            || page.identity != repo.identity
            || (request.mode != "oldest" && page.offset != request.offset)
            || (request.mode == "oldest" && page.next.is_some())
        {
            return Err(DRIFT.into());
        }
        let grant = validate_page(&page)?;
        if let Some(snapshot) = &request.snapshot {
            let live = self.current.as_ref().ok_or(INVALID)?;
            let at = page.offset;
            // Check either seam, including backwards jumps and refetches of
            // pages evicted by the renderer's bounded viewport.
            if live.identity != page.identity
                || &page.snapshot != snapshot
                || live.snapshot != page.snapshot
                || page.repo != live.repo
                || page.scope != live.scope
                || live.head != page.head
                || live.branch != page.branch
                || live.shallow != page.shallow
                || live.total.zip(page.total).is_some_and(|(x, y)| x != y)
                || live
                    .grants
                    .get(&at)
                    .is_some_and(|g| g.first != grant.first || g.next != grant.next)
                || at
                    .checked_sub(100)
                    .and_then(|prev| live.grants.get(&prev))
                    .is_some_and(|g| g.next != grant.first)
                || live
                    .grants
                    .get(&(at + 100))
                    .is_some_and(|g| g.first != grant.next)
            {
                return Err(DRIFT.into());
            }
        } else {
            self.names.clear();
            self.names.insert(
                page.repo,
                page.refs
                    .iter()
                    .filter(|r| r.tip.is_some())
                    .map(|r| r.name.clone())
                    .collect(),
            );
            self.current = Some(History {
                identity: page.identity.clone(),
                repo: page.repo,
                scope: page.scope.clone(),
                snapshot: page.snapshot.clone(),
                head: page.head.clone(),
                branch: page.branch.clone(),
                shallow: page.shallow,
                total: None,
                grants: HashMap::new(),
            });
        }
        let live = self.current.as_mut().ok_or(INVALID)?;
        live.total = live.total.or(page.total);
        // Delivery can race Cancel after native publication. A proven, identical
        // page must leave the previous ticket usable by the saved viewport.
        let ticket = live
            .grants
            .entry(page.offset)
            .or_insert(grant)
            .ticket
            .clone();
        // The UI needs equality within this launch only, never a host identity.
        page.identity = display_id.into();
        Ok(Reply { ticket, page })
    }
}

#[cfg(test)]
mod tests;
