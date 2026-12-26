//! The only desktop entry point that can publish reviewed tracking refs.
#[cfg(unix)]
use super_git_core::git::space_fetch::{self, Credential, Failure, Report, Target};

#[cfg(unix)]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
enum Request {
    Preview {
        targets: Vec<Target>,
    },
    Execute {
        targets: Vec<Target>,
        approval: String,
        confirmed: bool,
        credential: Option<Credential>,
    },
}

#[cfg(unix)]
fn run() -> Result<Report, Failure> {
    use std::io::{self, Read};
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read the fetch request.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("Fetch request exceeds 64 KiB.".into());
    }
    let request = serde_json::from_slice(&bytes);
    bytes.fill(0);
    match request.map_err(|_| "Invalid fetch request.")? {
        Request::Preview { targets } => space_fetch::preview(&targets),
        Request::Execute {
            targets,
            approval,
            confirmed,
            credential,
        } => space_fetch::execute(&targets, &approval, confirmed, credential),
    }
}

#[cfg(unix)]
fn main() {
    // This single-request process never inherits a credential helper,
    // a Git override, trace destination or executable search path.
    for (key, _) in std::env::vars_os() {
        if key != "SUPER_GIT_DESKTOP_HOME"
            && key != "SUPER_GIT_DEMO_ROOT"
            && key != "SUPER_GIT_TEST_CA"
            && key != "SUPER_GIT_TEST_ORIGIN"
        {
            std::env::remove_var(key);
        }
    }
    let path = if cfg!(target_os = "macos") {
        "/Library/Developer/CommandLineTools/usr/bin:/usr/bin:/bin"
    } else {
        "/usr/bin:/bin"
    };
    for (key, value) in [
        ("PATH", path),
        ("HOME", "/dev/null"),
        ("XDG_CONFIG_HOME", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_ALLOW_PROTOCOL", ""),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
    ] {
        std::env::set_var(key, value);
    }
    let response = match run() {
        Ok(data) => serde_json::json!({"ok":true,"data":data}),
        Err(error) => serde_json::json!({"ok":false,"error":error}),
    };
    println!("{response}");
}

#[cfg(not(unix))]
fn main() {
    println!(
        "{}",
        serde_json::json!({"ok":false,"error":{"message":"Fetch is unavailable on this platform.","outcome":"failed"}})
    );
}
