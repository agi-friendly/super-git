//! Internal one-shot worker traffic. An old mark never authorizes a read.
use super::{binding, family, Anchor, Checkout, Endpoint, Jump, Reading, CHANGED, STALE};
use crate::reader::Library;
use serde::{Deserialize, Serialize};
use super_git_core::git::log::{
    locate::{self, LocateRequest, LocateState},
    refs,
};
use uuid::Uuid;

const UNVERIFIED: &str =
    "Cannot verify this commit in the saved local history. No substitute was opened.";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub repo: usize,
    nonce: String,
    endpoint: Endpoint,
    row: Option<(Anchor, usize)>,
    opening: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    nonce: String,
    position: Option<usize>,
}

impl Check {
    pub(super) fn row(endpoint: Endpoint, anchor: Anchor, index: usize) -> Self {
        let mut check = Self::saved(endpoint, false);
        check.row = Some((anchor, index));
        check
    }

    pub(super) fn saved(endpoint: Endpoint, opening: bool) -> Self {
        Self {
            repo: endpoint.repo,
            nonce: Uuid::new_v4().to_string(),
            endpoint,
            row: None,
            opening,
        }
    }

    // Also checked in the parent before the worker is given its grant.
    pub fn accepts(&self, checkout: &Checkout) -> Result<(), String> {
        self.endpoint.validate()?;
        if self.repo != self.endpoint.repo
            || self.endpoint.family != family(checkout)?
            || self.endpoint.binding != binding(checkout)?
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    fn verified(&self, position: Option<usize>) -> Output {
        Output {
            nonce: self.nonce.clone(),
            position,
        }
    }

    pub(super) fn finish(&self, result: Output) -> Result<Option<Jump>, String> {
        if result.nonce != self.nonce || result.position.is_some() != self.opening {
            return Err(STALE.into());
        }
        let Some(offset) = result.position else {
            return Ok(None);
        };
        if offset >= 200_000 {
            return Err(STALE.into());
        }
        Ok(Some(Jump {
            repo: self.repo,
            reading: Reading {
                scope: self.endpoint.scope.clone(),
                sha: self.endpoint.sha.clone(),
                offset,
                first: offset,
                pixel: 0.0,
            },
        }))
    }

    #[cfg(test)]
    pub(super) fn test_output(&self, position: Option<usize>) -> Output {
        self.verified(position)
    }
}

pub fn inspect(library: &Library, check: Check) -> Result<Output, String> {
    let checkout = library.location(check.repo)?;
    check.accepts(&checkout)?;
    let endpoint = &check.endpoint;
    let mut page = endpoint.request();
    let position = if let Some((anchor, row)) = &check.row {
        if check.opening
            || anchor.identity != checkout.identity
            || anchor.repo != check.repo
            || anchor.scope != endpoint.scope
            || anchor.selection != endpoint.sha
        {
            return Err(STALE.into());
        }
        page.mode = "window".into();
        page.offset = anchor.offset;
        page.snapshot = Some(anchor.snapshot.clone());
        let query = refs::RefRequest {
            path: checkout.path.clone(),
            git_dir: checkout.git_dir.clone(),
            family: checkout.family.clone(),
            instance: checkout.instance.clone(),
            branch: anchor.branch.clone(),
            head: anchor.head.clone(),
            scope: page.checked_scope()?,
            offset: anchor.offset,
            selection: None,
        };
        let result = refs::read(query).map_err(|_| STALE)?;
        if result.snapshot != anchor.snapshot
            || result
                .commits
                .get(*row)
                .is_none_or(|r| r.sha != anchor.selection)
        {
            return Err(STALE.into());
        }
        None
    } else {
        locate_saved(&checkout, endpoint, check.opening)?
    };
    check.accepts(&library.location(check.repo)?)?;
    Ok(check.verified(position))
}

fn locate_saved(
    checkout: &Checkout,
    endpoint: &Endpoint,
    opening: bool,
) -> Result<Option<usize>, String> {
    // Re-resolve the *named* scope. HEAD is not a substitute for a removed
    // branch or tag, even if it happens to reach the same object.
    let request = LocateRequest {
        path: checkout.path.clone(),
        git_dir: checkout.git_dir.clone(),
        family: checkout.family.clone(),
        instance: checkout.instance.clone(),
        sha: endpoint.sha.clone(),
    };
    let scope = endpoint.request().checked_scope()?;
    let result = if scope.kind == "head" {
        locate::locate(request)
    } else {
        locate::locate_ref(request, scope.clone())
    }
    .map_err(|_| UNVERIFIED)?;
    match result.state {
        LocateState::MissingCheckout => return Err("The saved checkout is missing.".into()),
        LocateState::IdentityChanged => return Err(CHANGED.into()),
        LocateState::MissingCommit => return Err("The saved commit is missing locally.".into()),
        LocateState::OutsideHistory => {
            return Err("The commit is outside the saved history.".into())
        }
        LocateState::InvalidId => return Err(UNVERIFIED.into()),
        LocateState::Available => {}
    }
    if !opening {
        return Ok(None);
    }
    let mut query = refs::RefRequest {
        path: checkout.path.clone(),
        git_dir: checkout.git_dir.clone(),
        family: checkout.family.clone(),
        instance: checkout.instance.clone(),
        branch: result.branch,
        head: result.head,
        scope,
        offset: 0,
        selection: None,
    };
    let first = refs::read(query.clone()).map_err(|_| UNVERIFIED)?;
    if let Some(row) = first.commits.iter().position(|c| c.sha == endpoint.sha) {
        return Ok(Some(row));
    }
    // An offset saved at link creation would be wrong after new commits.
    // Ask the bounded core walker to find today's exact topological row.
    query.scope.snapshot = Some(first.snapshot);
    query.selection = Some(endpoint.sha.clone());
    let destination = serde_json::from_value(serde_json::json!({
        "kind": "selection", "member_id": checkout.member_id,
    }))
    .map_err(|_| UNVERIFIED)?;
    let page = refs::read_window(query, destination).map_err(|_| {
        "Cannot locate this row within the history jump limits. No substitute was opened."
    })?;
    let window = page.window.ok_or(UNVERIFIED)?;
    let row = page
        .commits
        .iter()
        .position(|c| c.sha == endpoint.sha)
        .ok_or(UNVERIFIED)?;
    if window.member_id != checkout.member_id || window.offset + row >= window.total {
        return Err(UNVERIFIED.into());
    }
    Ok(Some(window.offset + row))
}
