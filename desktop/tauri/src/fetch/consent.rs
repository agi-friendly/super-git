//! One native decision for a single reviewed Practice origin.
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};

// The host builds the entire review from its checked group. An unfamiliar
// transport must never inherit the Practice wording or an approval.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
enum Transport {
    Local = 1,
    Loopback = 2,
}

fn review_transport(text: &str) -> Option<Transport> {
    if text.len() > 64 * 1024 || text.contains('\0') {
        return None;
    }
    let (title, details) = text.split_once('\n')?;
    if details.trim().is_empty() {
        return None;
    }
    match title {
        "Local bare repository" => Some(Transport::Local),
        "Loopback HTTPS" => Some(Transport::Loopback),
        _ => None,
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
    // SAFETY: The sheet clears its sole context before the terminal call,
    // even on cancellation or a late callback after the host stopped waiting.
    let answer = unsafe { Box::from_raw(context.cast::<Answer>()) };
    let _ = answer.sender.try_send(yes && !answer.stopped());
}

extern "C" {
    fn pthread_main_np() -> i32;
    fn sg_fetch_consent(
        owner: *mut c_void,
        transport: Transport,
        bytes: *const u8,
        length: usize,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, bool),
    );
}

pub(super) fn approve(window: &WebviewWindow, text: String, cancelled: Arc<AtomicBool>) -> bool {
    // SAFETY: Darwin's parameterless thread query. Never block the event loop.
    if unsafe { pthread_main_np() } != 0 || window.label() != "primary" {
        return false;
    }
    let Some(transport) = review_transport(&text) else {
        return false;
    };
    // The host still checks the original ticket's lifetime and target after
    // the sheet returns. Time spent waiting for the UI counts toward this cap.
    let deadline = Instant::now() + Duration::from_secs(300);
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
    let show = move || {
        let Ok(handle) = owner.ns_window() else {
            return;
        };
        let current = owner.get_webview_window("primary");
        if current.and_then(|w| w.ns_window().ok()) != Some(handle) || answer.stopped() {
            return;
        }
        // SAFETY: Resolve the live NSWindow on its UI thread. The native
        // boundary copies the text synchronously and owns this answer even
        // if the caller times out before the panel completes.
        unsafe {
            sg_fetch_consent(
                handle,
                transport,
                text.as_ptr(),
                text.len(),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_practice_transports_with_a_review_have_a_prompt() {
        assert!(review_transport("Local bare repository\norigin/main") == Some(Transport::Local));
        assert!(review_transport("Loopback HTTPS\norigin/main") == Some(Transport::Loopback));
        for bad in [
            "",
            "Loopback HTTPS",
            "Loopback HTTPS\n ",
            "Local bare repository\nmain\0other",
            "HTTPS\norigin/main",
            "Loopback HTTPS extra\norigin/main",
        ] {
            assert!(review_transport(bad).is_none());
        }
        assert!(review_transport(&format!("Loopback HTTPS\n{}", "x".repeat(65536))).is_none());
    }

    #[test]
    fn a_missing_window_declines_once_without_opening_a_sheet() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let answer = Box::new(Answer {
            cancelled: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + Duration::from_secs(30),
            sender,
        });
        let text = b"Local bare repository\norigin/main";
        // SAFETY: No owner exists. The guard must reply before any AppKit UI.
        unsafe {
            sg_fetch_consent(
                std::ptr::null_mut(),
                Transport::Local,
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
    fn only_a_live_explicit_acceptance_can_succeed() {
        for (cancelled, expired, yes, accepted) in [
            (false, false, true, true),
            (false, false, false, false),
            (true, false, true, false),
            (false, true, true, false),
        ] {
            let (sender, receiver) = mpsc::sync_channel(1);
            let now = Instant::now();
            let answer = Box::new(Answer {
                cancelled: Arc::new(AtomicBool::new(cancelled)),
                deadline: if expired {
                    now
                } else {
                    now + Duration::from_secs(60)
                },
                sender,
            });
            let context = Box::into_raw(answer).cast();
            // SAFETY: Poll the live context, then transfer ownership exactly once.
            unsafe {
                assert_eq!(stopped(context), cancelled || expired);
                finish(context, yes);
            }
            assert_eq!(receiver.try_recv(), Ok(accepted));
            assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        }
    }
}
