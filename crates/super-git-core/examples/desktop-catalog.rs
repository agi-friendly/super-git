//! Private offline registration of one selected checkout and its linked trees.
use std::io::{self, Read};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;
use super_git_core::git::log::catalog::{discover, read, Catalog, CatalogRequest};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

// A malformed or null discovery root must never fall back to direct mode.
#[derive(Deserialize)]
#[serde(untagged)]
enum Request {
    Direct(CatalogRequest),
    Discover(DiscoveryRequest),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscoveryRequest {
    path: PathBuf,
    discovery_root: PathBuf,
}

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
    match serde_json::from_slice(&bytes)? {
        Request::Direct(request) => read(request),
        Request::Discover(request) => discover(&request.discovery_root, &request.path)
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidData, reason).into()),
    }
}

fn main() {
    offline::prepare();
    let response = match run().and_then(|data| Ok(serde_json::to_value(data)?)) {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
