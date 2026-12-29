//! Read-only inspectors share a worker budget with their window. Cancellation
//! of one inspector must never be treated as a change of Git authority.
use super::*;
use crate::{
    changes,
    organizer::{Organizer, ReadGrant},
    revision,
    workspace::DraftRequest,
};

#[derive(Default)]
pub(super) struct Inspector {
    pub(super) generation: u64,
    request: Option<Arc<AtomicBool>>,
}

impl Inspector {
    pub(super) fn stop(&mut self) {
        if let Some(c) = self.request.take() {
            c.store(true, Ordering::Release);
        }
    }
    pub(super) fn cancel(&mut self, generation: u64) {
        if generation >= self.generation {
            self.generation = generation;
            self.stop();
        }
    }
    pub(super) fn check_next(&self, generation: u64) -> Result<(), String> {
        if generation <= self.generation || generation > 9_007_199_254_740_991 {
            return Err(CANCELED.into());
        }
        Ok(())
    }

    pub(super) fn reserve(
        &mut self,
        generation: u64,
        pending: &Arc<AtomicUsize>,
    ) -> Result<Job, String> {
        self.check_next(generation)?;
        if pending.fetch_add(1, Ordering::AcqRel) >= 8 {
            pending.fetch_sub(1, Ordering::AcqRel);
            return Err("Too many outstanding reads.".into());
        }
        self.cancel(generation);
        let cancel = Arc::new(AtomicBool::new(false));
        self.request = Some(cancel.clone());
        Ok(Job {
            cancel,
            pending: pending.clone(),
        })
    }
    pub(super) fn complete(&mut self, job: &Job) -> Result<(), String> {
        if self
            .request
            .as_ref()
            .is_none_or(|c| !Arc::ptr_eq(c, &job.cancel))
        {
            return Err(CANCELED.into());
        }
        self.request = None;
        Ok(())
    }
}

pub(super) struct Job {
    pub(super) cancel: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.pending.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Inspection {
    job: Job,
    plan: revision::Plan,
}
impl Inspection {
    pub fn anchor(&self) -> &revision::Anchor {
        &self.plan.anchor
    }
    pub fn run(self, view: &View, source: &Source) -> Result<revision::Reply, String> {
        let _guard = view.worker.lock().map_err(|_| CANCELED)?;
        let data = worker::revision(source, &self.plan, &self.job.cancel)?;
        let mut state = view.window.lock().map_err(|_| CANCELED)?;
        state.files.complete(&self.job)?;
        state.viewer.publish(self.plan, data)
    }
}

impl View {
    pub fn inspect(
        &self,
        key: &str,
        generation: u64,
        request: revision::Request,
    ) -> Result<Inspection, String> {
        let mut state = self.window.lock().map_err(|_| CANCELED)?;
        if key.is_empty() || state.key != key {
            return Err(CANCELED.into());
        }
        let opening = if let revision::Request::Open { ticket, row, .. } = &request {
            Some(state.navigation.anchor(ticket, *row)?)
        } else {
            None
        };
        let plan = state.viewer.plan(&request, opening)?;
        let job = state.files.reserve(generation, &self.pending)?;
        #[cfg(target_os = "macos")]
        {
            // Do not let a still-visible old ticket initiate another export
            // while the replacement Details or Files read is in flight.
            state.viewer.revoke_details();
            state.reviews.statistics.stop();
            state.patch.reset();
        }
        Ok(Inspection { job, plan })
    }

    pub fn read_changes(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        (revision, pin): (u64, ReadGrant),
        request: changes::Request,
    ) -> Result<changes::Reply, String> {
        let job = {
            let mut state = self.window.lock().map_err(|_| CANCELED)?;
            if key.is_empty() || state.key != key {
                return Err(CANCELED.into());
            }
            let job = state.changes.reserve(generation, &self.pending)?;
            if matches!(request, changes::Request::List {}) {
                state.candidate_list = None;
            }
            job
        };
        let _guard = self.worker.lock().map_err(|_| CANCELED)?;
        if request.requires_content_pin() {
            return self.review_contents(manager, key, (revision, pin), job, request);
        }
        let listing = matches!(request, changes::Request::List {});
        // Observe the saved revision before I/O, without passing draft text
        // into the child or fetching metadata outside its preflight.
        let saved = if matches!(request, changes::Request::Staged { .. }) {
            if manager.practice() {
                return Err(CANCELED.into());
            }
            Some(manager.with_layout(revision, |model| model.draft(None, DraftRequest::Open {}))?)
        } else {
            None
        };
        let data = worker::changes(&pin.source, request, &job.cancel);
        manager
            .with_layout(revision, |model| {
                let mut window = self.window.lock().map_err(|_| CANCELED)?;
                window.changes.complete(&job)?;
                if key != window.key
                    || model.snapshot().target != Some(pin.repo.id)
                    || model
                        .entry(pin.repo.id)
                        .is_none_or(|entry| entry.identity != pin.repo.identity)
                {
                    return Err(CANCELED.into());
                }
                let mut data = data?;
                if matches!(
                    data,
                    changes::Reply::Candidate { .. } | changes::Reply::Working { .. }
                ) {
                    return Err(CANCELED.into());
                }
                if listing
                    && crate::STANDARD_ORGANIZER
                    && cfg!(target_os = "macos")
                    && !manager.practice()
                {
                    // A stale profile must not turn an otherwise valid status
                    // display into authority to compare a saved message.
                    window.candidate_list =
                        candidate::CandidateList::remember(model, revision, &pin.repo, &data).ok();
                }
                match (&mut data, saved) {
                    (
                        changes::Reply::Staged {
                            head,
                            branch,
                            message,
                            ..
                        },
                        Some(original),
                    ) => {
                        if message.is_some()
                            || !model
                                .draft(None, DraftRequest::Open {})?
                                .same_revision(&original)
                        {
                            return Err(CANCELED.into());
                        }
                        let observed = Repository {
                            head: head.clone(),
                            branch: branch.clone(),
                            ..pin.repo
                        };
                        let current = model.draft(Some(&observed), DraftRequest::Open {})?;
                        *message = current.review_message()?.map(str::to_owned);
                    }
                    (changes::Reply::Staged { .. }, None) | (_, Some(_)) => {
                        return Err(CANCELED.into())
                    }
                    _ => {}
                }
                Ok(data)
            })?
            .bounded()
    }

    pub fn cancel_panel(&self, key: &str, generation: u64, changes: bool) -> Result<(), String> {
        let mut state = self.window.lock().map_err(|_| CANCELED)?;
        if key.is_empty() || state.key != key {
            return Err(CANCELED.into());
        }
        if changes {
            state.changes.cancel(generation);
        } else {
            if generation >= state.files.generation {
                state.viewer = revision::Viewer::default();
                #[cfg(target_os = "macos")]
                {
                    state.patch.reset();
                    state.reviews.statistics.stop();
                }
            }
            state.files.cancel(generation);
        }
        Ok(())
    }
    pub fn unpin(&self) {
        if let Ok(mut state) = self.window.lock() {
            state.reviews.invalidate();
            state.changes.stop();
            state.candidate_list = None;
            #[cfg(feature = "organizer-changes")]
            {
                state.sealed_list = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_late_inspectors_are_window_bound() {
        let queue = Arc::new(AtomicUsize::new(0));
        let mut first = Inspector::default();
        let mut second = Inspector::default();
        first.cancel(2);
        assert!(first.reserve(2, &queue).is_err());
        let slow = first.reserve(3, &queue).unwrap();
        let active = first.reserve(4, &queue).unwrap();
        let independent = second.reserve(1, &queue).unwrap();
        assert!(slow.cancel.load(Ordering::Acquire));
        assert!(first.complete(&slow).is_err());
        first.cancel(3);
        assert!(first.complete(&active).is_ok());
        assert!(second.complete(&independent).is_ok());
        drop((active, slow, independent));
        assert_eq!(queue.load(Ordering::Acquire), 0);
    }
}
