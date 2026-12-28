//! Two exact example checkouts, with the same verified Git commit but separate
//! filesystem identities. No live repository picker, Git process or write API.
#[path = "../changes-practice/src/data.rs"]
mod data;
#[path = "../changes-practice/src/decode.rs"]
mod decode;
mod log;
#[path = "../changes-practice/src/platform.rs"]
mod platform;
#[path = "../changes-practice/src/proof.rs"]
pub(crate) mod proof;

#[cfg(windows)]
use crate::workspace::acl;
use crate::{
    organizer::Organizer,
    reader::{Checkout, Page, ReadRequest, Repository},
    worker::Source,
    DENIED,
};
use serde_json::{json, Value};
use sha2::Sha256;
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use super_git_core::git::log::sample_coordinates;

pub const STALE: &str = "This Changes list is unavailable. Refresh the pinned example.";
const NAMES: [&str; 2] = ["Harbor", "Meadow"];

fn root() -> Result<PathBuf, String> {
    let root = platform::location().map_err(|_| STALE)?;
    let _hold = platform::Entry::open(&root, true).map_err(|_| STALE)?;
    let mut names = std::fs::read_dir(&root)
        .map_err(|_| STALE)?
        .take(3)
        .map(|v| v.map(|f| f.file_name()))
        .collect::<io::Result<Vec<_>>>()
        .map_err(|_| STALE)?;
    names.sort();
    if names.len() != 2
        || !names
            .iter()
            .zip(NAMES)
            .all(|(actual, expected)| actual == expected)
    {
        return Err(STALE.into());
    }
    Ok(root)
}

fn checkout(root: &Path, id: usize, data: &proof::Observation) -> Result<Checkout, String> {
    let name = NAMES.get(id).ok_or(STALE)?;
    let path = root.join(name);
    let (family, instance, member_id) = sample_coordinates(&path).map_err(|_| STALE)?;
    Ok(Checkout {
        git_dir: path.join(".git"),
        path,
        family,
        instance,
        member_id,
        identity: format!("{:x}", sha2::digest::Output::<Sha256>::from(data.id)),
        name: (*name).to_string(),
        branch: "main".into(),
        main: true,
        scope: None,
    })
}

// Use the fixed location, never a path from the profile or renderer.
// Keep the original handles live until the second observation succeeds.
pub fn observe<T>(
    source: &Source,
    cancel: &AtomicBool,
    read: impl FnOnce(&Checkout, usize, &proof::Observation) -> Result<T, String>,
) -> Result<T, String> {
    let Source::Member {
        id,
        checkout: registered,
        boundary: Some(boundary),
    } = source
    else {
        return Err(STALE.into());
    };
    let dir = root()?;
    let path = dir.join(NAMES.get(*id).ok_or(STALE)?);
    if cancel.load(Ordering::Acquire)
        || boundary.as_os_str() != dir.as_os_str()
        || registered.path.as_os_str() != path.as_os_str()
    {
        return Err(STALE.into());
    }
    let verify = || {
        let observation = proof::read(&path).map_err(|_| STALE)?;
        let fresh = checkout(&dir, *id, &observation)?;
        if fresh != **registered || cancel.load(Ordering::Acquire) {
            return Err(STALE.to_owned());
        }
        Ok(observation)
    };
    let before = verify()?;
    let result = read(registered, *id, &before)?;
    let _after = verify()?;
    Ok(result)
}

pub fn catalog(source: &Source, cancel: &AtomicBool) -> Result<Vec<Repository>, String> {
    observe(source, cancel, |checkout, id, data| {
        Ok(vec![log::catalog(checkout, id, data)?])
    })
}

pub fn read(
    source: &Source,
    identity: &str,
    request: ReadRequest,
    cancel: &AtomicBool,
) -> Result<Page, String> {
    observe(source, cancel, |checkout, id, data| {
        if identity != checkout.identity {
            return Err(STALE.into());
        }
        log::page(checkout, id, &request, data)
    })
}

fn pair(root: &Path) -> Result<[proof::Observation; 2], String> {
    let read = |i: usize| proof::read(&root.join(NAMES[i])).map_err(|_| STALE.to_string());
    let samples = [read(0)?, read(1)?];
    if samples[0].id == samples[1].id || samples[0].head != samples[1].head {
        return Err(STALE.into());
    }
    for (i, item) in samples.iter().enumerate() {
        if read(i)?.id != item.id {
            return Err(STALE.into());
        }
    }
    Ok(samples)
}

// Only the local oracle receives the complete report. The primary webview
// receives the list and, later, only the requested side of an issued row.
fn report(sample: &proof::Observation) -> Value {
    let mut patches = Vec::new();
    let mut rows = Vec::new();
    for (row, item) in sample.changes.iter().enumerate() {
        rows.push(&item.file);
        for (side, patch) in [("staged", &item.staged), ("unstaged", &item.unstaged)] {
            if let Some(text) = patch {
                patches.push(json!({"row":row,"side":side,"patch":text}));
            }
        }
    }
    json!({"head":sample.head,"branch":"main","rows":rows,"patches":patches})
}

pub fn launch(mode: Option<&str>, check: bool) -> Result<Option<(Organizer, bool)>, String> {
    if check && mode != Some("--work-changes") {
        return Err(DENIED.into());
    }
    let mut expected = Vec::new();
    io::stdin()
        .take(65)
        .read_to_end(&mut expected)
        .map_err(|_| STALE)?;
    if expected.len()
        != if mode == Some("--issue-changes") {
            0
        } else {
            64
        }
    {
        return Err(DENIED.into());
    }
    let dir = root()?;
    let pair = pair(&dir)?;
    let proof = [pair[0].id, pair[1].id].concat();
    if mode == Some("--issue-changes") {
        io::stdout().write_all(&proof).map_err(|_| STALE)?;
        return Ok(None);
    }
    if expected != proof {
        return Err(STALE.into());
    }
    if mode == Some("--capture-changes") {
        let output = json!({"Harbor":report(&pair[0]),"Meadow":report(&pair[1])});
        serde_json::to_writer(io::stdout().lock(), &output).map_err(|_| STALE)?;
        return Ok(None);
    }
    if mode != Some("--work-changes") {
        return Err(DENIED.into());
    }
    // A hidden probe deliberately edits its disposable draft. Never let
    // a CLI flag promote the manual example into that verification role.
    let run = dir
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .ok_or(DENIED)?;
    if (check && !run.starts_with("work-changes-check-"))
        || (!check && run != "work-changes-manual")
    {
        return Err(DENIED.into());
    }
    let entries = [checkout(&dir, 0, &pair[0])?, checkout(&dir, 1, &pair[1])?];
    Organizer::sealed(&dir, entries).map(Some)
}
