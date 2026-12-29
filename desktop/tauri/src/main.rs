//! The trusted launcher owns profile and folder selection. A webview can
//! request native review, but cannot supply a checkout path or authorize Git writes.
mod bookmarks;
mod changes;
mod combined;
mod discovery;
#[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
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
#[cfg(feature = "organizer-changes")]
mod sealed_changes;
mod session;
mod signals;
mod timing;
mod tracking;
mod worker;
mod workspace;
#[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
mod writer;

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

const BRANCH_TRIAL: bool = cfg!(all(target_os = "macos", feature = "manager-branches"));
const PRIMARY_LOGS: bool = cfg!(feature = "primary-logs");
const SEALED: bool = cfg!(feature = "organizer-changes");
const SELECTION_TRIAL: bool = cfg!(feature = "selected-files-lab");
const ISOLATED_LAB: bool = cfg!(any(
    feature = "primary-logs",
    feature = "organizer-changes",
    feature = "fetch-practice",
    feature = "workspace-write-lab"
));
// A separate profile protocol. Isolated trials cannot opt themselves in.
const STANDARD_ORGANIZER: bool = !ISOLATED_LAB && !BRANCH_TRIAL && !SELECTION_TRIAL;
const BOOKMARKS: bool = STANDARD_ORGANIZER;
const DENIED: &str = "This request is unavailable.";
#[cfg(not(any(
    feature = "organizer-changes",
    all(target_os = "macos", feature = "fetch-practice")
)))]
const START: &str = "Use Practice or launch with --folder and an exact standalone checkout.";

struct Host {
    source: Option<Source>,
    organizer: Option<Arc<organizer::Organizer>>,
    repos: Vec<Repository>,
    display: Vec<Repository>,
    views: [Arc<session::View>; 2],
    check: bool,
    selected_example: bool,
    sealed_restart: bool,
    reports: Mutex<[Option<Value>; 2]>,
    opening: AtomicBool,
    #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
    fetch: Arc<fetch::Service>,
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    writer: Arc<writer::Writer>,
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

impl Host {
    // One ordinary log can project its own verified Details row. No
    // family grant, example-only statistics or secondary window follows.
    fn can_read_single(&self, i: usize) -> bool {
        if i != 0 || !STANDARD_ORGANIZER {
            return false;
        }
        if let Some(manager) = &self.organizer {
            #[cfg(target_os = "macos")]
            if manager.direct_check() {
                return false;
            }
            return !manager.practice();
        }
        matches!(self.source, Some(Source::Folder(_) | Source::Practice(_)))
    }

    // Only windows that already own an ordinary single-row grant can
    // inspect a union. The example-only command remains a separate role.
    fn can_read_multi(&self, i: usize) -> bool {
        cfg!(any(target_os = "macos", windows)) && self.can_read_single(i)
    }

    fn can_read_changes(&self, i: usize) -> bool {
        i == 0
            && self.organizer.as_ref().is_some_and(|m| !m.practice())
            && cfg!(target_os = "macos")
            && env::var_os("SG_CHANGES_HOME").is_some()
            && matches!(
                (self.check, env::var("SG_CHANGES_MODE").as_deref()),
                (true, Ok("fixture")) | (false, Ok("native"))
            )
    }
}

#[derive(Serialize)]
struct AppInfo {
    #[cfg(target_os = "macos")]
    direct_main: bool,
    #[cfg(target_os = "macos")]
    direct_check: bool,
    key: String,
    repos: Vec<Repository>,
    check: bool,
    secondary: bool,
    practice: bool,
    workspace: Option<workspace::Snapshot>,
    bookmarks: bool,
    worktree_heads: bool,
    scan_available: bool,
    direct_finder: bool,
    sample_changes: bool,
    sealed_changes: bool,
    sealed_restart: bool,
    workspace_changes: bool,
    workspace_candidate: bool,
    #[cfg(feature = "primary-logs")]
    primary_logs: bool,
    #[cfg(feature = "primary-logs")]
    primary_large: bool,
    workspace_writer: bool,
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    stage_trial: Option<&'static str>,
    native_signals: bool,
    manager_branches: bool,
    patch_export: bool,
    selected_files: bool,
    single_files: bool,
    multi_files: bool,
    selected_example: bool,
    file_statistics: bool,
    fetch_review: bool,
    fetch_example: bool,
}

#[tauri::command]
fn catalog(window: WebviewWindow, host: State<'_, Host>) -> Result<AppInfo, String> {
    let i = index(window.label())?;
    #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
    if i == 0 {
        host.fetch.revoke();
    }
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    if i == 0 {
        host.writer.revoke();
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
    let example = !ISOLATED_LAB && i == 0 && host.organizer.as_ref().is_some_and(|m| m.practice());
    Ok(AppInfo {
        #[cfg(target_os = "macos")]
        direct_main: i == 0 && host.organizer.as_ref().is_some_and(|o| o.direct_main()),
        #[cfg(target_os = "macos")]
        direct_check: i == 0 && host.organizer.as_ref().is_some_and(|o| o.direct_check()),
        workspace: if i == 0 { workspace } else { None },
        bookmarks: BOOKMARKS && i == 0 && host.organizer.is_some(),
        worktree_heads: STANDARD_ORGANIZER && i == 0 && host.organizer.is_some(),
        scan_available: !ISOLATED_LAB && cfg!(target_os = "macos"),
        sealed_changes: SEALED && i == 0 && host.practice(),
        sealed_restart: host.sealed_restart,
        fetch_review: !PRIMARY_LOGS
            && !SEALED
            && cfg!(target_os = "macos")
            && !cfg!(feature = "workspace-write-lab")
            && !example
            && i == 0
            && host.organizer.is_some(),
        fetch_example: cfg!(feature = "fetch-practice") && i == 0,
        workspace_writer: cfg!(feature = "workspace-write-lab") && i == 0,
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        stage_trial: if i == 0 {
            host.writer.stage_trial
        } else {
            None
        },
        direct_finder: example && cfg!(windows),
        manager_branches: BRANCH_TRIAL && example,
        native_signals: !PRIMARY_LOGS
            && !SEALED
            && !cfg!(feature = "fetch-practice")
            && i == 0
            && host.organizer.is_some()
            && cfg!(target_os = "macos"),
        selected_example: host.selected_example && i == 0,
        single_files: host.can_read_single(i),
        multi_files: host.can_read_multi(i),
        selected_files: i == 0
            && host.practice()
            && cfg!(all(target_os = "macos", feature = "selected-files-lab")),
        // The opt-in branch viewer never opens a save panel. The hidden
        // regression may still exercise the existing cancel-only probe.
        patch_export: example && cfg!(target_os = "macos") && (!BRANCH_TRIAL || host.check),
        file_statistics: example && cfg!(target_os = "macos"),
        workspace_changes: host.can_read_changes(i),
        #[cfg(feature = "primary-logs")]
        primary_logs: i == 0 && host.practice(),
        #[cfg(feature = "primary-logs")]
        primary_large: i == 0 && host.organizer.as_ref().is_some_and(|o| o.primary_large()),
        workspace_candidate: STANDARD_ORGANIZER && host.can_read_changes(i),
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
    #[cfg(feature = "primary-logs")]
    if !matches!(&request, organizer::Request::Primary { .. }) {
        return Err(DENIED.into());
    }
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    if host.writer.stage_trial.is_some()
        && !matches!(
            &request,
            organizer::Request::Verify {}
                | organizer::Request::Layout {
                    action: workspace::Action::Open { .. }
                        | workspace::Action::Select { .. }
                        | workspace::Action::Pin { .. }
                }
        )
    {
        return Err(DENIED.into());
    }
    #[cfg(feature = "organizer-changes")]
    if !matches!(
        &request,
        organizer::Request::Layout { .. } | organizer::Request::Verify {}
    ) || matches!(
        &request,
        organizer::Request::Layout {
            action: workspace::Action::Forget { .. }
        }
    ) {
        return Err(DENIED.into());
    }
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
            #[cfg(any(windows, target_os = "macos"))]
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
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    if host.writer.stage_trial.is_some() {
        return Err(DENIED.into());
    }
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
    let title = if PRIMARY_LOGS {
        "Super Git · Manager · Main only · Linked records unverified"
    } else if SEALED {
        "Super Git · Work Changes Practice · Read only"
    } else if BRANCH_TRIAL {
        "Super Git · Branch Manager Practice · Local examples only"
    } else if cfg!(all(target_os = "macos", feature = "fetch-practice")) {
        "Super Git · Fetch Practice · Isolated examples"
    } else if !secondary && cfg!(feature = "workspace-write-lab") {
        "Super Git · Writer Lab · Local examples only"
    } else if host.practice() {
        "Super Git · Practice · Read Only"
    } else {
        "Super Git · Log · Read Only"
    };
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    let title = match host.writer.stage_trial {
        Some("A") => "Super Git · Stage Practice · A · Synthetic Atlas",
        Some("B") => "Super Git · Stage Practice · B · Synthetic Atlas",
        _ => title,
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
        .on_permission_request(|_, _| PermissionResponse::Deny);
    if !secondary && timing::active() {
        builder = builder.initialization_script(include_str!("manager_timing.js"));
    }
    builder = builder.initialization_script(include_str!("bridge.js"));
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
    let is_primary = !secondary;
    #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
    let owner = host.fetch.clone();
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    let owner = host.writer.clone();
    window.on_window_event(move |event| {
        #[cfg(target_os = "macos")]
        if is_primary {
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } if owner.busy() => {
                    owner.revoke();
                    api.prevent_close();
                }
                tauri::WindowEvent::Destroyed => owner.revoke(),
                _ => {}
            }
        }
        if let tauri::WindowEvent::Destroyed = event {
            view.close();
            if is_primary {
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
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    if host.writer.stage_trial.is_some() {
        return Err(DENIED.into());
    }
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
    if let Some(frame) = data.strip_prefix("SGM1 ") {
        return if window.label() == "primary" && timing::web(frame) {
            Ok(())
        } else {
            Err(DENIED.into())
        };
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
        timing::note("report", if ok { "ok" } else { "error" });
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

// Validate the launcher before opening any profile, including the copy tools.
// Each lab owns a different stdin protocol and cannot use the other broker.
fn allowed_entry(mode: Option<&str>) -> bool {
    if PRIMARY_LOGS {
        return matches!(mode, Some("--primary-logs" | "--worker"));
    }
    if SEALED {
        return matches!(
            mode,
            Some("--work-changes" | "--issue-changes" | "--capture-changes")
        );
    }
    if BRANCH_TRIAL {
        return matches!(
            mode,
            Some("--manager-branches" | "--worker" | "--family-observer")
        );
    }
    match mode {
        Some("--primary-logs" | "--manager-branches") => false,
        Some("--work-changes" | "--issue-changes" | "--capture-changes") => false,
        Some("--worker") => true,
        Some("--main-reader") => cfg!(target_os = "macos") && STANDARD_ORGANIZER,
        Some("--selected-practice") => SELECTION_TRIAL,
        Some("--family-observer" | "--manager-practice") => !ISOLATED_LAB,
        Some("--worktree-reader") => !SELECTION_TRIAL && !cfg!(feature = "fetch-practice"),
        Some("--fetch-practice") => cfg!(feature = "fetch-practice"),
        Some("--workspace-writer") => cfg!(feature = "workspace-write-lab"),
        _ => !ISOLATED_LAB && !SELECTION_TRIAL,
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1).peekable();
    let check = args.next_if(|s| s == "--check").is_some();
    let test = !check && args.next_if(|s| s == "--probe").is_some();
    let mode = args.next();
    let mode = mode.as_deref().and_then(|s| s.to_str());
    if !allowed_entry(mode) {
        return Err(DENIED.into());
    }
    // Reject a foreign example before the hidden check opens its timing
    // channel. Matching the role never replaces the profile and scope checks.
    if matches!(
        mode,
        Some("--manager-practice" | "--manager-branches" | "--organizer")
    ) && args
        .peek()
        .is_some_and(|path| organizer::branch_profile(std::path::Path::new(path)) != BRANCH_TRIAL)
    {
        return Err(DENIED.into());
    }
    timing::enable(check, mode, ISOLATED_LAB || SELECTION_TRIAL || BRANCH_TRIAL);
    #[cfg(target_os = "macos")]
    if mode == Some("--main-reader") {
        return if !check && !test && args.next().is_none() && STANDARD_ORGANIZER {
            worker::serve_main()
        } else {
            Err(DENIED.into())
        };
    }
    if let Some(worker @ ("--worker" | "--family-observer" | "--worktree-reader")) = mode {
        return if !check && !test && args.next().is_none() {
            worker::serve(worker == "--family-observer", worker == "--worktree-reader")
        } else {
            Err(DENIED.into())
        };
    }
    let selected_example = mode == Some("--selected-practice");
    #[cfg(target_os = "macos")]
    if !check && !test && mode == Some("--copy-appkit") {
        return match (args.next(), args.next(), args.next()) {
            (Some(source), Some(base), None) => {
                workspace::handoff::copy(source.as_ref(), base.as_ref())
            }
            _ => Err(DENIED.into()),
        };
    }
    #[cfg(target_os = "macos")]
    if !check && !test && mode == Some("--verify-copy") {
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
    #[cfg(feature = "organizer-changes")]
    let (source, organizer, sealed_restart) = {
        if test || args.next().is_some() {
            return Err(DENIED.into());
        }
        let Some((manager, restart)) = sealed_changes::launch(mode, check)? else {
            return Ok(());
        };
        (None::<Source>, Some(Arc::new(manager)), restart)
    };
    #[cfg(not(feature = "organizer-changes"))]
    let sealed_restart = false;
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    let mut writer_profile = None;
    #[cfg(not(any(
        feature = "organizer-changes",
        all(target_os = "macos", feature = "fetch-practice")
    )))]
    let (source, organizer) = match (mode, args.next(), args.next()) {
        #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
        (Some("--selected-practice"), Some(path), None) if !test => {
            (Some(Source::Practice(path.into())), None)
        }
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        (Some("--workspace-writer"), Some(path), None) if !test => {
            let profile = std::path::Path::new(&path);
            writer::prepare(profile, check)?;
            writer_profile = Some(profile.to_owned());
            (None, None)
        }
        #[cfg(feature = "primary-logs")]
        (Some("--primary-logs"), Some(path), None) if !test => {
            let profile = std::path::Path::new(&path);
            organizer::primary::check_launch(profile, check)?;
            let manager = organizer::Organizer::open(profile, true, check)?;
            manager.check_primary_profile()?;
            (None, Some(Arc::new(manager)))
        }
        (Some("--practice"), Some(path), None) => (Some(Source::Practice(path.into())), None),
        (Some("--folder"), Some(path), None) if !check => (Some(Source::Folder(path.into())), None),
        (Some("--manager-branches"), Some(path), None) if BRANCH_TRIAL && !test => {
            let profile = std::path::Path::new(&path);
            (
                None,
                Some(Arc::new(organizer::Organizer::open(profile, true, check)?)),
            )
        }
        (Some(mode @ ("--organizer" | "--manager-practice")), Some(path), None)
            if !test && (!check || mode == "--manager-practice" || cfg!(target_os = "macos")) =>
        {
            let span = timing::Span::start("host", "open");
            let manager = organizer::Organizer::open(
                std::path::Path::new(&path),
                mode == "--manager-practice",
                check,
            );
            span.end(if manager.is_ok() { "ok" } else { "error" });
            (None, Some(Arc::new(manager?)))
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
            timing::note("watchdog", "timeout");
            eprintln!("The hidden window check timed out.");
            std::process::exit(1);
        });
        timing::note("watchdog", "start");
    }
    #[cfg(all(
        target_os = "macos",
        not(any(feature = "fetch-practice", feature = "workspace-write-lab"))
    ))]
    let service = fetch::Service::default();
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    let (organizer, writer) = {
        if organizer.is_some() {
            return Err(DENIED.into());
        }
        let (manager, writer) =
            writer::Writer::session(writer_profile.as_deref().ok_or(DENIED)?, check)?;
        (Some(Arc::new(manager)), Arc::new(writer))
    };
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
            selected_example,
            sealed_restart,
            reports: Default::default(),
            opening: AtomicBool::new(false),
            #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
            fetch: Arc::new(service),
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            writer,
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
            fetch::fetch_review,
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            writer::write_review,
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            writer::history::work_history,
            catalog,
            history,
            cancel,
            report,
            second,
            organize,
            dismiss,
            remember,
            inspection::inspect_revision,
            #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
            session::selected::selected_files,
            #[cfg(target_os = "macos")]
            session::patch::committed_patch,
            #[cfg(target_os = "macos")]
            inspection::file_statistics,
            inspection::cancel_panel,
            save_columns,
            draft,
            research::log_signals,
            research::track_family,
            research::overview_tab,
            #[cfg(all(target_os = "macos", feature = "manager-branches"))]
            session::branches::manager_branches,
            research::combined_history,
            research::linked_work,
            research::commit_bookmarks,
            research::stop_review,
            inspection::sample_preview,
            inspection::inspect_changes
        ])
        .setup(|app| {
            timing::note("setup", "mark");
            create_view(app.handle(), false)?;
            timing::note("ready", "mark");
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
    #[cfg(any(feature = "fetch-practice", feature = "workspace-write-lab"))]
    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let host = app.state::<Host>();
            #[cfg(feature = "fetch-practice")]
            let owner = &host.fetch;
            #[cfg(feature = "workspace-write-lab")]
            let owner = &host.writer;
            if owner.busy() {
                owner.revoke();
                api.prevent_exit();
            }
        }
    });
    #[cfg(not(any(feature = "fetch-practice", feature = "workspace-write-lab")))]
    app.run(|_, _| {});
    Ok(())
}

fn main() {
    if let Err(reason) = run() {
        eprintln!("{reason}");
        std::process::exit(if SEALED { 2 } else { 1 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_owns_only_its_launch_and_broker_protocols() {
        for mode in ["--work-changes", "--issue-changes", "--capture-changes"] {
            assert_eq!(allowed_entry(Some(mode)), SEALED);
        }
        for mode in [
            "--organizer",
            "--folder",
            "--practice",
            "--copy-appkit",
            "--verify-copy",
        ] {
            assert_eq!(
                allowed_entry(Some(mode)),
                !ISOLATED_LAB && !SELECTION_TRIAL && !BRANCH_TRIAL,
                "{mode}"
            );
        }
        assert_eq!(allowed_entry(Some("--selected-practice")), SELECTION_TRIAL);
        assert_eq!(allowed_entry(Some("--manager-branches")), BRANCH_TRIAL);
        assert_eq!(allowed_entry(Some("--primary-logs")), PRIMARY_LOGS);
        assert_eq!(
            allowed_entry(Some("--manager-practice")),
            !ISOLATED_LAB && !BRANCH_TRIAL
        );
        assert_eq!(allowed_entry(Some("--family-observer")), !ISOLATED_LAB);
        assert_eq!(allowed_entry(Some("--worker")), !SEALED);
        assert_eq!(
            allowed_entry(Some("--worktree-reader")),
            !PRIMARY_LOGS
                && !SEALED
                && !SELECTION_TRIAL
                && !BRANCH_TRIAL
                && !cfg!(feature = "fetch-practice")
        );
        assert_eq!(
            allowed_entry(Some("--fetch-practice")),
            cfg!(feature = "fetch-practice")
        );
        assert_eq!(
            allowed_entry(Some("--workspace-writer")),
            cfg!(feature = "workspace-write-lab")
        );
    }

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
