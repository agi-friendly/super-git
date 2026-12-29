//! Standalone macOS practice. No shared profile, picker, path argument,
//! shell, general reader or writer command belongs to this role.
mod check;
mod consent;
mod launch;

use serde::Serialize;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use super_git_core::git::log::primary_page::sample::{Choice, Example, View};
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
    fn consume(&mut self, generation: u32, read: &Read) -> Reply<()> {
        let expected = match read {
            Read::Reviewed => Self::Review(generation),
            Read::Next(offset) => Self::More(generation, *offset),
        };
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
    Reviewed,
    Next(usize),
}

async fn publish(session: &Arc<Session>, generation: u32, read: Read) -> Reply<Response> {
    work(session, generation, move |reader| {
        reader.permit.consume(generation, &read)?;
        let view = match read {
            Read::Reviewed => reader.sample.open_reviewed(),
            Read::Next(offset) => reader.sample.continue_at(offset),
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

#[tauri::command]
async fn select_example(
    window: WebviewWindow,
    session: State<'_, Arc<Session>>,
    choice: Choice,
    generation: u32,
) -> Reply<Response> {
    session.authorized(&window)?;
    session.advance(generation)?;
    let (head, scripted) = work(&session, generation, move |reader| {
        reader.permit = Permit::None;
        let head = reader.sample.prepare(choice).map_err(|_| DENY)?;
        reader.permit = Permit::Review(generation);
        let decision = reader
            .check
            .as_mut()
            .map(|c| c.decision(generation, choice).ok_or(DENY))
            .transpose()?;
        Ok((head, decision))
    })
    .await?;
    let approved = match (session.hidden, scripted) {
        (true, Some(value)) => value,
        (false, None) => {
            consent::confirm(
                window,
                choice == Choice::Linked,
                generation,
                session.generation.clone(),
                &head,
            )
            .await
        }
        _ => return Err(DENY),
    };
    if !approved {
        work(&session, generation, |reader| {
            reader.clear();
            Ok(())
        })
        .await?;
        return Err(CANCEL);
    }
    publish(&session, generation, Read::Reviewed).await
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
    session.advance(generation)?;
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
            select_example,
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
        assert!(permit.consume(3, &Read::Next(100)).is_err());
        assert!(permit.consume(2, &Read::Next(100)).is_err());
        assert!(session.advance(3).is_err());
        session.retire();
        assert!(session.advance(4).is_err());
    }

    #[test]
    fn no_offset_can_consume_pending_consent_or_a_different_page() {
        assert!(Permit::Review(1).consume(1, &Read::Next(100)).is_err());
        assert!(Permit::More(1, 100).consume(1, &Read::Reviewed).is_err());
        assert!(Permit::More(1, 100).consume(1, &Read::Next(200)).is_err());
        let mut permit = Permit::More(2, 100);
        permit.consume(2, &Read::Next(100)).unwrap();
        assert!(permit.consume(2, &Read::Next(100)).is_err());
    }
}
