//! Standalone macOS practice. No shared profile, free-form path,
//! shell, general reader or writer command belongs to this role.
mod check;
mod consent;
mod launch;

use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use super_git_core::git::log::primary_page::sample::{Choice, Example, Selection, View};
use tauri::{
    utils::config::BackgroundThrottlingPolicy,
    webview::{NewWindowResponse, PermissionResponse},
    AppHandle, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

type Reply<T> = Result<T, &'static str>;
const DENY: &str = "unavailable";
const CANCEL: &str = "cancelled";
const CLOSED: u32 = u32::MAX;

// A switch revokes the old epoch before its cleanup can acquire the
// reader lock. The cursor inside the lock must independently identify
// the review that earned it, even when two examples have offset 100.
#[derive(Default, PartialEq)]
enum Permit {
    #[default]
    None,
    Review(u32),
    More(u32, usize),
}

impl Permit {
    fn consume(&mut self, expected: Self) -> Reply<()> {
        if std::mem::take(self) == expected {
            Ok(())
        } else {
            Err(DENY)
        }
    }
}

struct Reader {
    permit: Permit,
    sample: Example,
    check: Option<check::Check>,
}

impl Reader {
    fn clear(&mut self) {
        self.permit = Permit::None;
        self.sample.clear();
    }
}

struct Session {
    started: AtomicBool,
    generation: Arc<AtomicU32>,
    reader: Mutex<Option<Reader>>,
    hidden: bool,
}

impl Session {
    fn authorized(&self, window: &WebviewWindow) -> Reply<()> {
        if window.label() != "primary" || !self.started.load(Ordering::Acquire) {
            return Err(DENY);
        }
        Ok(())
    }

    fn advance(&self, value: u32) -> Reply<()> {
        if value == CLOSED || value == 0 {
            return Err(DENY);
        }
        self.generation
            .compare_exchange(value - 1, value, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| CANCEL)
    }

    // Clear can arrive before the request it cancels. Retire both
    // generations immediately so a late picker can never reach AppKit.
    fn cancel_through(&self, value: u32) -> Reply<()> {
        if value == CLOSED || value == 0 {
            return Err(DENY);
        }
        let previous = self.generation.fetch_max(value, Ordering::AcqRel);
        if value > previous {
            Ok(())
        } else {
            Err(CANCEL)
        }
    }

    fn live(&self, value: u32) -> Reply<()> {
        if value == CLOSED || value == 0 || value != self.generation.load(Ordering::Acquire) {
            return Err(CANCEL);
        }
        Ok(())
    }

    fn retire(&self) {
        self.generation.store(CLOSED, Ordering::Release);
        // Never drop a TempDir while its reader is checking a page.
        self.reader.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

// One bounded native read at a time. A clear/switch invalidates publication
// before it waits for the old read. Never hold the mutex across AppKit.
async fn work<T: Send + 'static>(
    session: &Arc<Session>,
    generation: u32,
    operation: impl FnOnce(&mut Reader) -> Reply<T> + Send + 'static,
) -> Reply<T> {
    session.live(generation)?;
    let owner = Arc::clone(session);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut guard = owner.reader.lock().map_err(|_| DENY)?;
        owner.live(generation)?;
        let reader = guard.as_mut().ok_or(DENY)?;
        if !owner.hidden {
            eprintln!("SG_PARTIAL_BUSY");
        }
        let result = operation(reader);
        if !owner.hidden {
            eprintln!("SG_PARTIAL_IDLE");
        }
        if result.is_err() || owner.live(generation).is_err() {
            reader.clear();
        }
        result
    })
    .await
    .map_err(|_| DENY)?;
    session.live(generation)?;
    result
}

#[derive(Serialize)]
struct Response {
    generation: u32,
    #[serde(flatten)]
    view: View,
}

#[tauri::command]
fn start(window: WebviewWindow, session: State<'_, Arc<Session>>) -> Reply<serde_json::Value> {
    if window.label() != "primary" || session.started.swap(true, Ordering::AcqRel) {
        return Err(DENY);
    }
    Ok(serde_json::json!({"check":session.hidden}))
}

enum Read {
    Reviewed(Selection),
    Next(usize),
}

async fn publish(session: &Arc<Session>, generation: u32, read: Read) -> Reply<Response> {
    work(session, generation, move |reader| {
        let view = match read {
            Read::Reviewed(selection) => {
                reader.permit.consume(Permit::Review(generation))?;
                reader.sample.open_selected(selection)
            }
            Read::Next(offset) => {
                reader.permit.consume(Permit::More(generation, offset))?;
                reader.sample.continue_at(offset)
            }
        }
        .map_err(|_| DENY)?;
        if reader
            .check
            .as_mut()
            .is_some_and(|c| !c.record(generation, &view))
        {
            return Err(DENY);
        }
        if let Some(offset) = view.next {
            reader.permit = Permit::More(generation, offset);
        }
        Ok(Response { generation, view })
    })
    .await
}

// Do not let an unknown field silently turn the old choice command
// into a picker request. No path, folder ID or decision is accepted.
fn picker_generation(body: &tauri::ipc::InvokeBody) -> Reply<u32> {
    let tauri::ipc::InvokeBody::Json(serde_json::Value::Object(args)) = body else {
        return Err(DENY);
    };
    if args.len() != 1 {
        return Err(DENY);
    }
    let value = args
        .get("generation")
        .and_then(|v| v.as_u64())
        .ok_or(DENY)?;
    u32::try_from(value).map_err(|_| DENY)
}

#[tauri::command]
async fn choose_folder(
    window: WebviewWindow,
    session: State<'_, Arc<Session>>,
    request: tauri::ipc::Request<'_>,
) -> Reply<Response> {
    session.authorized(&window)?;
    let generation = picker_generation(request.body())?;
    session.advance(generation)?;
    let (menu, scripted) = work(&session, generation, move |reader| {
        let menu = reader.sample.folders();
        reader.permit = Permit::Review(generation);
        let step = reader
            .check
            .as_mut()
            .map(|c| c.step(generation).ok_or(DENY))
            .transpose()?;
        Ok((menu, step))
    })
    .await?;
    // Only a check process owns the fixed sequence. Native code also
    // requires an invisible window and prohibited activation for the probe.
    if session.hidden != scripted.is_some() {
        return Err(DENY);
    }
    let result = consent::choose(
        window,
        generation,
        session.generation.clone(),
        menu,
        scripted,
    )
    .await;
    match result {
        Ok(selection) => publish(&session, generation, Read::Reviewed(selection)).await,
        Err(reason) => {
            work(&session, generation, |reader| {
                reader.clear();
                Ok(())
            })
            .await?;
            Err(reason)
        }
    }
}

#[tauri::command]
async fn next_page(
    window: WebviewWindow,
    session: State<'_, Arc<Session>>,
    generation: u32,
    offset: usize,
) -> Reply<Response> {
    session.authorized(&window)?;
    publish(&session, generation, Read::Next(offset)).await
}

#[tauri::command]
async fn clear_example(
    window: WebviewWindow,
    session: State<'_, Arc<Session>>,
    generation: u32,
) -> Reply<()> {
    session.authorized(&window)?;
    session.cancel_through(generation)?;
    work(&session, generation, |reader| {
        reader.clear();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn report(
    app: AppHandle,
    window: WebviewWindow,
    session: State<'_, Arc<Session>>,
    ok: bool,
) -> Reply<()> {
    session.authorized(&window)?;
    if !session.hidden {
        return Err(DENY);
    }
    let passed = ok
        && work(&session, 5, |reader| {
            reader
                .check
                .as_ref()
                .ok_or(DENY)?
                .report(5)
                .map_err(|_| DENY)
        })
        .await
        .is_ok();
    session.retire();
    app.exit(if passed { 0 } else { 1 });
    Ok(())
}

fn run() -> Result<(), ()> {
    let hidden = launch::start().map_err(|_| ())?;
    let sample = Example::fresh().map_err(|_| ())?;
    let session = Arc::new(Session {
        started: AtomicBool::new(false),
        generation: Arc::new(AtomicU32::new(0)),
        reader: Mutex::new(Some(Reader {
            sample,
            permit: Permit::None,
            check: hidden.then(check::Check::default),
        })),
        hidden,
    });
    launch::ready(hidden).map_err(|_| ())?;
    let mut app = tauri::Builder::default()
        .manage(session.clone())
        .invoke_handler(tauri::generate_handler![
            start,
            choose_folder,
            next_page,
            clear_example,
            report
        ])
        .setup(move |app| {
            let mut window =
                WebviewWindowBuilder::new(app, "primary", WebviewUrl::App("index.html".into()))
                    .title("Super Git · Partial Family Practice · Read only")
                    .inner_size(1060., 720.)
                    .min_inner_size(800., 520.)
                    .incognito(true)
                    .devtools(false)
                    .general_autofill_enabled(false)
                    .on_navigation(|url| {
                        matches!(
                            url.as_str(),
                            "tauri://localhost/" | "tauri://localhost/index.html"
                        )
                    })
                    .on_download(|_, _| false)
                    .on_new_window(|_, _| NewWindowResponse::Deny)
                    .on_permission_request(|_, _| PermissionResponse::Deny);
            if hidden {
                window = window
                    .decorations(false)
                    .visible(false)
                    .focused(false)
                    .focusable(false)
                    .background_throttling(BackgroundThrottlingPolicy::Disabled);
            }
            window.build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|_| ())?;
    if hidden {
        app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
    }
    app.run(move |_, event| match event {
        tauri::RunEvent::WindowEvent {
            event: tauri::WindowEvent::Destroyed,
            ..
        }
        | tauri::RunEvent::Exit => session.retire(),
        _ => {}
    });
    Ok(())
}

fn main() {
    if run().is_err() {
        eprintln!("Cannot verify the disposable family. Launch a fresh example.");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_cannot_name_or_approve_a_folder() {
        use tauri::ipc::InvokeBody;
        let valid = serde_json::json!({"generation":1});
        assert_eq!(picker_generation(&InvokeBody::Json(valid.clone())), Ok(1));
        for name in [
            "choice", "path", "folder", "url", "approve", "head", "scope",
        ] {
            let mut body = valid.clone();
            body[name] = serde_json::json!("linked");
            assert_eq!(picker_generation(&InvokeBody::Json(body)), Err(DENY));
        }
        assert!(picker_generation(&InvokeBody::Raw(vec![1])).is_err());
    }

    #[test]
    fn a_late_choice_cannot_undo_a_clear() {
        let session = Session {
            started: AtomicBool::new(true),
            generation: Arc::new(AtomicU32::new(0)),
            reader: Mutex::new(None),
            hidden: true,
        };
        session.cancel_through(2).unwrap();
        assert!(session.advance(1).is_err());
        session.advance(3).unwrap();
        assert!(session.cancel_through(2).is_err());
        assert!(session.live(3).is_ok());
        session.retire();
        assert!(session.cancel_through(4).is_err());
    }

    #[test]
    fn a_switch_revokes_old_pages_even_when_cleanup_has_not_won_the_lock() {
        let session = Session {
            started: AtomicBool::new(true),
            generation: Arc::new(AtomicU32::new(2)),
            reader: Mutex::new(None),
            hidden: true,
        };
        let mut permit = Permit::More(2, 100);
        session.advance(3).unwrap();
        assert!(session.live(2).is_err());
        session.live(3).unwrap();
        assert!(permit.consume(Permit::More(3, 100)).is_err());
        assert!(permit.consume(Permit::More(2, 100)).is_err());
        assert!(session.advance(3).is_err());
        session.retire();
        assert!(session.advance(4).is_err());
    }

    #[test]
    fn no_offset_can_consume_pending_consent_or_a_different_page() {
        assert!(Permit::Review(1).consume(Permit::More(1, 100)).is_err());
        assert!(Permit::More(1, 100).consume(Permit::Review(1)).is_err());
        assert!(Permit::More(1, 100).consume(Permit::More(1, 200)).is_err());
        let mut permit = Permit::More(2, 100);
        permit.consume(Permit::More(2, 100)).unwrap();
        assert!(permit.consume(Permit::More(2, 100)).is_err());
    }
}
