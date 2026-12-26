//! Private, one-request desktop bridge. Keep the public CLI command set stable.
#[path = "support/offline.rs"]
mod offline;

use std::io;

use serde_json::json;
use super_git_core::git::log::read_desktop_log;
use super_git_core::Result;

fn main() {
    offline::prepare();
    let result: Result<_> = serde_json::from_reader(io::stdin())
        .map_err(Into::into)
        .and_then(read_desktop_log);
    let response = match result.and_then(|page| Ok(serde_json::to_value(page)?)) {
        Ok(page) => json!({"ok": true, "data": page}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
