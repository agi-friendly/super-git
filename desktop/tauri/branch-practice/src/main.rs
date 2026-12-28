//! Read the sealed example before creating a renderer. Neither IPC command
//! accepts a path, a ref, a command line or any new authority over Git.
mod sample;

use serde::Serialize;
use std::io::{self, Write};
use super_git_core::git::log::branches;
use tauri::{
    utils::config::BackgroundThrottlingPolicy,
    webview::{NewWindowResponse, PermissionResponse},
    AppHandle, State, WebviewUrl, WebviewWindowBuilder,
};

#[derive(Serialize)]
struct View {
    check: bool,
    #[serde(flatten)]
    snapshot: branches::Snapshot,
}

#[tauri::command]
fn snapshot(view: State<'_, View>) -> Result<serde_json::Value, ()> {
    serde_json::to_value(view.inner()).map_err(|_| ())
}

#[tauri::command]
fn report(app: AppHandle, view: State<'_, View>, ok: bool) -> Result<(), ()> {
    if !view.check {
        return Err(());
    }
    // Compare the native rows with Git in the launcher. The renderer only
    // reports whether its interaction checks passed.
    if ok {
        output(view.inner()).map_err(|_| ())?;
    }
    app.exit(if ok { 0 } else { 1 });
    Ok(())
}

fn output(view: &View) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, view)?;
    stdout.flush()
}

fn run() -> Result<(), ()> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next().ok_or(())?;
    if args.next().is_some()
        || !["--practice", "--check", "--capture"]
            .iter()
            .any(|s| mode == *s)
    {
        return Err(());
    }

    let check = mode == "--check";
    let view = View {
        check,
        snapshot: sample::capture().map_err(|_| ())?,
    };
    if mode == "--capture" {
        return output(&view).map_err(|_| ());
    }
    let mut app = tauri::Builder::default()
        .manage(view)
        .invoke_handler(tauri::generate_handler![snapshot, report])
        .setup(move |app| {
            let mut window =
                WebviewWindowBuilder::new(app, "primary", WebviewUrl::App("index.html".into()))
                    .title("Super Git · Branch & Worktree Practice · Read only")
                    .inner_size(1370., 820.)
                    .min_inner_size(860., 550.)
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
            if check {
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
    if check {
        app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
    }
    app.run(|_, _| {});
    Ok(())
}

fn main() {
    if run().is_err() {
        eprintln!("Cannot verify the branch sample. Start a fresh Branch Practice session.");
        std::process::exit(2);
    }
}
