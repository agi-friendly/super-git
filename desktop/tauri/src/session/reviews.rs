//! Keep each investigation independent from the Work log's primary cursor.
//! Host lock order is Organizer -> window. Workers run outside both locks.
use super::*;
use crate::{combined, links, organizer::Organizer, signals, workspace::Snapshot};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Panel {
    #[cfg(all(target_os = "macos", feature = "manager-branches"))]
    Branches,
    #[cfg(feature = "organizer-changes")]
    Sealed,
    Tracking,
    Preview,
    #[cfg(target_os = "macos")]
    Statistics,
    Overview,
    Signals,
    Combined,
    Bookmarks,
    Links,
}

#[derive(Serialize)]
pub struct LinkReply {
    reply: links::Reply,
    workspace: Option<Snapshot>,
}

#[derive(Default)]
pub(super) struct Reviews {
    #[cfg(all(target_os = "macos", feature = "manager-branches"))]
    pub(super) branches: super::branches::Panel,
    pub(super) tracking: Inspector,
    pub(super) pending_scope: Option<super::tracking::Pending>,
    #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
    pub(super) selected: super::selected::Panel,
    #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
    pub(super) follow: super::selected::Panel,
    pub(super) single: super::single::Panel,
    preview: Inspector,
    #[cfg(target_os = "macos")]
    pub(super) statistics: Inspector,
    cues: Inspector,
    linked: Inspector,
    bookmarks: Inspector,
    overview: Inspector,
    combined: Inspector,
    comparison: signals::Viewer,
    pair: combined::Pair,
}
impl Reviews {
    pub(super) fn invalidate(&mut self) {
        #[cfg(all(target_os = "macos", feature = "manager-branches"))]
        self.branches.invalidate();
        self.pending_scope = None;
        self.tracking.stop();
        #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
        {
            self.selected.revoke();
            self.follow.revoke();
        }
        self.single.revoke();
        self.preview.stop();
        #[cfg(target_os = "macos")]
        self.statistics.stop();
        self.cues.stop();
        self.linked.stop();
        self.bookmarks.stop();
        self.overview.stop();
        self.combined.stop();
        self.comparison = Default::default();
        self.pair = Default::default();
    }
}

const INVALID: &str = "The current checkout or review changed. Open this view again.";

impl View {
    pub(super) fn review_state(
        &self,
        key: &str,
    ) -> Result<std::sync::MutexGuard<'_, Window>, String> {
        let state = self.window.lock().map_err(|_| CANCELED)?;
        if key.is_empty() || key != state.key {
            return Err(CANCELED.into());
        }
        Ok(state)
    }
    pub fn stop_review(&self, key: &str, generation: u64, panel: Panel) -> Result<(), String> {
        let mut state = self.review_state(key)?;
        match panel {
            #[cfg(all(target_os = "macos", feature = "manager-branches"))]
            Panel::Branches => state.reviews.branches.cancel(generation),
            #[cfg(feature = "organizer-changes")]
            Panel::Sealed => {
                if generation >= state.changes.generation {
                    state.changes.cancel(generation);
                    state.sealed_list = None;
                }
            }
            Panel::Tracking => {
                state.reviews.tracking.cancel(generation);
                if state
                    .reviews
                    .pending_scope
                    .as_ref()
                    .is_some_and(|p| p.generation <= generation)
                {
                    state.reviews.pending_scope = None;
                }
            }
            Panel::Preview => state.reviews.preview.cancel(generation),
            #[cfg(target_os = "macos")]
            Panel::Statistics => state.reviews.statistics.cancel(generation),
            Panel::Overview => state.reviews.overview.cancel(generation),
            Panel::Signals => state.reviews.cues.cancel(generation),
            Panel::Combined => state.reviews.combined.cancel(generation),
            Panel::Bookmarks => state.reviews.bookmarks.cancel(generation),
            Panel::Links => state.reviews.linked.cancel(generation),
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn file_statistics(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: crate::revision::statistics::Request,
    ) -> Result<crate::revision::statistics::Reply, String> {
        if !manager.practice() {
            return Err(INVALID.into());
        }
        let revision = manager.snapshot()?.revision;
        let (job, plan) = {
            let mut state = self.review_state(key)?;
            let plan = state.viewer.statistics_plan(&state.navigation, &request)?;
            let job = state
                .reviews
                .statistics
                .reserve(generation, &self.pending)?;
            (job, plan)
        };
        let id = plan.anchor.repo;
        let grant = manager.grant(id)?;
        if grant.repo.identity != plan.anchor.identity {
            return Err(INVALID.into());
        }
        let _permit = self.worker.lock().map_err(|_| CANCELED)?;
        if job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        manager.current(id, &plan.anchor.identity, true)?;
        manager.verify_sample()?;
        let output = worker::statistics(&grant.source, &plan, &job.cancel)?;
        manager.verify_sample()?;
        manager.with_layout(revision, |model| {
            let mut state = self.review_state(key)?;
            state.reviews.statistics.complete(&job)?;
            if model.snapshot().viewing != Some(id)
                || model
                    .entry(id)
                    .is_none_or(|e| e.identity != plan.anchor.identity)
            {
                return Err(INVALID.into());
            }
            state
                .viewer
                .publish_statistics(&state.navigation, &request, output)
        })
    }

    pub fn preview(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: crate::preview::Request,
    ) -> Result<crate::preview::Reply, String> {
        crate::changes::check_scope(crate::changes::Scope::SyntheticLab)?;
        let layout = manager.snapshot()?;
        let pin = manager.sample()?;
        let job = self
            .review_state(key)?
            .reviews
            .preview
            .reserve(generation, &self.pending)?;
        // Only native code resolves a saved message against fresh checkout
        // evidence. A web request cannot supply the target, text or Git paths.
        let _permit = self.worker.lock().map_err(|_| CANCELED)?;
        if job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        manager.verify_sample()?;
        let fresh = worker::catalog(&pin.source, &job.cancel)?;
        let [repo] = fresh.as_slice() else {
            return Err(INVALID.into());
        };
        if Some(repo.id) != layout.target || repo.identity != pin.repo.identity {
            return Err(INVALID.into());
        }
        let read_draft = |model: &mut crate::workspace::Workspace| {
            model.draft(Some(repo), crate::workspace::DraftRequest::Open {})
        };
        let draft = manager.with_layout(layout.revision, read_draft)?;
        let staged = request.version == crate::preview::Version::Staged;
        let message = if staged {
            draft.review_message()?
        } else {
            None
        };
        manager.verify_sample()?;
        let result = worker::preview(&pin.source, request, message, &job.cancel);
        manager.verify_sample()?;
        manager.with_layout(layout.revision, |model| {
            let mut window = self.review_state(key)?;
            window.reviews.preview.complete(&job)?;
            if !read_draft(model)?.same_revision(&draft) {
                return Err(INVALID.into());
            }
            result
        })
    }

    pub fn overview(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: crate::overview::Request,
    ) -> Result<crate::overview::Summary, String> {
        let state = manager.snapshot()?;
        if !cfg!(target_os = "macos")
            || state.revision != request.revision
            || !state.tabs.contains(&request.repo)
        {
            return Err(INVALID.into());
        }
        let grant = manager.grant(request.repo)?;
        let job = self
            .review_state(key)?
            .reviews
            .overview
            .reserve(generation, &self.pending)?;
        let result = {
            let _guard = self.worker.lock().map_err(|_| CANCELED)?;
            worker::overview(&grant.source, &job.cancel)?
        };
        manager.with_layout(request.revision, |model| {
            let mut w = self.review_state(key)?;
            w.reviews.overview.complete(&job)?;
            if result.repo != request.repo
                || model
                    .entry(request.repo)
                    .is_none_or(|entry| entry.identity != grant.repo.identity)
            {
                return Err(INVALID.into());
            }
            Ok(result)
        })
    }

    pub fn signals(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: signals::Request,
    ) -> Result<signals::Reply, String> {
        let snapshot = manager.snapshot()?;
        let records = manager.with_layout(snapshot.revision, |model| Ok(model.checkpoints()))?;
        let (job, plan) = {
            let mut w = self.review_state(key)?;
            let anchor = w.navigation.signal_anchor(request.ticket())?;
            if snapshot.viewing != Some(anchor.row.repo) {
                return Err(INVALID.into());
            }
            let job = w.reviews.cues.reserve(generation, &self.pending)?;
            let plan = w.reviews.comparison.plan(&request, anchor, &records)?;
            (job, plan)
        };
        let grant = manager.grant(plan.anchor.row.repo)?;
        if grant.repo.identity != plan.anchor.row.identity {
            return Err(INVALID.into());
        }
        let output = {
            let _permit = self.worker.lock().map_err(|_| CANCELED)?;
            worker::signals(&grant.source, &plan, &job.cancel)?
        };
        manager.with_layout(snapshot.revision, |model| {
            let mut w = self.review_state(key)?;
            w.reviews.cues.complete(&job)?;
            if w.navigation.anchor(request.ticket(), 0)? != plan.anchor.row {
                return Err(INVALID.into());
            }
            let (reply, next) = w
                .reviews
                .comparison
                .publish(plan, output, &model.checkpoints())?;
            if let Some(next) = next {
                model.set_checkpoints(next)?;
            }
            Ok(reply)
        })
    }

    pub fn combined(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: combined::Request,
    ) -> Result<combined::Reply, String> {
        let layout = manager.snapshot()?;
        let viewer = manager.grant(layout.viewing.ok_or(INVALID)?)?;
        let target = manager.grant(layout.target.ok_or(INVALID)?)?;
        let (job, pair) = {
            let mut w = self.review_state(key)?;
            let job = w.reviews.combined.reserve(generation, &self.pending)?;
            (job, w.reviews.pair.clone())
        };
        let (next, reply) = {
            let _permit = self.worker.lock().map_err(|_| CANCELED)?;
            pair.advance(request, &viewer, &target, &job.cancel)?
        };
        manager.with_layout(layout.revision, |_| {
            let mut w = self.review_state(key)?;
            w.reviews.combined.complete(&job)?;
            w.reviews.pair = next;
            Ok(reply)
        })
    }

    pub fn bookmarks(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: crate::bookmarks::Request,
    ) -> Result<crate::bookmarks::Reply, String> {
        use crate::bookmarks::{self, Key};
        let layout = manager.snapshot()?;
        let Some(row) = request.row() else {
            // Removing an expired or unavailable record must never start Git.
            return manager.with_layout(layout.revision, |model| {
                let mut w = self.review_state(key)?;
                let job = w.reviews.bookmarks.reserve(generation, &self.pending)?;
                w.reviews.bookmarks.complete(&job)?;
                bookmarks::publish(model, &request, None)
            });
        };
        // Renderer coordinates may reject a changed target, never choose a
        // different grant. A Work Target can be outside the open tabs.
        let draft_target = if let Some((revision, id, _)) = request.pin_target() {
            if layout.revision != revision
                || layout.target != Some(id)
                || !layout
                    .entries
                    .iter()
                    .any(|entry| entry.id == id && entry.available)
            {
                return Err(INVALID.into());
            }
            layout.target
        } else {
            None
        };
        let (job, anchor, read_generation) = manager.with_layout(layout.revision, |_| {
            let mut w = self.review_state(key)?;
            let anchor = w.navigation.anchor(&row.ticket, row.row)?;
            if w.running.is_some()
                || Some(anchor.repo) != layout.viewing
                || !layout.tabs.contains(&anchor.repo)
                || !layout
                    .entries
                    .iter()
                    .any(|entry| entry.id == anchor.repo && entry.available)
            {
                return Err(INVALID.into());
            }
            Ok((
                w.reviews.bookmarks.reserve(generation, &self.pending)?,
                anchor,
                w.generation,
            ))
        })?;
        let source = manager.grant(anchor.repo)?.source;
        let validate = |w: &Window| -> Result<(), String> {
            if w.generation != read_generation
                || w.running.is_some()
                || job.cancel.load(Ordering::Acquire)
                || w.navigation.anchor(&row.ticket, row.row)? != anchor
            {
                return Err(CANCELED.into());
            }
            Ok(())
        };
        let target = draft_target.map(|id| manager.grant(id)).transpose()?;
        let (proof, check, output, observed) = {
            // A page can be replaced while waiting for the window's worker.
            // Resolve the original ticket on both sides of the isolated read.
            let _permit = self.worker.lock().map_err(|_| CANCELED)?;
            let (proof, check) =
                manager.with_bookmark_row(layout.revision, anchor.repo, draft_target, |model| {
                    let w = self.review_state(key)?;
                    validate(&w)?;
                    let checkout = model.entry(anchor.repo).ok_or(INVALID)?;
                    let proof = Key::new(&anchor, checkout)?;
                    let check = links::Check::loaded_row(&anchor, checkout, row.row)?;
                    bookmarks::preflight(model, &request, &proof)?;
                    Ok((proof, check))
                })?;
            let output = worker::link(&source, &check, &job.cancel).map_err(|_| {
                "Cannot verify this bookmark in the loaded history. Reload the original log."
            })?;
            let observed = if let Some(grant) = target {
                // Never dispatch another worker after the owner, tab,
                // draft or layout has already changed.
                manager.with_bookmark_row(layout.revision, anchor.repo, draft_target, |model| {
                    let w = self.review_state(key)?;
                    validate(&w)?;
                    let (.., id, token) = request.pin_target().ok_or(INVALID)?;
                    model.check_pin_token(id, token)
                })?;
                let rows = worker::catalog(&grant.source, &job.cancel)?;
                let [repo] = rows.as_slice() else {
                    return Err(INVALID.into());
                };
                Some(repo.clone())
            } else {
                None
            };
            (proof, check, output, observed)
        };
        manager.with_bookmark_row(layout.revision, anchor.repo, draft_target, |model| {
            let mut w = self.review_state(key)?;
            w.reviews.bookmarks.complete(&job)?;
            validate(&w)?;
            let entry = model.entry(anchor.repo).ok_or(INVALID)?;
            check.accepts(entry)?;
            check.verified_row(output)?;
            if proof != Key::new(&anchor, entry)? {
                return Err(INVALID.into());
            }
            match observed {
                Some(target) => bookmarks::publish_pin(model, &request, proof, &target),
                None => bookmarks::publish(model, &request, Some(proof)),
            }
        })
    }

    pub fn links(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: links::Request,
    ) -> Result<LinkReply, String> {
        let layout = manager.snapshot()?;
        let (job, plan) = manager.with_layout(layout.revision, |model| {
            let mut w = self.review_state(key)?;
            let selected = if let Some((ticket, row)) = request.row() {
                let anchor = w.navigation.anchor(ticket, row)?;
                if Some(anchor.repo) != layout.viewing {
                    return Err(INVALID.into());
                }
                let checkout = model.entry(anchor.repo).ok_or(INVALID)?;
                if checkout.identity != anchor.identity {
                    return Err(INVALID.into());
                }
                Some((anchor, checkout))
            } else {
                None
            };
            let job = w.reviews.linked.reserve(generation, &self.pending)?;
            Ok((job, model.links()?.plan(request, selected)?))
        })?;
        let mut results = Vec::new();
        for check in &plan.checks {
            let source = manager.grant(check.repo)?.source;
            let _permit = self.worker.lock().map_err(|_| CANCELED)?;
            results.push(worker::link(&source, check, &job.cancel)?);
        }
        let (reply, workspace) = manager.publish_link(layout.revision, |model| {
            let mut w = self.review_state(key)?;
            w.reviews.linked.complete(&job)?;
            let (reply, next, jump) = model.links()?.publish(plan, results)?;
            let jumped = match (next, jump) {
                (Some(state), None) => {
                    model.set_links(state)?;
                    false
                }
                (None, Some(to)) => {
                    model.jump(to)?;
                    w.revoke();
                    w.navigation = Navigation::default();
                    true
                }
                (None, None) => false,
                _ => return Err(INVALID.into()),
            };
            Ok((reply, jumped))
        })?;
        Ok(LinkReply { reply, workspace })
    }
}
