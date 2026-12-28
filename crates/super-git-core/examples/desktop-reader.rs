//! Private, one-request desktop bridge. Keep the public CLI command set stable.
#[path = "support/offline.rs"]
mod offline;

use std::io;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;
use super_git_core::git::log::{
    read_desktop_log, read_desktop_log_at, read_member_generation, LogRequest,
};
use super_git_core::{Result, SuperGitError};

#[derive(Deserialize)]
struct Request {
    expected_checkout: Option<PathBuf>,
    expected_member_id: Option<String>,
    #[serde(flatten)]
    query: LogRequest,
}

// User-facing details must not echo a private path, command arguments
// or untrusted Git stderr. Keep the original error for existing readers.
fn diagnostic(error: &SuperGitError) -> Option<String> {
    let SuperGitError::GitCommandFailed { args, status, .. } = error else {
        return None;
    };
    let operation = match args.get(3).map(String::as_str) {
        Some("rev-parse") => "git rev-parse",
        Some("worktree") => "git worktree list",
        Some("log") => "git log",
        _ => "Git",
    };
    Some(match status {
        Some(code) => format!("{operation} exited with status {code}."),
        None => format!("{operation} was interrupted."),
    })
}

fn main() {
    offline::prepare();
    let request = serde_json::from_reader::<_, Request>(io::stdin());
    // Refuse a stale visit before asking Git to inspect the new checkout.
    // Swift also checks the generation returned by the actual read.
    if let Ok(ref request) = request {
        if let Some(expected) = &request.expected_member_id {
            let current = request
                .query
                .git_dir
                .as_deref()
                .and_then(|dir| read_member_generation(&request.query.path, dir).ok());
            if current.as_ref() != Some(expected) {
                #[cfg(windows)]
                let missing = false;
                #[cfg(not(windows))]
                let missing = std::fs::symlink_metadata(&request.query.path)
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
                let (outcome, message) = if missing {
                    (
                        "missing_checkout",
                        "Folder missing. Reconnect the original checkout.",
                    )
                } else {
                    (
                        "identity_changed",
                        "Checkout identity changed. Reopen the intended worktree explicitly.",
                    )
                };
                println!(
                    "{}",
                    json!({"ok":false,"error":{"outcome":outcome,"message":message}})
                );
                return;
            }
        }
    }
    let result: Result<_> =
        request
            .map_err(Into::into)
            .and_then(|request| match request.expected_checkout {
                Some(root) => read_desktop_log_at(request.query, &root),
                None => read_desktop_log(request.query),
            });
    let response = match result.and_then(|page| Ok(serde_json::to_value(page)?)) {
        Ok(page) => json!({"ok": true, "data": page}),
        Err(error) => json!({"ok": false, "error": {
            "message": error.to_string(),
            "diagnostic": diagnostic(&error),
        }}),
    };
    println!("{response}");
}
