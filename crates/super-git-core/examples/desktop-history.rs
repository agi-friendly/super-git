//! Private, read-only detail view for one exact commit.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::local_commit::history::{inspect, CommitDetails};
use super_git_core::Result;

fn run() -> Result<CommitDetails> {
    const MAX_INPUT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "History request exceeds 64 KiB.",
        )
        .into());
    }
    inspect(serde_json::from_slice(&bytes)?)
}

fn main() {
    // Do not inherit repository overrides, external commands or trace files.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") && key != "GIT_CONFIG_NOSYSTEM" {
            std::env::remove_var(key);
        }
    }
    std::env::set_var("GIT_ALLOW_PROTOCOL", "");
    std::env::set_var("GIT_TERMINAL_PROMPT", "0");
    std::env::set_var("GIT_PAGER", "cat");
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
