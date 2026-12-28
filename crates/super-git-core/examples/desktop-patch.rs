//! Native one-shot committed patch export. Input source comes from a trusted
//! checkout grant; do not expose this request directly to a renderer.
use std::io::{self, Read};

use serde_json::json;
use super_git_core::git::log::committed_patch::{self, Artifact};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

fn run() -> Result<Artifact> {
    let mut bytes = Vec::new();
    io::stdin().take(65_537).read_to_end(&mut bytes)?;
    if bytes.len() > 65_536 {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "Patch request exceeds 64 KiB.").into(),
        );
    }
    let request = serde_json::from_slice(&bytes)?;
    #[cfg(unix)]
    {
        // A standalone native helper also isolates standard machine/user
        // settings before validating the displayed row. Never borrow HOME.
        use std::os::unix::fs::PermissionsExt;
        let root = std::path::Path::new("/tmp").canonicalize()?;
        for ancestor in root.ancestors() {
            match std::fs::symlink_metadata(ancestor.join(".git")) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Unsafe private scratch.",
                    )
                    .into())
                }
            }
        }
        let home = tempfile::Builder::new()
            .prefix("sg-patch-helper-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(root)?;
        std::env::set_var("HOME", home.path());
        std::env::set_var("XDG_CONFIG_HOME", home.path());
        std::env::set_var("TMPDIR", home.path());
        std::env::set_var("PATH", "/usr/bin:/bin");
        committed_patch::create(request)
    }
    #[cfg(not(unix))]
    committed_patch::create(request)
}

fn main() {
    offline::prepare();
    // The helper shares the native reader's synthetic/approved-source
    // contract. Explicitly suppress machine attributes and config here.
    std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    std::env::set_var("GIT_ATTR_NOSYSTEM", "1");
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => {
            json!({"ok": false, "error": {"message": committed_patch::display_error(error)}})
        }
    };
    println!("{response}");
}
