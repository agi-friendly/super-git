//! Only a native sheet on the originating primary window may grant consent.
use super::Kind;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};
use tauri::{Manager, WebviewWindow};

// Matches the private WriterConsent.m boundary. No renderer-provided labels.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
enum Question {
    Stage = 1,
    ReviewReplacement = 2,
    Replace = 3,
    Commit = 4,
}

fn confirm(action: Kind, replace: bool, mut ask: impl FnMut(Question) -> bool) -> bool {
    match (action, replace) {
        (Kind::Stage, false) => ask(Question::Stage),
        (Kind::Stage, true) => ask(Question::ReviewReplacement) && ask(Question::Replace),
        (Kind::Commit, false) => ask(Question::Commit),
        (Kind::Commit, true) => false,
    }
}

struct Answer {
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    sender: mpsc::SyncSender<bool>,
}

impl Answer {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline
    }
}

unsafe extern "C" fn stopped(context: *const c_void) -> bool {
    // SAFETY: AppKit polls only on the main thread before consuming this box.
    unsafe { &*context.cast::<Answer>() }.stopped()
}

unsafe extern "C" fn finish(context: *mut c_void, yes: bool) {
    // SAFETY: The sheet clears its sole context before this one terminal call,
    // including cancellation, presentation failure and a late sheet callback.
    let answer = unsafe { Box::from_raw(context.cast::<Answer>()) };
    let _ = answer.sender.try_send(yes && !answer.stopped());
}

extern "C" {
    fn pthread_main_np() -> i32;
    fn sg_writer_consent(
        owner: *mut c_void,
        question: Question,
        bytes: *const u8,
        length: usize,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, bool),
    );
}

pub(super) struct Decision<'a> {
    pub action: Kind,
    pub replace: bool,
    pub text: String,
    pub cancelled: Arc<AtomicBool>,
    pub deadline: Instant,
    pub recheck: &'a dyn Fn() -> Result<(), String>,
}

impl Decision<'_> {
    // A second question is a new decision, not a continuation of stale
    // evidence. Keep the original lifetime across both sheets and rechecks.
    fn ask(&self, mut present: impl FnMut(Question) -> bool) -> bool {
        let current = || !self.cancelled.load(Ordering::Acquire) && Instant::now() < self.deadline;
        confirm(self.action, self.replace, |question| {
            if !current() || (question == Question::Replace && (self.recheck)().is_err()) {
                return false;
            }
            current() && present(question) && current()
        })
    }
}

#[cfg(test)]
impl Decision<'_> {
    pub(super) fn simulate(&self, answers: &[bool]) -> bool {
        let mut choices = answers.iter().copied();
        let ok = self.ask(|_| choices.next().unwrap_or(false));
        ok && choices.next().is_none()
    }
    pub(super) fn simulate_with(&self, mut ask: impl FnMut(bool) -> bool) -> bool {
        self.ask(|q| ask(q == Question::Replace))
    }
}

pub(super) fn approve(window: &WebviewWindow, decision: Decision<'_>) -> bool {
    let text = &decision.text;
    let deadline = decision.deadline;
    let cancelled = decision.cancelled.clone();
    // SAFETY: Darwin's parameterless thread query. Never block the event loop.
    if unsafe { pthread_main_np() } != 0
        || window.label() != "primary"
        || text.trim().is_empty()
        || text.contains('\0')
    {
        return false;
    }
    // Compare native window identities only on the main thread. A reused
    // label must not let a replacement window receive the second question.
    let original = Arc::new(AtomicUsize::new(0));
    let text = Arc::new(text.clone());
    decision.ask(|question| {
        let (sender, receiver) = mpsc::sync_channel(1);
        let answer = Answer {
            cancelled: cancelled.clone(),
            deadline,
            sender,
        };
        if answer.stopped() {
            return false;
        }
        let owner = window.clone();
        let review = text.clone();
        let held = original.clone();
        let show = move || {
            let Ok(handle) = owner.ns_window() else {
                return;
            };
            let id = handle as usize;
            if id == 0
                || held
                    .compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire)
                    .is_err_and(|prior| prior != id)
            {
                return;
            }
            let current = owner.get_webview_window("primary");
            if current.and_then(|w| w.ns_window().ok()) != Some(handle) || answer.stopped() {
                return;
            }
            // SAFETY: Resolve the live NSWindow on its UI thread. The native
            // boundary copies the text synchronously and owns the answer even
            // if this worker times out before the panel completes.
            unsafe {
                sg_writer_consent(
                    handle,
                    question,
                    review.as_ptr(),
                    review.len(),
                    Box::into_raw(Box::new(answer)).cast(),
                    stopped,
                    finish,
                );
            }
        };
        window.run_on_main_thread(show).is_ok()
            && receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or(false)
            && !cancelled.load(Ordering::Acquire)
            && Instant::now() < deadline
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn replacement_needs_the_same_review_and_original_deadline() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut decision = Decision {
            action: Kind::Stage,
            replace: true,
            text: "sample".into(),
            cancelled: stop.clone(),
            deadline: Instant::now() + super::super::TTL,
            recheck: &|| Err("changed".into()),
        };
        let mut asked = 0;
        assert!(!decision.ask(|_| {
            asked += 1;
            true
        }));
        assert_eq!(asked, 1);
        decision.recheck = &|| Ok(());
        assert!(!decision.ask(|_| {
            stop.store(true, Ordering::Release);
            true
        }));
        stop.store(false, Ordering::Release);
        decision.deadline = Instant::now();
        assert!(!decision.ask(|_| panic!("expired sheet")));
        decision.deadline = Instant::now() + super::super::TTL;
        assert!(!decision.simulate(&[true]));
        decision.replace = false;
        assert!(!decision.simulate(&[true, true]));
    }

    #[test]
    fn replacing_a_staged_version_requires_both_distinct_answers() {
        for first in [false, true] {
            for second in [false, true] {
                let mut asked = Vec::new();
                let accepted = confirm(Kind::Stage, true, |question| {
                    asked.push(question);
                    match question {
                        Question::ReviewReplacement => first,
                        Question::Replace => second,
                        _ => panic!("unexpected action"),
                    }
                });
                assert!(asked.starts_with(&[Question::ReviewReplacement]));
                assert_eq!(asked.len(), if first { 2 } else { 1 });
                assert_eq!(accepted, first && second);
            }
        }
        assert!(!confirm(Kind::Commit, true, |_| panic!("invalid request")));
        assert!(confirm(Kind::Commit, false, |q| q == Question::Commit));
        assert!(confirm(Kind::Stage, false, |q| q == Question::Stage));
    }

    #[test]
    fn native_panel_rejects_a_missing_window_and_releases_the_sender() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let answer = Box::new(Answer {
            cancelled: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + Duration::from_secs(30),
            sender,
        });
        let text = b"Test review";
        // SAFETY: No owner exists. The native guard must respond without
        // creating a window or asking for any user input.
        unsafe {
            sg_writer_consent(
                std::ptr::null_mut(),
                Question::Commit,
                text.as_ptr(),
                text.len(),
                Box::into_raw(answer).cast(),
                stopped,
                finish,
            );
        }
        assert_eq!(receiver.try_recv(), Ok(false));
        assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn cancellation_and_expiry_beat_an_affirmative_callback() {
        for cancelled in [false, true] {
            let (sender, receiver) = mpsc::sync_channel(1);
            let now = Instant::now();
            let answer = Box::new(Answer {
                cancelled: Arc::new(AtomicBool::new(cancelled)),
                deadline: if cancelled {
                    now + Duration::from_secs(60)
                } else {
                    now
                },
                sender,
            });
            let context = Box::into_raw(answer).cast();
            // SAFETY: As in the native bridge, poll a live context then
            // transfer ownership exactly once.
            unsafe {
                assert!(stopped(context));
                finish(context, true);
            }
            assert_eq!(receiver.recv().ok(), Some(false));
        }
    }
}
