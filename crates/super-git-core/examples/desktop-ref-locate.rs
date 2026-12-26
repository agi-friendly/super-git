//! Resolve a saved endpoint against the current full ref name or combined history.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::locate::{locate_ref, LocateRequest, LocateResult};
use super_git_core::git::log::refs::Scope;
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(flatten)]
    endpoint: LocateRequest,
    scope: Scope,
}

fn run() -> Result<LocateResult> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "Ref request exceeds 64 KiB.").into(),
        );
    }
    let link: Link = serde_json::from_slice(&bytes)?;
    locate_ref(link.endpoint, link.scope)
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
