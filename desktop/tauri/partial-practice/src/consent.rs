//! A sheet belongs to one native window and one still-live read request.
//! AppKit receives just the two sealed URLs and their original HEADs.
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc,
    },
    time::Instant,
};
use tauri::{Manager, WebviewWindow};

use super::{check::Step, Reply, CANCEL, DENY};
use super_git_core::git::log::primary_page::sample::{Choice, FolderMenu, Selection};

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
    menu: FolderMenu,
    sender: mpsc::SyncSender<Reply<Selection>>,
}

unsafe extern "C" fn stopped(context: *const c_void) -> bool {
    // SAFETY: Native code polls only on the main thread while it owns the box.
    let answer = unsafe { &*context.cast::<Answer>() };
    !answer.request.live()
}

// A role code alone is insufficient. Both native and scripted outcomes
// must agree with the exact bytes captured in this session before any I/O.
fn selected(menu: FolderMenu, code: i32, bytes: &[u8]) -> Reply<Selection> {
    let choice = match code {
        0 if bytes.is_empty() => return Err(CANCEL),
        1 => Choice::Main,
        2 => Choice::Linked,
        _ => return Err(DENY),
    };
    menu.select(choice, bytes).map_err(|_| DENY)
}

unsafe extern "C" fn finish(context: *mut c_void, code: i32, path: *const u8, length: usize) {
    // SAFETY: The sheet clears the context before its only terminal callback.
    let answer = unsafe { Box::from_raw(context.cast::<Answer>()) };
    let result = if !answer.request.live() || primary(&answer.window) != Some(answer.handle) {
        Err(CANCEL)
    } else if path.is_null() && length == 0 {
        selected(answer.menu, code, &[])
    } else if !path.is_null() && (1..1024).contains(&length) {
        // SAFETY: AppKit owns this NSData for the duration of this callback.
        // The slice is compared here and never sent to the worker.
        let bytes = unsafe { std::slice::from_raw_parts(path, length) };
        selected(answer.menu, code, bytes)
    } else {
        Err(DENY)
    };
    let _ = answer.sender.try_send(result);
}

extern "C" {
    fn sg_partial_choose(
        owner: *mut c_void,
        main: *const u8,
        main_len: usize,
        linked: *const u8,
        linked_len: usize,
        main_head: *const u8,
        linked_head: *const u8,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    );
    fn sg_partial_probe(
        owner: *mut c_void,
        main: *const u8,
        main_len: usize,
        linked: *const u8,
        linked_len: usize,
        main_head: *const u8,
        linked_head: *const u8,
        step: i32,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    );
}

pub(crate) async fn choose(
    window: WebviewWindow,
    generation: u32,
    active: Arc<AtomicU32>,
    menu: FolderMenu,
    scripted: Option<Step>,
) -> Reply<Selection> {
    if window.label() != "primary"
        || !valid_tip(Choice::Main.sealed_tip())
        || !valid_tip(Choice::Linked.sealed_tip())
    {
        return Err(DENY);
    }
    let deadline = menu.deadline();
    let waiting = Waiting(Arc::new(AtomicBool::new(true)));
    let request = Arc::new(Request {
        waiting: waiting.0.clone(),
        active,
        generation,
        deadline,
    });
    if !request.live() {
        return Err(CANCEL);
    }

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
            menu,
            sender,
        });
        let main = answer.menu.path(Choice::Main);
        let linked = answer.menu.path(Choice::Linked);
        // SAFETY: The boxed menu keeps both immutable buffers alive.
        // AppKit copies them before it can release the box via finish.
        let (main_path, main_len) = (main.as_ptr(), main.len());
        let (linked_path, linked_len) = (linked.as_ptr(), linked.len());
        let first = Choice::Main.sealed_tip().as_ptr();
        let second = Choice::Linked.sealed_tip().as_ptr();
        let context = Box::into_raw(answer).cast();
        unsafe {
            if let Some(step) = scripted {
                let code = match step {
                    Step::Cancel => 0,
                    Step::Choose(Choice::Main) => 1,
                    Step::Choose(Choice::Linked) => 2,
                };
                sg_partial_probe(
                    handle,
                    main_path,
                    main_len,
                    linked_path,
                    linked_len,
                    first,
                    second,
                    code,
                    context,
                    stopped,
                    finish,
                );
            } else {
                sg_partial_choose(
                    handle,
                    main_path,
                    main_len,
                    linked_path,
                    linked_len,
                    first,
                    second,
                    context,
                    stopped,
                    finish,
                );
            }
        }
    };
    if window.run_on_main_thread(show).is_err() {
        return Err(CANCEL);
    }
    let accepted = tauri::async_runtime::spawn_blocking(move || {
        receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(Err(CANCEL))
    })
    .await
    .unwrap_or(Err(CANCEL));
    if request.live() {
        accepted
    } else {
        Err(CANCEL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    const TIMEOUT: Duration = Duration::from_secs(300);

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
