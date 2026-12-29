//! Owner-attached AppKit panels. Only ordinary Main Only can obtain a native
//! choice; hidden checks retain their separate scripted launcher protocol.
use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};

const FAILED: &str =
    "Could not complete the Main Only folder choice. Try again from the active Organizer window.";
struct Answer {
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    sender: mpsc::SyncSender<Result<Option<Vec<u8>>, String>>,
}
impl Answer {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline
    }
}
unsafe extern "C" fn stopped(context: *const c_void) -> bool {
    // SAFETY: The native sheet checks before consuming the sole context.
    unsafe { &*context.cast::<Answer>() }.stopped()
}
unsafe extern "C" fn finish(context: *mut c_void, status: i32, bytes: *const u8, len: usize) {
    // SAFETY: Exactly one terminal callback consumes the context. Native
    // path bytes, when present, live until this synchronous callback returns.
    let answer = unsafe { Box::from_raw(context.cast::<Answer>()) };
    let value = if answer.stopped() || status == 0 {
        Ok(None)
    } else if status != 1 || len >= 1024 || (len != 0 && bytes.is_null()) {
        Err(FAILED.into())
    } else if len == 0 {
        Ok(Some(Vec::new()))
    } else {
        Ok(Some(
            unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec(),
        ))
    };
    let _ = answer.sender.try_send(value);
}
extern "C" {
    fn pthread_main_np() -> i32;
    fn sg_main_pick(
        owner: *mut c_void,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    );
    fn sg_main_confirm(
        owner: *mut c_void,
        chosen: *const u8,
        chosen_len: usize,
        exact: *const u8,
        exact_len: usize,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    );
}
enum Prompt {
    Pick,
    Confirm(String, String),
}
fn ask(
    window: Option<&WebviewWindow>,
    cancel: Arc<AtomicBool>,
    prompt: Prompt,
) -> Result<Option<Vec<u8>>, String> {
    let window = window.filter(|w| w.label() == "primary").ok_or(FAILED)?;
    // SAFETY: Darwin thread query; waiting on UI thread would deadlock.
    if unsafe { pthread_main_np() } != 0 {
        return Err(FAILED.into());
    }
    let deadline = Instant::now() + Duration::from_secs(300);
    let (sender, receiver) = mpsc::sync_channel(1);
    let answer = Answer {
        cancelled: cancel.clone(),
        deadline,
        sender,
    };
    if answer.stopped() {
        return Ok(None);
    }
    let owner = window.clone();
    window
        .run_on_main_thread(move || {
            let Ok(handle) = owner.ns_window() else {
                return;
            };
            if owner
                .get_webview_window("primary")
                .and_then(|w| w.ns_window().ok())
                != Some(handle)
                || answer.stopped()
            {
                return;
            }
            // SAFETY: Native window resolved on UI thread; the sheet copies strings
            // synchronously and owns its terminal callback context.
            unsafe {
                let context = Box::into_raw(Box::new(answer)).cast();
                match prompt {
                    Prompt::Pick => sg_main_pick(handle, context, stopped, finish),
                    Prompt::Confirm(chosen, exact) => sg_main_confirm(
                        handle,
                        chosen.as_ptr(),
                        chosen.len(),
                        exact.as_ptr(),
                        exact.len(),
                        context,
                        stopped,
                        finish,
                    ),
                }
            }
        })
        .map_err(|_| FAILED)?;
    // The native timer retires a canceled/expired sheet; wait for callback
    // cleanup, not just cancellation acknowledgement. A wedged UI cannot
    // keep the worker forever; any late result is refused.
    let result = receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()) + Duration::from_secs(2))
        .map_err(|_| FAILED)??;
    if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
        return Ok(None);
    }
    Ok(result)
}
pub(super) fn choose(
    window: Option<&WebviewWindow>,
    cancel: Arc<AtomicBool>,
) -> Result<Option<PathBuf>, String> {
    ask(window, cancel, Prompt::Pick)?
        .map(|bytes| {
            String::from_utf8(bytes)
                .map(PathBuf::from)
                .map_err(|_| FAILED.into())
                .and_then(|path| {
                    if crate::workspace::valid_main_path(&path) {
                        Ok(path)
                    } else {
                        Err(FAILED.into())
                    }
                })
        })
        .transpose()
}
pub(super) fn confirm(
    window: Option<&WebviewWindow>,
    chosen: &Path,
    exact: &Path,
    cancel: Arc<AtomicBool>,
) -> Result<bool, String> {
    if !crate::workspace::valid_main_path(chosen) || !crate::workspace::valid_main_path(exact) {
        return Err(FAILED.into());
    }
    let prompt = Prompt::Confirm(
        chosen.to_str().ok_or(FAILED)?.to_owned(),
        exact.to_str().ok_or(FAILED)?.to_owned(),
    );
    match ask(window, cancel, prompt)? {
        None => Ok(false),
        Some(bytes) if bytes.is_empty() => Ok(true),
        _ => Err(FAILED.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_owner_never_prompts_or_returns_authority() {
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(choose(None, cancel.clone()).is_err());
        assert!(confirm(None, Path::new("/example"), Path::new("/example"), cancel).is_err());
    }
    #[test]
    fn terminal_callback_refuses_cancel_timeout_and_invalid_status() {
        for (cancelled, expired, status, expected) in [
            (false, false, 1, Ok(Some(Vec::new()))),
            (true, false, 1, Ok(None)),
            (false, true, 1, Ok(None)),
            (false, false, 0, Ok(None)),
            (false, false, -1, Err(FAILED.into())),
        ] {
            let (sender, receiver) = mpsc::sync_channel(1);
            let now = Instant::now();
            let answer = Box::new(Answer {
                cancelled: Arc::new(AtomicBool::new(cancelled)),
                deadline: if expired {
                    now
                } else {
                    now + Duration::from_secs(10)
                },
                sender,
            });
            // SAFETY: Test exclusively owns each context; consume exactly once.
            unsafe {
                finish(Box::into_raw(answer).cast(), status, std::ptr::null(), 0);
            }
            assert_eq!(receiver.try_recv(), Ok(expected));
            assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        }
    }
}
