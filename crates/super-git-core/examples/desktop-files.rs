//! Read one verified snapshot from a displayed log page. No checkout or write action.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::files::{inspect, Files};
use super_git_core::{Result, SuperGitError};

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<Files> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "Files request exceeds 64 KiB.").into(),
        );
    }
    inspect(serde_json::from_slice(&bytes)?)
}

// Git and the OS may include arguments, paths or configuration in diagnostics.
fn message(error: SuperGitError) -> &'static str {
    let fallback = "Cannot verify this local snapshot. Reopen the log.";
    match error {
        SuperGitError::Json(_) => "Invalid snapshot request.",
        SuperGitError::Io(e) => match e.to_string().as_str() {
            "Files supports the first 200,000 commits of a log." => {
                "Files supports the first 200,000 commits. Choose a narrower log."
            }
            "Cannot isolate this path in the parent comparison." => {
                "This comparison cannot isolate the selected path. No patch shown."
            }
            "Files request exceeds 64 KiB." => "Files request exceeds 64 KiB.",
            "Choose a file or folder in this snapshot." => {
                "This path is unavailable in the selected commit."
            }
            "Choose an available parent comparison in this path's history." => {
                "Select a verified parent comparison from this history."
            }
            "Cannot verify this local patch within 1 MiB." => {
                "Patch unavailable or larger than 1 MiB."
            }
            "Git returned a warning, error or incomplete output. Status unknown." => {
                "Snapshot unavailable, incomplete or outside the preview limits."
            }
            _ => fallback,
        },
        _ => fallback,
    }
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": message(error)}}),
    };
    println!("{response}");
}
