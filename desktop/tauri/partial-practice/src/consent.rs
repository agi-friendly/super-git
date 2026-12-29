//! A sheet belongs to one native window and one still-live read request.
//! Only the selected fixture and its previously checked tip reach AppKit.
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};

const TIMEOUT: Duration = Duration::from_secs(300);

fn valid_tip(head: &str) -> bool {
    head.len() == 40
        && head
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        && head.bytes().any(|b| b != b'0')
}

// Dropping the awaiting command must also revoke an already queued sheet,
// even when no replacement command has advanced the session generation.
struct Waiting(Arc<AtomicBool>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct Request {
    waiting: Arc<AtomicBool>,
    active: Arc<AtomicU32>,
    generation: u32,
    deadline: Instant,
}

impl Request {
    fn live(&self) -> bool {
        self.generation != 0
            && self.active.load(Ordering::Acquire) == self.generation
            && self.waiting.load(Ordering::Acquire)
            && Instant::now() < self.deadline
    }
}

// Called only on AppKit's thread. A replacement with the same Tauri label
// cannot receive the original window's decision.
fn primary(window: &WebviewWindow) -> Option<*mut c_void> {
    let handle = window.ns_window().ok()?;
    let current = window.get_webview_window("primary")?.ns_window().ok()?;
    (!handle.is_null() && handle == current).then_some(handle)
}

struct Answer {
    request: Arc<Request>,
    window: WebviewWindow,
    handle: *mut c_void,
    sender: mpsc::SyncSender<bool>,
}

unsafe extern "C" fn stopped(context: *const c_void) -> bool {
    // SAFETY: Native code polls only on the main thread while it owns the box.
    let answer = unsafe { &*context.cast::<Answer>() };
    !answer.request.live()
}

unsafe extern "C" fn finish(context: *mut c_void, accepted: bool) {
    // SAFETY: The sheet clears the context before its only terminal callback.
    let answer = unsafe { Box::from_raw(context.cast::<Answer>()) };
    let confirmed =
        accepted && primary(&answer.window) == Some(answer.handle) && answer.request.live();
    let _ = answer.sender.try_send(confirmed);
}

extern "C" {
    fn sg_partial_consent(
        owner: *mut c_void,
        linked: bool,
        head: *const u8,
        length: usize,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, bool),
    );
}

pub(crate) async fn confirm(
    window: WebviewWindow,
    linked: bool,
    generation: u32,
    active: Arc<AtomicU32>,
    head: &str,
) -> bool {
    if window.label() != "primary" || !valid_tip(head) {
        return false;
    }
    let waiting = Waiting(Arc::new(AtomicBool::new(true)));
    let deadline = Instant::now() + TIMEOUT;
    let request = Arc::new(Request {
        waiting: waiting.0.clone(),
        active,
        generation,
        deadline,
    });
    if !request.live() {
        return false;
    }

    let head = head.to_owned();
    let (sender, receiver) = mpsc::sync_channel(1);
    let owner = window.clone();
    let pending = request.clone();
    let show = move || {
        let Some(handle) = primary(&owner) else {
            return;
        };
        if !pending.live() {
            return;
        }
        let answer = Box::new(Answer {
            request: pending,
            window: owner,
            handle,
            sender,
        });
        // SAFETY: The owner was resolved on the main thread. AppKit copies
        // the tip synchronously and owns the callback even after timeout.
        unsafe {
            sg_partial_consent(
                handle,
                linked,
                head.as_ptr(),
                head.len(),
                Box::into_raw(answer).cast(),
                stopped,
                finish,
            );
        }
    };
    if window.run_on_main_thread(show).is_err() {
        return false;
    }
    let accepted = tauri::async_runtime::spawn_blocking(move || {
        receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false);
    accepted && request.live()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_literal_tip_can_reach_the_question() {
        let id = "0123456789abcdef0123456789abcdef01234567";
        assert!(valid_tip(id));
        for invalid in [
            &id[..39],
            &id.to_uppercase(),
            &"0".repeat(40),
            &format!("{id}\n"),
        ] {
            assert!(!valid_tip(invalid));
        }
    }

    #[test]
    fn expiry_supersession_and_abandonment_each_end_the_decision() {
        let waiting = Waiting(Arc::new(AtomicBool::new(true)));
        let mut request = Request {
            waiting: waiting.0.clone(),
            active: Arc::new(AtomicU32::new(3)),
            generation: 3,
            deadline: Instant::now() + TIMEOUT,
        };
        assert!(request.live());
        request.active.store(4, Ordering::Release);
        assert!(!request.live());
        request.generation = 4;
        request.deadline = Instant::now();
        assert!(!request.live());
        request.deadline += TIMEOUT;
        assert!(request.live());
        drop(waiting);
        assert!(!request.live());
    }
}
