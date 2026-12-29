//! The two webviews share only the approved catalog. Selection, anchors and
//! cancellation stay window-local, including when a closed window is reopened.
#[cfg(all(target_os = "macos", feature = "manager-branches"))]
pub mod branches;
mod candidate;
mod inspector;
#[cfg(target_os = "macos")]
pub mod patch;
mod reviews;
#[cfg(feature = "organizer-changes")]
mod sealed;
#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
pub mod selected;
pub(crate) mod single;
pub mod tracking;
use inspector::Inspector;
pub use reviews::{LinkReply, Panel};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};

use crate::navigation::{Action, Navigation, Reply, CANCELED};
use crate::reader::Repository;
use crate::worker::{self, Source};

#[derive(Default)]
struct Window {
    key: String,
    generation: u64,
    running: Option<Arc<AtomicBool>>,
    navigation: Navigation,
    files: Inspector,
    changes: Inspector,
    candidate_list: Option<candidate::CandidateList>,
    #[cfg(feature = "organizer-changes")]
    sealed_list: Option<sealed::List>,
    viewer: crate::revision::Viewer,
    #[cfg(target_os = "macos")]
    patch: patch::Panel,
    reviews: reviews::Reviews,
}
impl Window {
    fn revoke(&mut self) {
        self.stop();
        self.reviews.invalidate();
        self.files.stop();
        #[cfg(target_os = "macos")]
        self.patch.reset();
        self.changes.stop();
        self.candidate_list = None;
        #[cfg(feature = "organizer-changes")]
        {
            self.sealed_list = None;
        }
        self.viewer = Default::default();
    }

    fn stop(&mut self) {
        if let Some(token) = self.running.take() {
            token.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
pub struct View {
    window: Mutex<Window>,
    // A burst of tab changes can replace a queued task. One worker per view
    // may actually start Git, and only after an earlier one has exited.
    worker: Mutex<()>,
    pending: Arc<AtomicUsize>,
}
impl View {
    // A receipt read shares this window's single Git worker. It never
    // acquires a write permit or takes a pending confirmation.
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    pub(crate) fn history_slot(
        &self,
        stop: &AtomicBool,
    ) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        use std::{
            sync::TryLockError,
            time::{Duration, Instant},
        };
        // Give the superseded inspector time to terminate its child. No
        // profile, journal or approval lock is held while we wait.
        let start = Instant::now();
        while !stop.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
            match self.worker.try_lock() {
                Ok(slot) => return Ok(slot),
                Err(TryLockError::Poisoned(_)) => break,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        Err(CANCELED.into())
    }

    pub fn begin(&self) -> Result<String, String> {
        let mut window = self.window.lock().map_err(|_| CANCELED)?;
        window.revoke();
        *window = Window {
            key: uuid::Uuid::new_v4().to_string(),
            ..Window::default()
        };
        Ok(window.key.clone())
    }
    pub fn close(&self) {
        if let Ok(mut window) = self.window.lock() {
            window.revoke();
            *window = Window::default();
        }
    }
    pub fn authorize(&self, key: &str) -> Result<(), String> {
        let window = self.window.lock().map_err(|_| CANCELED)?;
        if key.is_empty() || key != window.key {
            return Err(CANCELED.into());
        }
        Ok(())
    }
    pub fn invalidate(&self) {
        if let Ok(mut window) = self.window.lock() {
            window.revoke();
            window.navigation = Navigation::default();
        }
    }
    pub fn reading(
        &self,
        key: &str,
        ticket: &str,
        row: usize,
        first: usize,
        pixel: f64,
    ) -> Result<(usize, crate::workspace::Reading), String> {
        let window = self.window.lock().map_err(|_| CANCELED)?;
        if key.is_empty() || key != window.key {
            return Err(CANCELED.into());
        }
        window.navigation.reading(ticket, row, first, pixel)
    }
    pub fn cancel(&self, key: &str, generation: u64) -> Result<(), String> {
        let mut window = self.window.lock().map_err(|_| CANCELED)?;
        if !key.is_empty() && window.key == key && generation >= window.generation {
            // A cancel IPC may reach us before the read it supersedes.
            window.generation = generation;
            window.stop();
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn schedule(
        &self,
        key: &str,
        generation: u64,
        action: &Action,
        repos: &[Repository],
    ) -> Result<Task, String> {
        self.schedule_read(key, generation, action, repos, None)
    }

    pub fn schedule_read(
        &self,
        key: &str,
        generation: u64,
        action: &Action,
        repos: &[Repository],
        saved: Option<(usize, crate::workspace::Reading)>,
    ) -> Result<Task, String> {
        let mut window = self.window.lock().map_err(|_| CANCELED)?;
        if key.is_empty()
            || key != window.key
            || generation <= window.generation
            || generation > 9_007_199_254_740_991
        {
            return Err(CANCELED.into());
        }
        if matches!(action, Action::Open { .. }) {
            window.navigation.saved = saved;
            window.reviews.invalidate();
            window.files.stop();
            #[cfg(target_os = "macos")]
            window.patch.reset();
            window.viewer = Default::default();
        }
        let request = window.navigation.plan(action, repos)?;
        // Bound the number of blocked jobs too, even if a renderer floods IPC.
        if self.pending.fetch_add(1, Ordering::AcqRel) >= 8 {
            self.pending.fetch_sub(1, Ordering::AcqRel);
            return Err("Too many pending reads. Retry shortly.".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        window.stop();
        window.generation = generation;
        window.running = Some(cancel.clone());
        Ok(Task {
            request,
            cancel,
            pending: self.pending.clone(),
        })
    }
}

pub struct Task {
    request: crate::reader::ReadRequest,
    cancel: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.pending.fetch_sub(1, Ordering::AcqRel);
    }
}
impl Task {
    pub fn repo(&self) -> usize {
        self.request.repo
    }
    pub fn run(
        self,
        view: &View,
        source: &Source,
        repo: &Repository,
        display_id: &str,
    ) -> Result<Reply, String> {
        let waiting = crate::timing::Span::start("host", "history-slot");
        let _guard = view.worker.lock().map_err(|_| CANCELED)?;
        drop(waiting);
        if self.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        let result = worker::read(source, &repo.identity, self.request.clone(), &self.cancel);
        let mut window = view.window.lock().map_err(|_| CANCELED)?;
        if self.cancel.load(Ordering::Acquire)
            || !window
                .running
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &self.cancel))
        {
            return Err(CANCELED.into());
        }
        window.running = None;
        window
            .navigation
            .publish(&self.request, result?, repo, display_id)
    }
}
