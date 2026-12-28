//! The trusted launcher supplies one exact checkout or the isolated practice
//! root. Nothing in the local webview can change that grant.
mod navigation;
mod reader;
mod session;
mod worker;

use navigation::{Action, Reply};
use reader::Repository;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    io::{self, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{
    utils::config::BackgroundThrottlingPolicy,
    webview::{NewWindowResponse, PermissionResponse},
    AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use worker::Source;

const DENIED: &str = "This request is unavailable.";
const START: &str = "Use Practice or launch with --folder and an exact standalone checkout.";

struct Host {
    source: Source,
    repos: Vec<Repository>,
    display: Vec<Repository>,
    views: [Arc<session::View>; 2],
    check: bool,
    reports: Mutex<[Option<Value>; 2]>,
    opening: AtomicBool,
}
fn index(label: &str) -> Result<usize, String> {
    match label {
        "primary" => Ok(0),
        "secondary" => Ok(1),
        _ => Err(DENIED.into()),
    }
}

#[derive(Serialize)]
struct AppInfo {
    key: String,
    repos: Vec<Repository>,
    check: bool,
    secondary: bool,
    practice: bool,
}

#[tauri::command]
fn catalog(window: WebviewWindow, host: State<'_, Host>) -> Result<AppInfo, String> {
    let i = index(window.label())?;
    let key = host.views[i].begin()?;
    Ok(AppInfo {
        key,
        repos: host.display.clone(),
        check: host.check,
        secondary: i == 1,
        practice: host.source.practice(),
    })
}

#[tauri::command]
async fn history(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    action: Action,
) -> Result<Reply, String> {
    let view = host.views[index(window.label())?].clone();
    let task = view.schedule(&session, generation, &action, &host.repos)?;
    let source = host.source.clone();
    let repo = host.repos[task.repo()].clone();
    let display = host.display[task.repo()].identity.clone();
    tauri::async_runtime::spawn_blocking(move || task.run(&view, &source, &repo, &display))
        .await
        .map_err(|_| DENIED)?
}

#[tauri::command]
fn cancel(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
) -> Result<(), String> {
    host.views[index(window.label())?].cancel(&session, generation)
}

fn internal_url(url: &tauri::Url) -> bool {
    #[cfg(target_os = "windows")]
    let origin = "http://tauri.localhost/";
    #[cfg(not(target_os = "windows"))]
    let origin = "tauri://localhost/";
    matches!(url.as_str().strip_prefix(origin), Some("" | "index.html"))
}

fn create_view(app: &AppHandle, secondary: bool) -> tauri::Result<()> {
    let host = app.state::<Host>();
    let label = if secondary { "secondary" } else { "primary" };
    let title = if host.source.practice() {
        "Super Git · Practice · Read Only"
    } else {
        "Super Git · Log · Read Only"
    };
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(1280., 800.)
        .min_inner_size(840., 520.)
        .incognito(true)
        .general_autofill_enabled(false)
        .devtools(false)
        .on_navigation(internal_url)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_permission_request(|_, _| PermissionResponse::Deny)
        .initialization_script(include_str!("bridge.js"));
    if host.check {
        builder = builder
            .decorations(false)
            .visible(false)
            .focused(false)
            .focusable(false)
            .background_throttling(BackgroundThrottlingPolicy::Disabled);
    }
    let window = builder.build()?;
    let view = host.views[usize::from(secondary)].clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            view.close();
        }
    });
    Ok(())
}

// Creating another WebView2 synchronously inside a message handler can deadlock.
#[tauri::command]
async fn second(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    let host = app.state::<Host>();
    if window.label() != "primary" || host.opening.swap(true, Ordering::AcqRel) {
        return Err(DENIED.into());
    }
    let result = if let Some(other) = app.get_webview_window("secondary") {
        if host.check {
            Ok(())
        } else {
            other.set_focus()
        }
    } else {
        create_view(&app, true)
    };
    host.opening.store(false, Ordering::Release);
    result.map_err(|_| "Could not open another log window.".into())
}

// Only the hidden practice check can emit evidence. Never log user data.
#[tauri::command]
fn report(
    app: AppHandle,
    window: WebviewWindow,
    host: State<'_, Host>,
    data: String,
) -> Result<(), String> {
    if !host.check || data.len() > 64 * 1024 {
        return Err(DENIED.into());
    }
    let mut reports = host.reports.lock().map_err(|_| DENIED)?;
    let slot = &mut reports[index(window.label())?];
    let value: Value = serde_json::from_str(&data).map_err(|_| DENIED)?;
    let ok = value["ok"].as_bool().ok_or(DENIED)?;
    if slot.is_some() {
        return Err(DENIED.into());
    }
    *slot = Some(value);
    if !ok || reports.iter().all(Option::is_some) {
        println!(
            "{}",
            json!({"ok":ok,"primary":reports[0],"secondary":reports[1]})
        );
        io::stdout().flush().map_err(|_| DENIED)?;
        app.exit(if ok { 0 } else { 1 });
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Probe {
    Catalog,
    Read {
        identity: String,
        request: reader::ReadRequest,
    },
}
fn probe(source: &Source) -> Result<Value, String> {
    let mut data = Vec::new();
    io::stdin()
        .take(65537)
        .read_to_end(&mut data)
        .map_err(|_| DENIED)?;
    if data.len() > 65536 {
        return Err(DENIED.into());
    }
    let token = AtomicBool::new(false);
    match serde_json::from_slice(&data).map_err(|_| DENIED)? {
        Probe::Catalog => Ok(json!(worker::catalog(source, &token)?)),
        Probe::Read { identity, request } => {
            Ok(json!(worker::read(source, &identity, request, &token)?))
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1).peekable();
    if args.next_if(|s| s == "--worker").is_some() {
        return if args.next().is_none() {
            worker::serve()
        } else {
            Err(DENIED.into())
        };
    }
    let check = args.next_if(|s| s == "--check").is_some();
    let test = !check && args.next_if(|s| s == "--probe").is_some();
    let source = match (
        args.next().as_deref().and_then(|s| s.to_str()),
        args.next(),
        args.next(),
    ) {
        (Some("--practice"), Some(path), None) => Source::Practice(path.into()),
        (Some("--folder"), Some(path), None) if !check => Source::Folder(path.into()),
        _ => return Err(START.into()),
    };
    if test {
        match probe(&source) {
            Ok(data) => println!("{}", json!({"ok":true,"data":data})),
            Err(error) => {
                println!("{}", json!({"ok":false,"error":error}));
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    let repos = worker::catalog(&source, &AtomicBool::new(false))?;
    let mut display = repos.clone();
    for repo in &mut display {
        repo.identity = uuid::Uuid::new_v4().to_string();
    }
    if check {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(120));
            eprintln!("The hidden window check timed out.");
            std::process::exit(1);
        });
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(!check);
    let app = builder
        .manage(Host {
            source,
            repos,
            display,
            views: Default::default(),
            check,
            reports: Default::default(),
            opening: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            catalog, history, cancel, report, second
        ])
        .setup(|app| {
            create_view(app.handle(), false)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|_| "Could not initialize the local log window.")?;
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        if check {
            app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
        }
        app
    };
    app.run(|_, _| {});
    Ok(())
}

fn main() {
    if let Err(reason) = run() {
        eprintln!("{reason}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_entrypoint_only() {
        #[cfg(target_os = "windows")]
        let origin = "http://tauri.localhost/";
        #[cfg(not(target_os = "windows"))]
        let origin = "tauri://localhost/";
        for suffix in ["", "index.html"] {
            assert!(internal_url(
                &tauri::Url::parse(&format!("{origin}{suffix}")).unwrap()
            ));
        }
        for url in [
            "file:///tmp/index.html",
            "https://example.invalid",
            "tauri://localhost.evil.invalid/",
            "http://tauri.localhost/index.html?x=1",
            "tauri://localhost/index.html#fragment",
            "http://tauri.localhost/other.html",
        ] {
            assert!(!internal_url(&tauri::Url::parse(url).unwrap()));
        }
        assert!(index("extra").is_err());
    }
}
