//! Private offline registration of one selected checkout and its linked trees.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::catalog::{read, Catalog};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<Catalog> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Catalog request exceeds 64 KiB.",
        )
        .into());
    }
    read(serde_json::from_slice(&bytes)?)
}

fn main() {
    offline::prepare();
    let response = match run().and_then(|data| Ok(serde_json::to_value(data)?)) {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
