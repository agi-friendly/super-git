//! Private desktop bridge for a single, read-only working diff.
#[path = "support/offline.rs"]
mod offline;

use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::working_diff::{inspect, Patch};
use super_git_core::{Result, SuperGitError};

fn run() -> Result<Patch> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Changes request exceeds 64 KiB.",
        )
        .into());
    }
    inspect(serde_json::from_slice(&bytes)?)
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => {
            // Git diagnostics can contain private paths, command arguments or
            // untrusted file contents. Surface controlled validation messages.
            let message = match error {
                SuperGitError::Io(e) if e.kind() == io::ErrorKind::InvalidData => e.to_string(),
                _ => "Cannot verify this change. Reload the work target.".to_owned(),
            };
            json!({"ok": false, "error": {"message": message}})
        }
    };
    println!("{response}");
}
