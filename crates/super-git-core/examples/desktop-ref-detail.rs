//! Inspect a selected row in one validated named-ref or combined page.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::local_commit::history::{ref_detail, CommitDetails};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<CommitDetails> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "Ref request exceeds 64 KiB.").into(),
        );
    }
    ref_detail::inspect(serde_json::from_slice(&bytes)?)
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
