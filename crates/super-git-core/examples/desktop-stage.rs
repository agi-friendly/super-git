//! Private staging bridge. A plan never carries shell commands or commit authority.
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Read};
use super_git_core::git::local_commit::stage::{execute, preview, StageInput};
use super_git_core::Result;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Preview {
        input: StageInput,
    },
    Execute {
        input: StageInput,
        plan_id: String,
        confirmed: bool,
        #[serde(default)]
        replace_staged: bool,
    },
}

fn run() -> Result<Value> {
    let mut bytes = Vec::new();
    io::stdin().take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Desktop request exceeds 1 MiB.",
        )
        .into());
    }
    let request = serde_json::from_slice(&bytes)?;
    Ok(match request {
        Request::Preview { input } => serde_json::to_value(preview(&input)?)?,
        Request::Execute {
            input,
            plan_id,
            confirmed,
            replace_staged,
        } => serde_json::to_value(execute(&input, &plan_id, confirmed, replace_staged)?)?,
    })
}

fn main() {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") && key != "GIT_CONFIG_NOSYSTEM" {
            std::env::remove_var(key);
        }
    }
    std::env::set_var("GIT_ALLOW_PROTOCOL", "");
    std::env::set_var("GIT_TERMINAL_PROMPT", "0");
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}
