//! Only primary Manager Practice may export. The workers have no destination
//! and the renderer never receives a path or supplies approval.
use super::{inspector::Inspector, View, Window};
use crate::{
    navigation::CANCELED,
    organizer::Organizer,
    patch_export::{Exporter, Plan, Prepare, Preview, Saved},
    worker, Host, DENIED,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{c_char, c_void, CStr, CString, OsStr},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};
use super_git_core::git::log::committed_patch::Format;
use tauri::{State, WebviewWindow};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Preview {
        ticket: String,
        parent: Option<usize>,
        format: Format,
    },
    Save {
        ticket: String,
    },
    Cancel {},
}

#[derive(Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "lowercase")]
pub enum Reply {
    Preview(Preview),
    Saved(Saved),
    Cancelled,
}

#[derive(Default)]
pub(super) struct Panel {
    inspector: Inspector,
    exporter: Exporter,
    revision: Option<u64>,
}

impl Panel {
    pub(super) fn reset(&mut self) {
        self.inspector.stop();
        self.exporter.reset();
        self.revision = None;
    }
}

// Acquire the exact save permission only by removing it from the panel.
// Cancellation, invalid destinations, failed reads and a closed window all
// drop the artifact. There is no reusable renderer confirmation.
enum Step {
    Preview(Plan),
    Save {
        exporter: Box<Exporter>,
        prompt: crate::patch_export::Prompt,
        ticket: String,
    },
}

impl Step {
    fn plan(&self) -> &Plan {
        match self {
            Self::Preview(plan) => plan,
            Self::Save { prompt, .. } => &prompt.plan,
        }
    }
}

fn select(
    window: WebviewWindow,
    message: &str,
    cancelled: Arc<AtomicBool>,
) -> Result<Option<PathBuf>, String> {
    extern "C" {
        fn sg_choose_patch(
            owner: *mut c_void,
            message: *const c_char,
            output: *mut c_char,
            capacity: usize,
        ) -> i32;
    }
    let message = CString::new(message).map_err(|_| DENIED)?;
    let (send, receive) = mpsc::sync_channel(1);
    let owner = window.clone();
    window
        .run_on_main_thread(move || {
            let result = (|| {
                if cancelled.load(Ordering::Acquire) {
                    return Err(CANCELED.to_owned());
                }
                let handle = owner.ns_window().map_err(|_| DENIED)?;
                let mut path = [0_u8; 4096];
                // SAFETY: The live owner is retained on the main thread. The
                // system panel copies the choice into the bounded output buffer.
                match unsafe {
                    sg_choose_patch(
                        handle,
                        message.as_ptr(),
                        path.as_mut_ptr().cast(),
                        path.len(),
                    )
                } {
                    0 => Ok(None),
                    1 => {
                        let bytes = CStr::from_bytes_until_nul(&path)
                            .map_err(|_| DENIED)?
                            .to_bytes();
                        Ok(Some(PathBuf::from(OsStr::from_bytes(bytes))))
                    }
                    _ => Err("Focus the primary Organizer window and choose Save again.".into()),
                }
            })();
            let _ = send.send(result);
        })
        .map_err(|_| DENIED)?;
    receive.recv().map_err(|_| DENIED)?
}

#[tauri::command]
pub async fn committed_patch(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: Request,
) -> Result<Reply, String> {
    // The branch trial can exercise cancellation in a hidden check only.
    if crate::ISOLATED_LAB || (crate::BRANCH_TRIAL && !host.check) {
        return Err(DENIED.into());
    }
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    let hidden = host.check;
    tauri::async_runtime::spawn_blocking(move || {
        run(
            &view,
            &manager,
            &session,
            generation,
            request,
            |message, cancel| {
                // Hidden verification can exercise only cancellation. Never
                // present UI or accept a path from a launch flag/test message.
                if hidden {
                    return Ok(None);
                }
                select(window, message, cancel)
            },
            |source, plan, cancel| {
                // The launcher owns the sample stamp. Do not let a changed
                // example become a new source between preview and save.
                manager.verify_sample()?;
                let output = worker::patch(source, plan, cancel)?;
                manager.verify_sample()?;
                Ok(output)
            },
        )
    })
    .await
    .map_err(|_| DENIED)?
}

fn run(
    view: &View,
    manager: &Organizer,
    session: &str,
    generation: u64,
    request: Request,
    choose: impl FnOnce(&str, Arc<AtomicBool>) -> Result<Option<PathBuf>, String>,
    read: impl FnOnce(
        &worker::Source,
        &Plan,
        &AtomicBool,
    ) -> Result<crate::patch_export::Output, String>,
) -> Result<Reply, String> {
    // A valid Details ticket on an ordinary checkout permits inspection only.
    // Enforce the launch boundary before spending a ticket or showing a dialog.
    if !manager.practice() {
        return Err(DENIED.into());
    }
    if matches!(request, Request::Cancel {}) {
        // Revoking a ticket must work even if all read slots are occupied
        // or the workspace cannot provide a fresh snapshot.
        let mut state = view.window.lock().map_err(|_| CANCELED)?;
        if session.is_empty() || session != state.key {
            return Err(CANCELED.into());
        }
        let patch = &mut state.patch;
        patch.inspector.check_next(generation)?;
        patch.exporter.cancel("primary", session, generation)?;
        patch.inspector.cancel(generation);
        patch.reset();
        return Ok(Reply::Cancelled);
    }
    let revision = manager.snapshot()?.revision;
    let (job, step) = {
        let mut state = view.window.lock().map_err(|_| CANCELED)?;
        if session.is_empty() || session != state.key {
            return Err(CANCELED.into());
        }
        let Window {
            patch,
            navigation,
            viewer,
            ..
        } = &mut *state;
        let job = patch.inspector.reserve(generation, &view.pending)?;
        let step = match request {
            Request::Cancel {} => unreachable!("cancel does not reserve a read"),
            Request::Preview {
                ticket,
                parent,
                format,
            } => {
                patch.exporter.reset();
                let (ticket, row) = viewer.details_row(&ticket)?;
                let plan = patch.exporter.begin(
                    "primary",
                    session,
                    generation,
                    navigation,
                    Prepare {
                        ticket,
                        row,
                        parent,
                        format,
                    },
                )?;
                patch.revision = Some(revision);
                Step::Preview(plan)
            }
            Request::Save { ticket } => {
                let exporter = Box::new(std::mem::take(&mut patch.exporter));
                if patch.revision.take() != Some(revision) {
                    return Err(CANCELED.into());
                }
                let prompt = exporter.prompt(session, navigation, &ticket)?;
                Step::Save {
                    exporter,
                    prompt,
                    ticket,
                }
            }
        };
        (job, step)
    };
    let anchor = step.plan().anchor();
    manager.current(anchor.repo, &anchor.identity, true)?;
    let grant = manager.grant(anchor.repo)?;
    if grant.repo.identity != anchor.identity {
        return Err(DENIED.into());
    }

    // Bind the selected parent directory before re-reading Git. Never
    // hold the view, worker, or workspace lock across an OS interaction.
    let choice = if let Step::Save {
        exporter,
        prompt,
        ticket,
    } = &step
    {
        let path = manager.with_patch_picker(|| choose(&prompt.message, job.cancel.clone()))?;
        let Some(path) = path else {
            return Ok(Reply::Cancelled);
        };
        let blocked = manager.with_layout(revision, |model| model.patch_exclusions())?;
        let state = view.window.lock().map_err(|_| CANCELED)?;
        if job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        Some(exporter.native_choice(
            "primary",
            session,
            prompt.generation,
            &state.navigation,
            ticket,
            path,
            &blocked,
        )?)
    } else {
        None
    };

    let output = {
        let _worker = view.worker.lock().map_err(|_| CANCELED)?;
        if job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        read(&grant.source, step.plan(), &job.cancel)?
    };
    manager.with_layout(revision, |model| {
        if model.snapshot().viewing != Some(grant.repo.id)
            || model
                .entry(grant.repo.id)
                .is_none_or(|entry| entry.identity != grant.repo.identity)
        {
            return Err(DENIED.into());
        }
        let mut state = view.window.lock().map_err(|_| CANCELED)?;
        let Window {
            patch, navigation, ..
        } = &mut *state;
        patch.inspector.complete(&job)?;
        match step {
            Step::Preview(_) => patch
                .exporter
                .publish("primary", session, generation, navigation, output)
                .map(Reply::Preview),
            Step::Save {
                mut exporter,
                prompt,
                ticket,
            } => {
                exporter.recheck(&output)?;
                exporter
                    .save(
                        "primary",
                        session,
                        prompt.generation,
                        navigation,
                        &ticket,
                        choice.ok_or(DENIED)?,
                        &model.patch_exclusions()?,
                    )
                    .map(Reply::Saved)
            }
        }
    })
}

#[cfg(test)]
mod tests;
