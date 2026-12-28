//! A Practice selection is a list of positions on native pages. No path,
//! revision expression, working copy or client-supplied object ID is accepted.
use super::{
    inspector::{Inspector, Job},
    worker, CANCELED,
};
use crate::{navigation::Navigation, revision::Anchor, Host, DENIED};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};
use super_git_core::git::log::files::selected;
use tauri::{State, WebviewWindow};

mod comparison;
pub use comparison::{inspect, Diff, Output, Report};
#[cfg(test)]
mod tests;

const INVALID: &str = "Choose 2–32 different rows in one current log.";
const FAILED: &str =
    "Could not verify all selected commits within the read limits. Reload or select fewer commits.";

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    ticket: String,
    row: usize,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Inspect { rows: Vec<Position> },
    Diff { ticket: String, row: usize },
    Cancel { dismiss: bool },
}

fn resolve(nav: &Navigation, rows: &[Position]) -> Result<Vec<Anchor>, String> {
    if !(2..=selected::MAX_COMMITS).contains(&rows.len()) {
        return Err(INVALID.into());
    }
    let mut seen = HashSet::new();
    rows.iter()
        .map(|position| {
            if position.ticket.len() != 36 || position.row >= 100 {
                return Err(INVALID.into());
            }
            let anchor = nav.anchor(&position.ticket, position.row)?;
            if !seen.insert(anchor.selection.clone()) {
                return Err(INVALID.into());
            }
            Ok(anchor)
        })
        .collect()
}

// The ticket binds an immutable native union to the current page grants.
// A row number is meaningful only after recomputing the identical union.
#[derive(Default)]
pub(super) struct Panel {
    jobs: Inspector,
    snapshot: Option<Snapshot>,
}

struct Snapshot {
    ticket: String,
    positions: Vec<Position>,
    digest: [u8; 32],
    count: usize,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    row: usize,
    digest: [u8; 32],
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Reply {
    Files { ticket: String, report: Report },
    Diff { diff: Diff },
}

struct Task {
    job: Job,
    positions: Vec<Position>,
    anchors: Vec<Anchor>,
    comparison: Option<Comparison>,
}

impl Panel {
    pub(super) fn revoke(&mut self) {
        self.jobs.stop();
        self.snapshot = None;
    }

    fn prepare(
        &mut self,
        req: Request,
        generation: u64,
        nav: &Navigation,
        pending: &Arc<std::sync::atomic::AtomicUsize>,
    ) -> Result<Option<Task>, String> {
        let (positions, comparison) = match req {
            Request::Cancel { dismiss } => {
                if dismiss && generation >= self.jobs.generation {
                    self.snapshot = None;
                }
                self.jobs.cancel(generation);
                return Ok(None);
            }
            Request::Inspect { rows } => (rows, None),
            Request::Diff { ticket, row } => {
                let saved = self
                    .snapshot
                    .as_ref()
                    .filter(|s| s.ticket == ticket && row < s.count)
                    .ok_or(INVALID)?;
                (
                    saved.positions.clone(),
                    Some(Comparison {
                        row,
                        digest: saved.digest,
                    }),
                )
            }
        };
        let anchors = resolve(nav, &positions)?;
        let job = self.jobs.reserve(generation, pending)?;
        if comparison.is_none() {
            self.snapshot = None;
        }
        Ok(Some(Task {
            job,
            positions,
            anchors,
            comparison,
        }))
    }

    fn publish(
        &mut self,
        nav: &Navigation,
        task: Task,
        result: Result<Output, String>,
    ) -> Result<Reply, String> {
        self.jobs.complete(&task.job)?;
        if resolve(nav, &task.positions)? != task.anchors {
            return Err(CANCELED.into());
        }
        match (result?, task.comparison) {
            (Output::Files { report, digest }, None) if report.matches(&task.anchors) => {
                let ticket = uuid::Uuid::new_v4().to_string();
                self.snapshot = Some(Snapshot {
                    ticket: ticket.clone(),
                    positions: task.positions,
                    digest,
                    count: report.count(),
                });
                Ok(Reply::Files { ticket, report })
            }
            (Output::Diff(diff), Some(_)) => Ok(Reply::Diff { diff }),
            _ => Err(FAILED.into()),
        }
    }
}

#[tauri::command]
pub async fn selected_files(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: Request,
) -> Result<Option<Reply>, String> {
    if window.label() != "primary" || !host.practice() || generation > 9_007_199_254_740_991 {
        return Err(DENIED.into());
    }
    let view = host.views[0].clone();
    let task = {
        let mut state = view.review_state(&session)?;
        let window = &mut *state;
        window
            .reviews
            .selected
            .prepare(request, generation, &window.navigation, &view.pending)?
    };
    let Some(task) = task else {
        return Ok(None);
    };
    let anchors = &task.anchors;
    let id = anchors[0].repo;
    let identity = anchors[0].identity.clone();
    let manager = host.organizer.clone();
    let source = if let Some(org) = &manager {
        org.current(id, &identity, true)?;
        let grant = org.grant(id)?;
        if !org.practice() || grant.repo.identity != identity {
            return Err(DENIED.into());
        }
        grant.source
    } else {
        if host
            .repos
            .get(id)
            .is_none_or(|repo| repo.id != id || !repo.available || repo.identity != identity)
        {
            return Err(DENIED.into());
        }
        host.source.clone().ok_or(DENIED)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = view.worker.lock().map_err(|_| CANCELED)?;
        let answer = worker::selected(
            &source,
            task.anchors.clone(),
            task.comparison.clone(),
            &task.job.cancel,
        );
        if let Some(org) = manager {
            org.current(id, &identity, true)?;
        }
        let mut state = view.review_state(&session)?;
        let window = &mut *state;
        window
            .reviews
            .selected
            .publish(&window.navigation, task, answer)
            .map(Some)
    })
    .await
    .map_err(|_| DENIED)?
}
