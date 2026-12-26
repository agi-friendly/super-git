//! One private, read-only lookup. No fallback repository or revision syntax.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::locate::{locate, LocateResult};
use super_git_core::Result;

fn run() -> Result<LocateResult> {
    const MAX_INPUT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Lookup request exceeds 64 KiB.",
        )
        .into());
    }
    locate(serde_json::from_slice(&bytes)?)
}

fn main() {
    // Reject inherited checkout redirects, grafts, tracing destinations and
    // transport commands before this single-threaded helper starts Git.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") && key != "GIT_CONFIG_NOSYSTEM" {
            std::env::remove_var(key);
        }
    }
    std::env::set_var("GIT_ALLOW_PROTOCOL", "");
    std::env::set_var("GIT_TERMINAL_PROMPT", "0");
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
