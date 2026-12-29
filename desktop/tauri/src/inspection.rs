//! Viewing and work-target reads have different grant checks. Neither one
//! accepts a filesystem location, a Git revision or a write request.
use crate::{changes, index, revision, Host, DENIED};
use tauri::{State, WebviewWindow};

// Keep the existing command and permissions. The two request shapes
// have disjoint tags and neither can supply a Git object or path.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum InspectionRequest {
    Viewer(revision::Request),
    Single(crate::session::single::Request),
    Multi(crate::session::selected::MultiRequest),
}

#[derive(serde::Serialize)]
#[serde(untagged)]
pub enum InspectionReply {
    Viewer(Box<revision::Reply>),
    Single(Option<revision::SingleFiles>),
    Multi(Option<crate::session::selected::Reply>),
}

#[tauri::command]
pub async fn inspect_revision(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: InspectionRequest,
) -> Result<InspectionReply, String> {
    let i = index(window.label())?;
    let request = match request {
        InspectionRequest::Viewer(request) => request,
        InspectionRequest::Multi(request) => {
            if !host.can_read_multi(i) {
                return Err(DENIED.into());
            }
            return crate::session::selected::project(&host, &session, generation, request)
                .await
                .map(InspectionReply::Multi);
        }
        InspectionRequest::Single(request) => {
            if !host.can_read_single(i) {
                return Err(DENIED.into());
            }
            return crate::session::single::project(&host, &session, generation, request)
                .await
                .map(InspectionReply::Single);
        }
    };
    let view = host.views[i].clone();
    let inspection = view.inspect(&session, generation, request)?;
    let anchor = inspection.anchor();
    let id = anchor.repo;
    let identity = anchor.identity.clone();
    let manager = host.organizer.clone();
    let source = if let Some(manager) = &manager {
        manager.current(id, &identity, i == 0)?;
        let grant = manager.grant(id)?;
        if grant.repo.identity != identity {
            return Err(DENIED.into());
        }
        grant.source
    } else {
        if host
            .repos
            .get(id)
            .is_none_or(|repo| repo.id != id || repo.identity != identity)
        {
            return Err(DENIED.into());
        }
        host.source.clone().ok_or(DENIED)?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let reply = inspection.run(&view, &source)?;
        if let Some(manager) = manager {
            manager.current(id, &identity, i == 0)?;
        }
        view.authorize(&session)?;
        Ok(InspectionReply::Viewer(Box::new(reply)))
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub async fn inspect_changes(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: changes::Request,
) -> Result<changes::Reply, String> {
    if matches!(request, changes::Request::Candidate { .. })
        && (!crate::STANDARD_ORGANIZER || !host.can_read_changes(index(window.label())?))
    {
        return Err(DENIED.into());
    }
    #[cfg(feature = "organizer-changes")]
    if crate::SEALED {
        let manager = host.manager(&window, &session)?;
        let view = host.views[0].clone();
        return tauri::async_runtime::spawn_blocking(move || {
            view.sealed_changes(&manager, &session, generation, request)
        })
        .await
        .map_err(|_| DENIED)?;
    }
    let scope = match &host.organizer {
        Some(manager) if manager.practice() => changes::Scope::SyntheticLab,
        _ if host.practice() => changes::Scope::Practice,
        _ => changes::Scope::Workspace,
    };
    changes::check_scope(scope)?;
    let manager = host.manager(&window, &session)?;
    let target = manager.changes_target()?;
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.read_changes(&manager, &session, generation, target, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[tauri::command]
pub fn cancel_panel(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    changes: bool,
) -> Result<(), String> {
    host.views[index(window.label())?].cancel_panel(&session, generation, changes)
}

#[tauri::command]
pub async fn sample_preview(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: crate::preview::Request,
) -> Result<crate::preview::Reply, String> {
    let manager = host.manager(&window, &session)?;
    if !manager.practice() || !cfg!(target_os = "macos") {
        return Err(DENIED.into());
    }
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.preview(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn file_statistics(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: revision::statistics::Request,
) -> Result<revision::statistics::Reply, String> {
    let manager = host.manager(&window, &session)?;
    if crate::ISOLATED_LAB || !manager.practice() {
        return Err(DENIED.into());
    }
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.file_statistics(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}
