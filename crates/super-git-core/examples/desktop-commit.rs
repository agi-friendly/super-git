//! Separate private entrypoint so the log reader cannot execute writes.
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Read};
use super_git_core::git::local_commit::{
    execute_with_outcome, preview, reconcile, CommitInput, ReconcileInput,
};
use super_git_core::Result;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Preview {
        input: CommitInput,
    },
    Reconcile(ReconcileInput),
    Execute {
        input: CommitInput,
        plan_id: String,
        confirmed: bool,
    },
}

fn run() -> Result<Value> {
    const MAX_INPUT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Desktop request exceeds 1 MiB.",
        )
        .into());
    }
    let request = serde_json::from_slice(&bytes)?;
    let data = match request {
        Request::Preview { input } => serde_json::to_value(preview(&input)?)?,
        Request::Reconcile(input) => serde_json::to_value(reconcile(&input)?)?,
        Request::Execute {
            input,
            plan_id,
            confirmed,
        } => match execute_with_outcome(&input, &plan_id, confirmed) {
            Ok(receipt) => serde_json::to_value(receipt)?,
            Err(failure) => {
                return Ok(json!({"ok": false, "error": {
                    "message": failure.error.to_string(), "outcome": failure.outcome,
                }}))
            }
        },
    };
    Ok(json!({"ok": true, "data": data}))
}

fn main() {
    // This single-threaded child should not inherit shell identity overrides,
    // tracing destinations or environment-supplied Git commands.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") && key != "GIT_CONFIG_NOSYSTEM" {
            std::env::remove_var(key);
        }
    }
    std::env::set_var("GIT_ALLOW_PROTOCOL", "");
    std::env::set_var("GIT_TERMINAL_PROMPT", "0");
    let response = match run() {
        Ok(response) => response,
        Err(error) => {
            json!({"ok": false, "error": {"message": error.to_string(), "outcome": "uncertain"}})
        }
    };
    println!("{response}");
}
