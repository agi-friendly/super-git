//! The folder and read scope must be chosen in the same native window.
//! Hidden checks retain their separate scripted launcher protocol.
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

// Keep the address only for comparison. The per-window serial also rules
// out address reuse between the two sheets. Never reconstruct a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    address: usize,
    serial: u64,
}

fn primary(window: &WebviewWindow) -> Option<(*mut c_void, Owner)> {
    if window.label() != "primary" {
        return None;
    }
    let handle = window.ns_window().ok()?;
    if handle.is_null() || window.get_webview_window("primary")?.ns_window().ok()? != handle {
        return None;
    }
    // SAFETY: Resolve the current, live primary window on AppKit's thread.
    let serial = unsafe { sg_main_owner(handle) };
    (serial != 0).then_some((
        handle,
        Owner {
            address: handle as usize,
            serial,
        },
    ))
}

pub(super) struct Pick {
    pub(super) path: PathBuf,
    owner: Owner,
    once: bool,
    cancel: Arc<AtomicBool>,
    used: AtomicBool,
}

impl Pick {
    fn same_request(&self, cancel: &Arc<AtomicBool>) -> bool {
        Arc::ptr_eq(cancel, &self.cancel) && !cancel.load(Ordering::Acquire)
    }

    // An additional freshness check for the caller, never an approval.
    pub(super) fn is_current(
        &self,
        window: Option<&WebviewWindow>,
        cancel: &Arc<AtomicBool>,
    ) -> bool {
        let Some(window) = window else { return false };
        if !self.same_request(cancel) {
            return false;
        }
        let expected = self.owner;
        let owner = window.clone();
        let current = move || primary(&owner).is_some_and(|(_, id)| id == expected);
        // SAFETY: Darwin thread query; never block the main event loop.
        if unsafe { pthread_main_np() } != 0 {
            return current() && self.same_request(cancel);
        }
        let (sender, receiver) = mpsc::sync_channel(1);
        window
            .run_on_main_thread(move || {
                let _ = sender.try_send(current());
            })
            .is_ok()
            && receiver
                .recv_timeout(Duration::from_secs(2))
                .unwrap_or(false)
            && self.same_request(cancel)
    }
}

type ResultBytes = Result<Option<(Owner, Vec<u8>)>, String>;

struct Answer {
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
    sender: mpsc::SyncSender<ResultBytes>,
}

impl Answer {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline
    }

    fn complete(self, owner: Owner, current: Option<Owner>, status: i32, bytes: Option<&[u8]>) {
        let value = if self.stopped() || status == 0 {
            Ok(None)
        } else if status != 1 || current != Some(owner) {
            Err(FAILED.into())
        } else {
            bytes
                .map(|bytes| Some((owner, bytes.to_vec())))
                .ok_or_else(|| FAILED.to_owned())
        };
        let _ = self.sender.try_send(value);
    }
}

struct Sheet {
    window: WebviewWindow,
    owner: Owner,
    answer: Answer,
}

unsafe extern "C" fn stopped(context: *const c_void) -> bool {
    // SAFETY: The native sheet checks before consuming the sole context.
    unsafe { &*context.cast::<Sheet>() }.answer.stopped()
}

unsafe extern "C" fn finish(context: *mut c_void, status: i32, bytes: *const u8, len: usize) {
    // SAFETY: Exactly one terminal callback consumes the context. Native
    // path bytes, when present, live until this synchronous callback returns.
    let sheet = unsafe { Box::from_raw(context.cast::<Sheet>()) };
    let value: Option<&[u8]> = if len == 0 && bytes.is_null() {
        Some(&[])
    } else if (1..1024).contains(&len) && !bytes.is_null() {
        Some(unsafe { std::slice::from_raw_parts(bytes, len) })
    } else {
        None
    };
    // A cancellation may arrive after the native owner has been torn down.
    let current = if status == 1 && !sheet.answer.stopped() {
        primary(&sheet.window).map(|(_, owner)| owner)
    } else {
        None
    };
    sheet.answer.complete(sheet.owner, current, status, value);
}

extern "C" {
    fn pthread_main_np() -> i32;
    fn sg_main_owner(owner: *mut c_void) -> u64;
    fn sg_main_pick(
        owner: *mut c_void,
        once: bool,
        context: *mut c_void,
        stopped: unsafe extern "C" fn(*const c_void) -> bool,
        finish: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
    );
    fn sg_main_confirm(
        owner: *mut c_void,
        once: bool,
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
    Confirm(Owner, String, String),
}

fn ask(
    window: Option<&WebviewWindow>,
    cancel: Arc<AtomicBool>,
    once: bool,
    prompt: Prompt,
) -> ResultBytes {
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
    let source = window.clone();
    window
        .run_on_main_thread(move || {
            let Some((handle, owner)) = primary(&source) else {
                return;
            };
            if answer.stopped()
                || matches!(&prompt, Prompt::Confirm(expected, ..) if *expected != owner)
            {
                return;
            }
            let sheet = Box::new(Sheet {
                window: source,
                owner,
                answer,
            });
            // SAFETY: Native window resolved on UI thread; the sheet copies strings
            // synchronously and owns its terminal callback context.
            unsafe {
                let context = Box::into_raw(sheet).cast();
                match prompt {
                    Prompt::Pick => sg_main_pick(handle, once, context, stopped, finish),
                    Prompt::Confirm(_, chosen, exact) => sg_main_confirm(
                        handle,
                        once,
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
    once: bool,
) -> Result<Option<Pick>, String> {
    let Some((owner, bytes)) = ask(window, cancel.clone(), once, Prompt::Pick)? else {
        return Ok(None);
    };
    let path = PathBuf::from(String::from_utf8(bytes).map_err(|_| FAILED)?);
    if !crate::workspace::valid_main_path(&path) {
        return Err(FAILED.into());
    }
    Ok(Some(Pick {
        path,
        owner,
        once,
        cancel,
        used: AtomicBool::new(false),
    }))
}

pub(super) fn confirm(
    window: Option<&WebviewWindow>,
    pick: &Pick,
    exact: &Path,
    cancel: Arc<AtomicBool>,
) -> Result<bool, String> {
    if pick.used.swap(true, Ordering::AcqRel)
        || !pick.same_request(&cancel)
        || !crate::workspace::valid_main_path(&pick.path)
        || !crate::workspace::valid_main_path(exact)
    {
        return Err(FAILED.into());
    }
    let prompt = Prompt::Confirm(
        pick.owner,
        pick.path.to_str().ok_or(FAILED)?.to_owned(),
        exact.to_str().ok_or(FAILED)?.to_owned(),
    );
    match ask(window, cancel, pick.once, prompt)? {
        None => Ok(false),
        Some((owner, bytes)) if owner == pick.owner && bytes.is_empty() => Ok(true),
        _ => Err(FAILED.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: Owner = Owner {
        address: 41,
        serial: 7,
    };

    #[test]
    fn missing_owner_never_prompts_or_returns_authority() {
        for once in [true, false] {
            let cancel = Arc::new(AtomicBool::new(false));
            assert!(choose(None, cancel.clone(), once).is_err());
            let pick = Pick {
                path: PathBuf::from("/example"),
                owner: OWNER,
                once,
                cancel: cancel.clone(),
                used: AtomicBool::new(false),
            };
            assert!(!pick.is_current(None, &cancel));
            assert!(!pick.same_request(&Arc::new(AtomicBool::new(false))));
            assert!(confirm(None, &pick, &pick.path, cancel.clone()).is_err());
            assert!(pick.used.load(Ordering::Acquire));
            assert!(confirm(None, &pick, &pick.path, cancel).is_err());
        }
    }

    #[test]
    fn terminal_callback_refuses_cancel_timeout_and_invalid_status() {
        for (cancelled, expired, status, current, expected) in [
            (false, false, 1, Some(OWNER), Ok(Some((OWNER, Vec::new())))),
            (true, false, 1, Some(OWNER), Ok(None)),
            (false, true, 1, Some(OWNER), Ok(None)),
            (false, false, 0, Some(OWNER), Ok(None)),
            (false, false, -1, Some(OWNER), Err(FAILED.to_owned())),
            (false, false, 1, None, Err(FAILED.to_owned())),
            (
                false,
                false,
                1,
                Some(Owner { serial: 8, ..OWNER }),
                Err(FAILED.to_owned()),
            ),
            (
                false,
                false,
                1,
                Some(Owner {
                    address: 42,
                    ..OWNER
                }),
                Err(FAILED.to_owned()),
            ),
        ] {
            let (sender, receiver) = mpsc::sync_channel(1);
            let now = Instant::now();
            let answer = Answer {
                cancelled: Arc::new(AtomicBool::new(cancelled)),
                deadline: if expired {
                    now
                } else {
                    now + Duration::from_secs(10)
                },
                sender,
            };
            answer.complete(OWNER, current, status, Some(&[]));
            assert_eq!(receiver.try_recv(), Ok(expected));
            assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        }
    }
}
