//! A Practice selection is a list of positions on native pages. No path,
//! revision expression, working copy or client-supplied object ID is accepted.
use super::{
    inspector::{Inspector, Job},
    worker, CANCELED,
};
use crate::{navigation::Navigation, revision::Anchor, Host, DENIED};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    sync::{atomic::Ordering, Arc},
};
use super_git_core::git::log::files::selected;
use tauri::{State, WebviewWindow};

mod comparison;
pub use comparison::{inspect, Diff, Output, Report};
mod counts;
use counts::Counts;
#[cfg(test)]
mod tests;

const INVALID: &str = "Choose different rows in one current log.";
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
    Inspect {
        rows: Vec<Position>,
    },
    Diff {
        ticket: String,
        row: usize,
    },
    Cancel {
        dismiss: bool,
    },
    Follow {
        rows: Vec<Position>,
    },
    FollowDiff {
        ticket: String,
        row: usize,
    },
    FollowCancel {
        dismiss: bool,
    },
    FollowStats {
        ticket: String,
        #[serde(deserialize_with = "Option::deserialize")]
        parent: Option<usize>,
    },
}

// Each surface owns its generation and ticket. Highlighting a different
// commit in the log must not revoke the separate viewer's snapshot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    Pinned,
    Follow,
}

impl Request {
    fn feed(&self) -> Feed {
        match self {
            Self::Inspect { .. } | Self::Diff { .. } | Self::Cancel { .. } => Feed::Pinned,
            _ => Feed::Follow,
        }
    }
}

impl Feed {
    fn panel(self, reviews: &mut super::reviews::Reviews) -> &mut Panel {
        match self {
            Self::Pinned => &mut reviews.selected,
            Self::Follow => &mut reviews.follow,
        }
    }

    pub fn validate(self, count: usize) -> Result<(), String> {
        let min = if self == Self::Pinned { 2 } else { 1 };
        if !(min..=selected::MAX_COMMITS).contains(&count) {
            return Err(format!(
                "Choose {min}–32 different rows in one current log."
            ));
        }
        Ok(())
    }

    fn resolve(self, nav: &Navigation, rows: &[Position]) -> Result<Vec<Anchor>, String> {
        self.validate(rows.len())?;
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
    single: Option<counts::Edge>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    row: usize,
    digest: [u8; 32],
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Action {
    Files,
    Diff(Comparison),
    Stats {
        digest: [u8; 32],
        #[serde(deserialize_with = "Option::deserialize")]
        parent: Option<usize>,
    },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Reply {
    Files { ticket: String, report: Report },
    Diff { diff: Diff },
    Stats(Counts),
}

struct Task {
    job: Job,
    feed: Feed,
    positions: Vec<Position>,
    anchors: Vec<Anchor>,
    action: Action,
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
        let feed = req.feed();
        let (positions, action) = match req {
            Request::Cancel { dismiss } | Request::FollowCancel { dismiss } => {
                if dismiss && generation >= self.jobs.generation {
                    self.snapshot = None;
                }
                self.jobs.cancel(generation);
                return Ok(None);
            }
            Request::Inspect { rows } | Request::Follow { rows } => (rows, Action::Files),
            Request::Diff { ticket, row } | Request::FollowDiff { ticket, row } => {
                let saved = self
                    .snapshot
                    .as_ref()
                    .filter(|s| s.ticket == ticket && row < s.count)
                    .ok_or(INVALID)?;
                (
                    saved.positions.clone(),
                    Action::Diff(Comparison {
                        row,
                        digest: saved.digest,
                    }),
                )
            }
            Request::FollowStats { ticket, parent } => {
                let saved = self
                    .snapshot
                    .as_ref()
                    .filter(|s| s.ticket == ticket && s.positions.len() == 1)
                    .ok_or(INVALID)?;
                saved.single.as_ref().ok_or(INVALID)?.check(parent)?;
                (
                    saved.positions.clone(),
                    Action::Stats {
                        digest: saved.digest,
                        parent,
                    },
                )
            }
        };
        let anchors = feed.resolve(nav, &positions)?;
        let job = self.jobs.reserve(generation, pending)?;
        if matches!(action, Action::Files) {
            self.snapshot = None;
        }
        Ok(Some(Task {
            job,
            feed,
            positions,
            anchors,
            action,
        }))
    }

    fn publish(
        &mut self,
        nav: &Navigation,
        task: Task,
        result: Result<Output, String>,
    ) -> Result<Reply, String> {
        self.jobs.complete(&task.job)?;
        if task.feed.resolve(nav, &task.positions)? != task.anchors {
            return Err(CANCELED.into());
        }
        match (result?, task.action) {
            (Output::Files { report, digest }, Action::Files) if report.matches(&task.anchors) => {
                let ticket = uuid::Uuid::new_v4().to_string();
                self.snapshot = Some(Snapshot {
                    ticket: ticket.clone(),
                    positions: task.positions,
                    digest,
                    count: report.count(),
                    single: report.single(),
                });
                Ok(Reply::Files { ticket, report })
            }
            (Output::Diff(diff), Action::Diff(_)) => Ok(Reply::Diff { diff }),
            (Output::Stats(counts), Action::Stats { digest, parent }) => {
                let saved = self
                    .snapshot
                    .as_ref()
                    .filter(|s| s.digest == digest)
                    .ok_or(FAILED)?;
                counts.validate(saved, &task.anchors, parent)?;
                Ok(Reply::Stats(counts))
            }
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
    // Statistics retain the Manager Practice layout and sample proof. A
    // plain Practice grant permits committed files and comparisons only.
    let manager = host.organizer.clone();
    let statistics = matches!(request, Request::FollowStats { .. });
    let layout = if statistics {
        Some(host.manager(&window, &session)?.snapshot()?.revision)
    } else {
        None
    };
    let view = host.views[0].clone();
    let feed = request.feed();
    let task = {
        let mut state = view.review_state(&session)?;
        let window = &mut *state;
        feed.panel(&mut window.reviews).prepare(
            request,
            generation,
            &window.navigation,
            &view.pending,
        )?
    };
    let Some(task) = task else {
        return Ok(None);
    };
    let id = task.anchors[0].repo;
    let identity = task.anchors[0].identity.clone();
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
        if task.job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        if let Some(org) = &manager {
            org.current(id, &identity, true)?;
            if statistics {
                org.verify_sample()?;
            }
        }
        let answer = worker::selected(
            &source,
            task.anchors.clone(),
            feed,
            task.action.clone(),
            &task.job.cancel,
        );
        // A cancelled table must not start another full sample proof.
        // Successful reads still need the postflight before publication.
        if task.job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        let has_result = answer.is_ok();
        let publish = || {
            let mut state = view.review_state(&session)?;
            let window = &mut *state;
            feed.panel(&mut window.reviews)
                .publish(&window.navigation, task, answer)
                .map(Some)
        };
        if !has_result {
            return publish();
        }
        if let Some(org) = manager {
            if let Some(revision) = layout {
                org.verify_sample()?;
                return org.with_layout(revision, |model| {
                    if model.snapshot().viewing != Some(id)
                        || model.entry(id).is_none_or(|e| e.identity != identity)
                    {
                        return Err(CANCELED.into());
                    }
                    publish()
                });
            }
            org.current(id, &identity, true)?;
        }
        publish()
    })
    .await
    .map_err(|_| DENIED)?
}
