//! A separate, non-writing role. The webview can choose a side of a known
//! sample row. It cannot identify a file, select a repository or launch Git.
#[cfg(windows)]
#[path = "../../src/workspace/windows/acl.rs"]
mod acl;
mod data;
mod decode;
mod platform;
mod proof;

use proof::Observation;
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use super_git_core::git::log::working_diff::Side;
use tauri::{
    utils::config::BackgroundThrottlingPolicy,
    webview::{NewWindowResponse, PermissionResponse},
    AppHandle, State, WebviewUrl, WebviewWindowBuilder,
};

#[cfg(windows)]
const UNSAFE: &str = "Changes Practice requires private files and folders.";
const UNKNOWN: &str =
    "The sample changed or cannot be verified. Status unknown. Reopen Changes Practice.";
const DENIED: &str = "This comparison is unavailable.";

struct Host {
    root: PathBuf,
    id: [u8; 32],
    check: bool,
    valid: Mutex<bool>,
}

impl Host {
    fn key(&self) -> String {
        self.id.iter().map(|b| format!("{b:02x}")).collect()
    }

    // Never silently refresh a session across an index or working-file
    // replacement. Keep holds through revalidation and revoke on drift.
    fn observe<T>(
        &self,
        render: impl FnOnce(&Observation) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let mut valid = self.valid.lock().map_err(|_| UNKNOWN)?;
        if !*valid {
            return Err(UNKNOWN);
        }
        *valid = false;
        let read = || {
            proof::read(&self.root)
                .ok()
                .filter(|s| s.id == self.id)
                .ok_or(UNKNOWN)
        };
        let sample = read()?;
        let result = render(&sample);
        let _after = read()?;
        *valid = true;
        result
    }

    fn list(&self, sample: &Observation) -> Value {
        let rows: Vec<_> = sample.changes.iter().map(|c| &c.file).collect();
        json!({"check":self.check,"snapshot":self.key(),"head":sample.head,"branch":"main","rows":rows})
    }

    fn comparison(
        &self,
        sample: &Observation,
        row: usize,
        side: Side,
    ) -> Result<Value, &'static str> {
        let change = sample.changes.get(row).ok_or(DENIED)?;
        let patch = match side {
            Side::Staged => change.staged.as_ref(),
            Side::Unstaged => change.unstaged.as_ref(),
        }
        .ok_or(DENIED)?;
        Ok(json!({"snapshot":self.key(),"row":row,"side":side,"patch":patch}))
    }

    // Only the private test process receives the full report. Verify every
    // allowed comparison through the same picker used by the webview.
    fn output(&self) -> Result<(), &'static str> {
        let report = self.observe(|sample| {
            let mut report = self.list(sample);
            let mut patches = Vec::new();
            for row in 0..sample.changes.len() {
                for side in [Side::Staged, Side::Unstaged] {
                    if let Ok(item) = self.comparison(sample, row, side) {
                        patches.push(item);
                    }
                }
            }
            report["patches"] = json!(patches);
            Ok(report)
        })?;
        let mut out = io::stdout().lock();
        serde_json::to_writer(&mut out, &report).map_err(|_| UNKNOWN)?;
        out.flush().map_err(|_| UNKNOWN)
    }
}

#[tauri::command]
async fn status(host: State<'_, Arc<Host>>) -> Result<Value, &'static str> {
    let host = host.inner().clone();
    tauri::async_runtime::spawn_blocking(move || host.observe(|sample| Ok(host.list(sample))))
        .await
        .map_err(|_| UNKNOWN)?
}

#[tauri::command]
async fn compare(
    host: State<'_, Arc<Host>>,
    snapshot: String,
    row: usize,
    side: Side,
) -> Result<Value, &'static str> {
    if snapshot != host.key() || row >= 8 {
        return Err(DENIED);
    }
    let host = host.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        host.observe(|sample| host.comparison(sample, row, side))
    })
    .await
    .map_err(|_| UNKNOWN)?
}

#[tauri::command]
fn report(app: AppHandle, host: State<'_, Arc<Host>>, ok: bool) -> Result<(), &'static str> {
    if !host.check {
        return Err(DENIED);
    }
    let passed = ok && host.output().is_ok();
    app.exit(if passed { 0 } else { 1 });
    Ok(())
}

fn run() -> Result<(), &'static str> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or(DENIED)?;
    if args.next().is_some()
        || !["--issue", "--capture", "--check", "--practice"]
            .iter()
            .any(|s| mode == *s)
    {
        return Err(DENIED);
    }
    let root = platform::location().map_err(|_| UNKNOWN)?;
    let mut request = Vec::new();
    io::stdin()
        .take(33)
        .read_to_end(&mut request)
        .map_err(|_| UNKNOWN)?;
    if mode == "--issue" {
        if !request.is_empty() {
            return Err(DENIED);
        }
        let sample = proof::read(&root).map_err(|_| UNKNOWN)?;
        if proof::read(&root).map_err(|_| UNKNOWN)?.id != sample.id {
            return Err(UNKNOWN);
        }
        return io::stdout().write_all(&sample.id).map_err(|_| UNKNOWN);
    }
    let check = mode == "--check";
    let host = Host {
        root,
        id: request.try_into().map_err(|_| DENIED)?,
        check,
        valid: Mutex::new(true),
    };
    if mode == "--capture" {
        return host.output();
    }
    host.observe(|_| Ok(()))?;
    let app = tauri::Builder::default()
        .manage(Arc::new(host))
        .invoke_handler(tauri::generate_handler![status, compare, report])
        .setup(move |app| {
            let origin = if cfg!(windows) {
                "http://tauri.localhost/"
            } else {
                "tauri://localhost/"
            };
            let mut builder =
                WebviewWindowBuilder::new(app, "primary", WebviewUrl::App("index.html".into()))
                    .title("Super Git · Changes Practice · Read only")
                    .inner_size(1160., 740.)
                    .min_inner_size(840., 520.)
                    .incognito(true)
                    .devtools(false)
                    .general_autofill_enabled(false)
                    .on_navigation(move |url| {
                        matches!(url.as_str().strip_prefix(origin), Some("" | "index.html"))
                    })
                    .on_new_window(|_, _| NewWindowResponse::Deny)
                    .on_download(|_, _| false)
                    .on_permission_request(|_, _| PermissionResponse::Deny);
            if check {
                builder = builder
                    .decorations(false)
                    .visible(false)
                    .focused(false)
                    .focusable(false)
                    .background_throttling(BackgroundThrottlingPolicy::Disabled);
            }
            builder.build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|_| UNKNOWN)?;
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
    if run().is_err() {
        eprintln!("{UNKNOWN}");
        std::process::exit(2);
    }
}
