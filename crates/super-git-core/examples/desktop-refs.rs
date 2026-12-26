//! Private read-only reference browser. Never accept Git revision expressions.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::refs::{read, RefPage};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<RefPage> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Reference request exceeds 64 KiB.",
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
