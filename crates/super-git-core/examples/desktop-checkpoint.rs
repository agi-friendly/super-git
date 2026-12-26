//! Read-only comparison of a saved review point with a live scope.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::checkpoint::{read, Comparison};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<Comparison> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Checkpoint request exceeds 8 MiB.",
        )
        .into());
    }
    read(serde_json::from_slice(&bytes)?)
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
