//! These primary-window operations can only use an already registered
//! checkout. None can accept a folder, ref expression or Git argument.
use crate::{combined, links, session, signals, Host, DENIED};
use tauri::{State, WebviewWindow};

#[tauri::command]
pub async fn log_signals(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: signals::Request,
) -> Result<signals::Reply, String> {
    if !cfg!(target_os = "macos") {
        return Err(DENIED.into());
    }
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.signals(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub async fn combined_history(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: combined::Request,
) -> Result<combined::Reply, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.combined(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub async fn commit_bookmarks(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: crate::bookmarks::Request,
) -> Result<crate::bookmarks::Reply, String> {
    if !crate::BOOKMARKS {
        return Err(DENIED.into());
    }
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.bookmarks(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub async fn linked_work(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: links::Request,
) -> Result<session::LinkReply, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.links(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub fn stop_review(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    panel: session::Panel,
) -> Result<(), String> {
    host.manager(&window, &session)?;
    host.views[0].stop_review(&session, generation, panel)
}

#[tauri::command]
pub async fn overview_tab(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: crate::overview::Request,
) -> Result<crate::overview::Summary, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.overview(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub async fn track_family(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: session::tracking::Request,
) -> Result<session::tracking::ResultView, String> {
    if crate::ISOLATED_LAB {
        return Err(crate::DENIED.into());
    }
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.track(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}
