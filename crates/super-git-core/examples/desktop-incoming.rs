//! Inspect one incoming row from a local tracking snapshot, without fetching.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::local_commit::history::{incoming, CommitDetails};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<CommitDetails> {
    const MAX_INPUT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Incoming request exceeds 64 KiB.",
        )
        .into());
    }
    incoming::inspect(serde_json::from_slice(&bytes)?)
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
