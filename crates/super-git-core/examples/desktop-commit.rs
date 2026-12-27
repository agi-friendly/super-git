//! Separate private entrypoint so the log reader cannot execute writes.
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Read};
use super_git_core::git::command::trace;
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

// Trace belongs to the helper envelope. Keeping it outside CommitInput
// preserves all existing plan IDs and on-disk receipt formats.
#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    trace: bool,
    #[serde(flatten)]
    request: Request,
}

fn failure(error: super_git_core::SuperGitError) -> Value {
    json!({"ok": false, "error": {"message": error.to_string(), "outcome": "uncertain"}})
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
    Ok(handle(&bytes))
}

fn handle(bytes: &[u8]) -> Value {
    let envelope = match serde_json::from_slice::<Envelope>(bytes) {
        Ok(valid) => valid,
        Err(error) => {
            // Reject malformed requests without dispatching anything. A
            // valid trace flag can still report that no command ran.
            #[derive(Deserialize)]
            struct Flag {
                trace: bool,
            }
            let mut response = failure(error.into());
            if serde_json::from_slice::<Flag>(bytes).is_ok_and(|flag| flag.trace) {
                response["commands"] = json!([]);
            }
            return response;
        }
    };
    let invoke = || dispatch(envelope.request).unwrap_or_else(failure);
    if !envelope.trace {
        return invoke();
    }
    let (mut response, commands) = trace::capture(invoke);
    response["commands"] = json!(commands);
    response
}

fn dispatch(request: Request) -> Result<Value> {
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
    let response = run().unwrap_or_else(failure);
    println!("{response}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_is_opt_in_and_invalid_requests_cannot_launch_git() {
        for request in [
            r#"{"action":"preview","trace":true,"unexpected":1}"#,
            r#"{"action":"reconcile","trace":true,"input":{}}"#,
            r#"{"action":"execute","trace":true,"confirmed":true,"confirmed":false}"#,
        ] {
            let response = handle(request.as_bytes());
            assert_eq!(response["ok"], false);
            assert_eq!(response["commands"], json!([]));
        }
        for request in [
            r#"{"action":"preview"}"#,
            r#"{"action":"preview","trace":false}"#,
            r#"{"action":"preview","trace":"true"}"#,
        ] {
            assert!(handle(request.as_bytes()).get("commands").is_none());
        }
    }

    #[test]
    fn trace_does_not_weaken_field_validation_or_modify_input() {
        let input = json!({
            "path": "/test", "family": "family", "git_dir": "/test/.git",
            "head": "parent", "branch": "main", "message": "example", "selected": [],
            "instance": "instance", "member_id": "member"
        });
        let mut data = json!({"action":"preview", "input":input});
        let parse =
            |value: &Value| serde_json::from_slice::<Envelope>(&serde_json::to_vec(value).unwrap());
        let extract = |value: &Value| {
            let Request::Preview { input } = parse(value).unwrap().request else {
                panic!()
            };
            serde_json::to_vec(&input).unwrap()
        };
        let before = extract(&data);
        data["trace"] = json!(true);
        assert_eq!(extract(&data), before);
        data["unexpected"] = json!(true);
        assert!(parse(&data).is_err());
        data.as_object_mut().unwrap().remove("unexpected");
        data["input"]["trace"] = json!(true);
        assert!(parse(&data).is_err());
    }
}
