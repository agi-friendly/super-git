//! The trusted launcher owns profile and folder selection. A webview can
//! request native review, but cannot supply a checkout path or authorize Git writes.
mod changes;
mod combined;
mod discovery;
#[cfg(target_os = "macos")]
mod fetch;
mod inspection;
mod links;
mod navigation;
mod organizer;
mod overview;
#[cfg(target_os = "macos")]
mod patch_export;
mod preview;
mod reader;
mod research;
mod revision;
mod session;
mod signals;
mod tracking;
mod worker;
mod workspace;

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
#[cfg(not(all(target_os = "macos", feature = "fetch-practice")))]
const START: &str = "Use Practice or launch with --folder and an exact standalone checkout.";

struct Host {
    source: Option<Source>,
    organizer: Option<Arc<organizer::Organizer>>,
    repos: Vec<Repository>,
    display: Vec<Repository>,
    views: [Arc<session::View>; 2],
    check: bool,
    reports: Mutex<[Option<Value>; 2]>,
    opening: AtomicBool,
    #[cfg(target_os = "macos")]
    fetch: Arc<fetch::Service>,
}
impl Host {
    fn practice(&self) -> bool {
        self.source.as_ref().is_some_and(Source::practice)
            || self.organizer.as_ref().is_some_and(|o| o.practice())
    }
    fn manager(
        &self,
        window: &WebviewWindow,
        key: &str,
    ) -> Result<Arc<organizer::Organizer>, String> {
        if window.label() != "primary" {
            return Err(DENIED.into());
        }
        self.views[0].authorize(key)?;
        self.organizer.clone().ok_or_else(|| DENIED.into())
    }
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
    workspace: Option<workspace::Snapshot>,
    scan_available: bool,
    direct_finder: bool,
    sample_changes: bool,
    workspace_changes: bool,
    native_signals: bool,
    patch_export: bool,
    fetch_review: bool,
    fetch_example: bool,
}

#[tauri::command]
fn catalog(window: WebviewWindow, host: State<'_, Host>) -> Result<AppInfo, String> {
    let i = index(window.label())?;
    #[cfg(target_os = "macos")]
    if i == 0 {
        host.fetch.revoke();
    }
    let key = host.views[i].begin()?;
    if i == 0 {
        if let Some(o) = &host.organizer {
            o.reset()?;
        }
    }
    let workspace = host.organizer.as_ref().map(|o| o.snapshot()).transpose()?;
    let repos = match &workspace {
        Some(state) => organizer::Organizer::tabs(state),
        None => host.display.clone(),
    };
    // The new native dialogs are being exercised only with Manager Practice.
    // A standalone Practice log or secondary window has no organizer grant.
    let lab = cfg!(all(target_os = "macos", feature = "fetch-practice"));
    let example = !lab && i == 0 && host.organizer.as_ref().is_some_and(|m| m.practice());
    Ok(AppInfo {
        workspace: if i == 0 { workspace } else { None },
        scan_available: !lab && cfg!(target_os = "macos"),
        fetch_review: cfg!(target_os = "macos") && !example && i == 0 && host.organizer.is_some(),
        fetch_example: lab && i == 0,
        direct_finder: example && cfg!(windows),
        native_signals: !lab && i == 0 && host.organizer.is_some() && cfg!(target_os = "macos"),
        patch_export: example && cfg!(target_os = "macos"),
        workspace_changes: i == 0
            && host.organizer.as_ref().is_some_and(|m| !m.practice())
            && cfg!(target_os = "macos")
            && env::var_os("SG_CHANGES_HOME").is_some()
            && matches!(
                (host.check, env::var("SG_CHANGES_MODE").as_deref()),
                (true, Ok("fixture")) | (false, Ok("native"))
            ),
        sample_changes: example && cfg!(target_os = "macos"),
        key,
        repos,
        check: host.check,
        secondary: i == 1,
        practice: host.practice(),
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
    let i = index(window.label())?;
    let view = host.views[i].clone();
    let (task, source, repo, display) = if let Some(organizer) = &host.organizer {
        let layout = organizer.snapshot()?;
        let tabs = organizer::Organizer::tabs(&layout);
        let saved = if let Action::Open { repo, scope } = &action {
            layout
                .entries
                .iter()
                .find(|entry| entry.id == *repo)
                .and_then(|entry| {
                    entry
                        .reading
                        .iter()
                        .chain(entry.other_scopes.iter())
                        .find(|r| &r.scope == scope)
                })
                .map(|saved| (*repo, saved.clone()))
        } else {
            None
        };
        let task = view.schedule_read(&session, generation, &action, &tabs, saved)?;
        let id = task.repo();
        if !layout.tabs.contains(&id) || (i == 0 && layout.viewing != Some(id)) {
            return Err(DENIED.into());
        }
        let grant = organizer.grant(id)?;
        (task, grant.source, grant.repo, grant.display)
    } else {
        let task = view.schedule_read(&session, generation, &action, &host.repos, None)?;
        let repo = host.repos.get(task.repo()).ok_or(DENIED)?.clone();
        let display = host
            .display
            .get(task.repo())
            .ok_or(DENIED)?
            .identity
            .clone();
        (task, host.source.clone().ok_or(DENIED)?, repo, display)
    };
    let manager = host.organizer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let reply = task.run(&view, &source, &repo, &display)?;
        if let Some(manager) = manager {
            manager.current(repo.id, &repo.identity, i == 0)?;
        }
        view.authorize(&session)?;
        Ok(reply)
    })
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

#[tauri::command]
async fn organize(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    revision: u64,
    generation: u64,
    request: organizer::Request,
) -> Result<organizer::Response, String> {
    #[cfg(all(target_os = "macos", feature = "fetch-practice"))]
    if !matches!(
        &request,
        organizer::Request::Layout { .. } | organizer::Request::Verify {}
    ) {
        return Err(DENIED.into());
    }
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        manager.handle(
            &view,
            &session,
            revision,
            generation,
            request,
            #[cfg(windows)]
            Some(&window),
        )
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
fn dismiss(
    generation: u64,
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
) -> Result<(), String> {
    host.manager(&window, &session)?
        .cancel(&host.views[0], &session, generation)
}

#[tauri::command]
async fn remember(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    ticket: String,
    row: usize,
    first: usize,
    pixel: f64,
) -> Result<workspace::Reading, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        manager.remember(&view, &session, &ticket, row, first, pixel)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
async fn save_columns(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    layout: Option<workspace::ColumnLayout>,
) -> Result<Option<workspace::ColumnLayout>, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || manager.save_columns(&view, &session, layout))
        .await
        .map_err(|_| DENIED)?
}

#[tauri::command]
async fn draft(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    request: workspace::DraftRequest,
) -> Result<workspace::DraftView, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || manager.draft(&view, &session, request))
        .await
        .map_err(|_| DENIED)?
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
    let title = if cfg!(all(target_os = "macos", feature = "fetch-practice")) {
        "Super Git · Fetch Practice · Isolated examples"
    } else if host.practice() {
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
    let manager = host.organizer.clone();
    #[cfg(target_os = "macos")]
    let fetch = host.fetch.clone();
    window.on_window_event(move |event| {
        #[cfg(target_os = "macos")]
        if !secondary {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if fetch.busy() {
                    fetch.revoke();
                    api.prevent_close();
                }
            }
            if let tauri::WindowEvent::Destroyed = event {
                fetch.revoke();
            }
        }
        if let tauri::WindowEvent::Destroyed = event {
            view.close();
            if !secondary {
                if let Some(manager) = &manager {
                    let _ = manager.reset();
                }
            }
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
    if !ok || host.organizer.is_some() || reports.iter().all(Option::is_some) {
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
    if let Some(mode) =
        args.next_if(|s| s == "--worker" || s == "--family-observer" || s == "--worktree-reader")
    {
        return if args.next().is_none() {
            worker::serve(mode == "--family-observer", mode == "--worktree-reader")
        } else {
            Err(DENIED.into())
        };
    }
    #[cfg(target_os = "macos")]
    if args.next_if(|s| s == "--copy-appkit").is_some() {
        return match (args.next(), args.next(), args.next()) {
            (Some(source), Some(base), None) => {
                workspace::handoff::copy(source.as_ref(), base.as_ref())
            }
            _ => Err(DENIED.into()),
        };
    }
    #[cfg(target_os = "macos")]
    if args.next_if(|s| s == "--verify-copy").is_some() {
        let (Some(path), None) = (args.next(), args.next()) else {
            return Err(DENIED.into());
        };
        let dir = std::path::Path::new(&path);
        if !dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("local-copy-"))
        {
            return Err(DENIED.into());
        }
        // A setup-only request must validate the same locked bytes as a
        // normal launch, without granting the webview or starting Git.
        return organizer::Organizer::open(dir, false, false).map(drop);
    }
    let check = args.next_if(|s| s == "--check").is_some();
    let test = !check && args.next_if(|s| s == "--probe").is_some();
    let mode = args.next();
    let mode = mode.as_deref().and_then(|s| s.to_str());
    #[cfg(all(target_os = "macos", feature = "fetch-practice"))]
    let (service, trial_manager) = {
        if mode != Some("--fetch-practice") || test {
            return Err(DENIED.into());
        }
        let path = args.next().ok_or(DENIED)?;
        if args.next().is_some() {
            return Err(DENIED.into());
        }
        fetch::Service::open(std::path::Path::new(&path), check)?
    };
    #[cfg(all(target_os = "macos", feature = "fetch-practice"))]
    let (source, organizer) = (None::<Source>, Some(Arc::new(trial_manager)));
    #[cfg(not(all(target_os = "macos", feature = "fetch-practice")))]
    let (source, organizer) = match (mode, args.next(), args.next()) {
        (Some("--practice"), Some(path), None) => (Some(Source::Practice(path.into())), None),
        (Some("--folder"), Some(path), None) if !check => (Some(Source::Folder(path.into())), None),
        (Some(mode @ ("--organizer" | "--manager-practice")), Some(path), None)
            if !test && (!check || mode == "--manager-practice" || cfg!(target_os = "macos")) =>
        {
            let manager = organizer::Organizer::open(
                std::path::Path::new(&path),
                mode == "--manager-practice",
                check,
            )?;
            (None, Some(Arc::new(manager)))
        }
        _ => return Err(START.into()),
    };
    if test {
        match probe(source.as_ref().ok_or(DENIED)?) {
            Ok(data) => println!("{}", json!({"ok":true,"data":data})),
            Err(error) => {
                println!("{}", json!({"ok":false,"error":error}));
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    let repos = if let Some(source) = &source {
        worker::catalog(source, &AtomicBool::new(false))?
    } else {
        Vec::new()
    };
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
    #[cfg(all(target_os = "macos", not(feature = "fetch-practice")))]
    let service = fetch::Service::default();
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(!check);
    let app = builder
        .manage(Host {
            source,
            organizer,
            repos,
            display,
            views: Default::default(),
            check,
            reports: Default::default(),
            opening: AtomicBool::new(false),
            #[cfg(target_os = "macos")]
            fetch: Arc::new(service),
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(target_os = "macos")]
            fetch::fetch_review,
            catalog,
            history,
            cancel,
            report,
            second,
            organize,
            dismiss,
            remember,
            inspection::inspect_revision,
            #[cfg(target_os = "macos")]
            session::patch::committed_patch,
            inspection::cancel_panel,
            save_columns,
            draft,
            research::log_signals,
            research::track_family,
            research::overview_tab,
            research::combined_history,
            research::linked_work,
            research::stop_review,
            inspection::sample_preview,
            inspection::inspect_changes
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
    #[cfg(all(target_os = "macos", feature = "fetch-practice"))]
    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let host = app.state::<Host>();
            if host.fetch.busy() {
                host.fetch.revoke();
                api.prevent_exit();
            }
        }
    });
    #[cfg(not(all(target_os = "macos", feature = "fetch-practice")))]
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
