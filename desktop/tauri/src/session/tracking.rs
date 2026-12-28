//! Watching a family is a local, revocable permission to inspect a small
//! set of parents. These results never become tabs or checkout grants.
use super::*;
use crate::{
    organizer::Organizer,
    tracking::{self, ParentSet},
    workspace::Snapshot,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const STALE: &str = "This family or proposal changed. Review it again.";
const OFF: &str = "Family tracking is unavailable for this checkout.";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Preview,
    Confirm,
    Refresh,
    Stop,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    repo: usize,
    revision: u64,
    kind: Action,
    token: Option<String>,
}

#[derive(Serialize)]
pub struct ResultView {
    repo: usize,
    token: Option<String>,
    parents: Vec<String>,
    entries: Vec<Row>,
    excluded: usize,
    workspace: Option<Snapshot>,
}

#[derive(Serialize)]
struct Row {
    path: String,
    branch: String,
    main: bool,
    available: bool,
    locked: bool,
    detached: bool,
    prunable: bool,
    status: String,
}

pub(super) struct Pending {
    pub(super) generation: u64,
    repo: usize,
    revision: u64,
    token: String,
    issued: Instant,
    proposal: tracking::Report,
}

impl Pending {
    fn query(&self, r: &Request) -> Result<tracking::Request, String> {
        if r.repo != self.repo
            || r.revision != self.revision
            || r.token.as_ref() != Some(&self.token)
            || self.issued.elapsed() >= Duration::from_secs(300)
        {
            return Err(STALE.into());
        }
        Ok(tracking::Request::Confirm {
            parents: self.proposal.parents.clone(),
            proof: self.proposal.proof.clone(),
        })
    }
}

impl ResultView {
    fn review(repo: usize, token: Option<String>, report: tracking::Report) -> Self {
        let parents = report
            .parents
            .paths()
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let entries = report
            .entries
            .into_iter()
            .map(|row| Row {
                path: row.path.display().to_string(),
                branch: row.branch,
                main: row.main,
                available: row.available,
                locked: row.locked,
                detached: row.detached,
                prunable: row.prunable,
                status: row.status,
            })
            .collect();
        Self {
            repo,
            token,
            parents,
            entries,
            excluded: report.excluded,
            workspace: None,
        }
    }
    fn saved(repo: usize, workspace: Snapshot) -> Self {
        Self {
            repo,
            workspace: Some(workspace),
            token: None,
            parents: vec![],
            entries: vec![],
            excluded: 0,
        }
    }
}

impl View {
    pub fn track(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: Request,
    ) -> Result<ResultView, String> {
        if !cfg!(target_os = "macos")
            || request.token.is_some() != matches!(request.kind, Action::Confirm)
        {
            return Err(OFF.into());
        }
        let Request {
            repo,
            revision: rev,
            ..
        } = request;
        let grant = manager.grant(repo)?;
        let Source::Member {
            checkout, boundary, ..
        } = &grant.source
        else {
            return Err(OFF.into());
        };
        if !checkout.main || checkout.scope.is_some() {
            return Err(OFF.into());
        }

        let (job, pending) = {
            let mut w = self.review_state(key)?;
            let job = w.reviews.tracking.reserve(generation, &self.pending)?;
            (job, w.reviews.pending_scope.take())
        };
        let save = |parents: Option<ParentSet>| -> Result<ResultView, String> {
            let workspace = manager.change_tracking(rev, |model| {
                let mut window = self.review_state(key)?;
                window.reviews.tracking.complete(&job)?;
                model.track(rev, repo, parents)
            })?;
            Ok(ResultView::saved(repo, workspace))
        };
        // An unavailable or deleted checkout must still allow local revocation.
        if matches!(request.kind, Action::Stop) {
            manager.with_layout(rev, |m| {
                m.tracked_parents(repo)
                    .map(|_| ())
                    .ok_or_else(|| STALE.into())
            })?;
            return save(None);
        }
        let query = manager.with_layout(rev, |model| match request.kind {
            Action::Preview => Ok(tracking::Request::Preview {
                registered: model.direct_members(repo)?,
            }),
            Action::Refresh => {
                let parents = model.tracked_parents(repo).ok_or(STALE)?;
                Ok(tracking::Request::Refresh {
                    parents: parents.observations(&model.direct_members(repo)?)?,
                })
            }
            Action::Confirm => pending.as_ref().ok_or(STALE)?.query(&request),
            Action::Stop => Err(STALE.into()),
        })?;
        let report = {
            let _permit = self.worker.lock().map_err(|_| CANCELED)?;
            worker::track(&grant.source, query, &job.cancel)?
        };
        report.parents.validate(checkout, boundary.as_deref())?;
        if matches!(request.kind, Action::Confirm) {
            let prior = pending.ok_or(STALE)?;
            prior.query(&request)?;
            if prior.proposal != report {
                return Err(STALE.into());
            }
            return save(Some(report.parents));
        }
        manager.with_layout(rev, |_| {
            let mut w = self.review_state(key)?;
            w.reviews.tracking.complete(&job)?;
            let token = if matches!(request.kind, Action::Preview) {
                let token = uuid::Uuid::new_v4().to_string();
                w.reviews.pending_scope = Some(Pending {
                    generation,
                    repo,
                    revision: rev,
                    token: token.clone(),
                    issued: Instant::now(),
                    proposal: report.clone(),
                });
                Some(token)
            } else {
                None
            };
            Ok(ResultView::review(repo, token, report))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_renderer_supplied_root_or_proof() {
        for extra in ["roots", "proof", "parents", "anchor", "path", "member_id"] {
            let mut request = serde_json::json!({"kind":"preview","repo":0,"revision":1});
            request[extra] = serde_json::json!([]);
            assert!(serde_json::from_value::<Request>(request).is_err());
        }
    }
}
