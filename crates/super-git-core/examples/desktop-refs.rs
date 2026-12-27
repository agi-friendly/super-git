//! Private read-only reference browser. Never accept Git revision expressions.
use std::io::{self, Read};

use serde::Deserialize;
use serde_json::json;
use super_git_core::git::log::refs::{
    read, read_catalog, read_window, RefPage, RefRequest, WindowRequest,
};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

// Keep this switch local to the reference browser. A detail read or
// bookmark lookup must still retrieve and verify the requested page.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    #[serde(default)]
    catalog_only: bool,
    #[serde(default, deserialize_with = "explicit_window")]
    window: Option<WindowRequest>,
    #[serde(flatten)]
    query: RefRequest,
}

// A malformed jump (including an explicit null) cannot fall back to page 1.
fn explicit_window<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Option<WindowRequest>, D::Error> {
    WindowRequest::deserialize(decoder).map(Some)
}

fn run() -> Result<RefPage> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    io::stdin().take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Reference request exceeds 64 KiB.",
        )
        .into());
    }
    let request: Request = serde_json::from_slice(&bytes)?;
    if let Some(window) = request.window {
        if request.catalog_only {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose either a catalog or a history window.",
            )
            .into());
        }
        read_window(request.query, window)
    } else if request.catalog_only {
        read_catalog(request.query)
    } else {
        read(request.query)
    }
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => json!({"ok": false, "error": {"message": error.to_string()}}),
    };
    println!("{response}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_browser_accepts_the_catalog_flag_and_rejects_ambiguous_requests() {
        let page = r#""path":"/repo","git_dir":"/repo/.git","family":"family","instance":"id","scope":{"kind":"head"},"offset":0"#;
        let original = format!("{{{page}}}");
        assert!(
            !serde_json::from_str::<Request>(&original)
                .unwrap()
                .catalog_only
        );
        let catalog = format!(r#"{{{page},"catalog_only":true}}"#);
        assert!(
            serde_json::from_str::<Request>(&catalog)
                .unwrap()
                .catalog_only
        );
        assert!(serde_json::from_str::<RefRequest>(&catalog).is_err());
        for field in [
            r#""catalog_only":null"#,
            r#""catalog_only":"true""#,
            r#""catalog_only":1"#,
            r#""catalog_only":false,"catalog_only":true"#,
            r#""catalog_only":true,"offset":0"#,
            r#""catalog_only":true,"unknown":false"#,
            r#""window":null"#,
            r#""window":{"kind":"oldest"}"#,
            r#""window":{"kind":"unknown","member_id":"member"}"#,
            r#""window":{"kind":"page","member_id":"member","offset":0}"#,
        ] {
            assert!(
                serde_json::from_str::<Request>(&format!("{{{page},{field}}}")).is_err(),
                "{field}"
            );
        }
    }
}
