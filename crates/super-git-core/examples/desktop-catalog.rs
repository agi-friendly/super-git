//! Private offline registration of one selected checkout and its linked trees.
use std::io::{self, Read};
#[cfg(unix)]
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;
#[cfg(unix)]
use super_git_core::git::log::catalog::discover;
#[cfg(any(unix, windows))]
use super_git_core::git::log::catalog::register;
use super_git_core::git::log::catalog::CatalogRequest;
#[cfg(unix)]
use super_git_core::git::log::catalog::{assess, inspect_family, FamilyQuery};
use super_git_core::Result;

#[path = "support/offline.rs"]
mod offline;

// A malformed or null discovery root must never fall back to direct mode.
#[derive(Deserialize)]
#[serde(untagged)]
enum Request {
    #[cfg(unix)]
    Family(FamilyRequest),
    Direct(CatalogRequest),
    #[cfg(unix)]
    Discover(DiscoveryRequest),
    #[cfg(unix)]
    Assess(AssessmentRequest),
    #[cfg(unix)]
    Verify(ReviewRequest),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(unix)]
struct DiscoveryRequest {
    path: PathBuf,
    discovery_root: PathBuf,
}

// Separate request shapes prevent null proofs or an unrecognized option
// from widening a scoped review to the direct family operation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(unix)]
struct AssessmentRequest {
    path: PathBuf,
    discovery_root: PathBuf,
    assess: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(unix)]
struct ReviewRequest {
    path: PathBuf,
    discovery_root: PathBuf,
    review_proof: String,
}

#[cfg(unix)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FamilyRequest {
    family_query: FamilyQuery,
}

fn failure(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn run() -> Result<serde_json::Value> {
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
    let request: Request =
        serde_json::from_slice(&bytes).map_err(|_| failure("Invalid catalog request."))?;
    #[cfg(unix)]
    match request {
        Request::Family(request) => Ok(serde_json::to_value(
            inspect_family(request.family_query).map_err(failure)?,
        )?),
        Request::Direct(request) => Ok(serde_json::to_value(register(request).map_err(failure)?)?),
        Request::Discover(request) => Ok(serde_json::to_value(
            discover(&request.discovery_root, &request.path).map_err(failure)?,
        )?),
        Request::Assess(request) if request.assess => Ok(serde_json::to_value(
            assess(&request.discovery_root, &request.path, None).map_err(failure)?,
        )?),
        Request::Verify(request) => Ok(serde_json::to_value(
            assess(
                &request.discovery_root,
                &request.path,
                Some(&request.review_proof),
            )
            .map_err(failure)?,
        )?),
        _ => Err(failure("Invalid catalog request.").into()),
    }
    #[cfg(windows)]
    {
        let Request::Direct(request) = request;
        Ok(serde_json::to_value(register(request).map_err(failure)?)?)
    }
    #[cfg(not(any(unix, windows)))]
    Err(failure("Catalog verification requires local checkout identity support.").into())
}

fn main() {
    offline::prepare();
    let response = match run() {
        Ok(data) => json!({"ok": true, "data": data}),
        Err(error) => {
            json!({"ok": false, "error": {"message": error.to_string(), "outcome": "catalog_check"}})
        }
    };
    println!("{response}");
}
