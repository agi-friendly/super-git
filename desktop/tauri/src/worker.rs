//! A single request per process keeps the Git environment out of the GUI.
//! The parent owns both the grant and the lifetime of the Git process tree.
mod cost;
#[cfg(target_os = "macos")]
mod main_only;
#[cfg(target_os = "macos")]
pub(crate) use main_only::{
    main_count, main_inspect, main_page, main_proof, main_seed, serve_main,
};

use std::env;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use super_git_core::git::command::metrics::{self, Kind};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[cfg(windows)]
use crate::discovery::windows::{DirectGrant, FinderBatch, FinderCursor};
use crate::discovery::{self, Batch, Cursor};
use crate::reader::{Checkout, Library, Page, ReadRequest, Repository};
#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
use crate::session::selected::Feed;
use crate::session::selected::{self, Action};

#[cfg(feature = "primary-logs")]
use super_git_core::git::log::{
    catalog::Primary,
    primary_page::{Seed, Witness},
};

const INPUT: usize = 64 * 1024;
// Only the family observer can carry a full batch of 100 registrations.
// All other worker modes keep the original smaller envelope.
const FAMILY_INPUT: usize = 512 * 1024;
const OUTPUT: usize = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(45);
const FAILED: &str = "The isolated history reader could not complete this request.";
const GIT: &str = "Git was not found in a supported installation directory on PATH.";
const LIMIT: &str = "The request or history exceeds the reader limits.";
const CANCELLED: &str = "History request cancelled.";
const TIMEOUT_ERROR: &str = "History request timed out. Retry or choose a narrower branch.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Source {
    Practice(PathBuf),
    Folder(PathBuf),
    Member {
        id: usize,
        checkout: Box<Checkout>,
        boundary: Option<PathBuf>,
    },
}

impl Source {
    pub fn practice(&self) -> bool {
        matches!(self, Self::Practice(_))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Operation {
    #[cfg(feature = "primary-logs")]
    Primary(Box<crate::organizer::primary::Query>),
    #[cfg(feature = "primary-logs")]
    PrimarySeed(Box<Primary>),
    #[cfg(feature = "primary-logs")]
    PrimaryProof(Box<Primary>),
    #[cfg(all(target_os = "macos", feature = "manager-branches"))]
    Branches(Box<crate::session::branches::Plan>),
    Catalog,
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    WorkHistory(Box<crate::writer::history::ProofRead>),
    Family {
        boundary: Option<PathBuf>,
    },
    ReviewFamily,
    Overview,
    #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
    FetchReview {
        others: Vec<crate::fetch::Member>,
    },
    Track(Box<crate::tracking::Request>),
    Preview {
        request: crate::preview::Request,
        message: Option<String>,
    },
    Signals {
        anchor: Box<crate::signals::Anchor>,
        action: crate::signals::Action,
    },
    Link(Box<crate::links::Check>),
    #[cfg(target_os = "macos")]
    Patch(Box<crate::patch_export::Plan>),
    #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
    Selected {
        rows: Vec<crate::revision::Anchor>,
        comparison: Option<crate::session::selected::Comparison>,
    },
    #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
    Follow {
        rows: Vec<crate::revision::Anchor>,
        action: Action,
    },
    #[cfg(target_os = "macos")]
    Statistics(Box<crate::revision::statistics::Plan>),
    Union {
        rows: Vec<crate::revision::Anchor>,
        action: Action,
    },
    Revision {
        anchor: Box<crate::revision::Anchor>,
        action: crate::revision::Action,
    },
    Changes {
        request: crate::changes::Request,
    },
    #[cfg(windows)]
    Find {
        prior: Option<FinderCursor>,
        expected: Option<String>,
    },
    #[cfg(windows)]
    ReviewDirect {
        grant: Box<DirectGrant>,
        boundary: Option<PathBuf>,
    },
    Scan {
        prior: Option<Cursor>,
        expected: Option<String>,
    },
    Verify {
        root_id: Option<String>,
        entries: Vec<Checkout>,
    },
    Read {
        identity: String,
        request: ReadRequest,
    },
}

impl Operation {
    // Never format the Debug representation of an operation: it may
    // contain a path, draft, identity or authorization evidence.
    fn timing_name(&self) -> &'static str {
        use crate::revision::Action as Revision;
        match self {
            Self::Catalog => "catalog",
            #[cfg(feature = "primary-logs")]
            Self::Primary(_) | Self::PrimarySeed(_) | Self::PrimaryProof(_) => "primary-log",
            #[cfg(all(target_os = "macos", feature = "manager-branches"))]
            Self::Branches(_) => "branches",
            Self::Family { .. } => "family",
            Self::ReviewFamily => "review-family",
            Self::Overview => "overview",
            Self::Track(_) => "track",
            Self::Preview { .. } => "preview",
            Self::Signals { .. } => "signals",
            Self::Link(_) => "link",
            #[cfg(target_os = "macos")]
            Self::Patch(_) => "patch",
            #[cfg(target_os = "macos")]
            Self::Statistics(_) => "statistics",
            Self::Union { .. } => "selection",
            Self::Revision { action, .. } => match action {
                Revision::Head => "revision-head",
                Revision::Details | Revision::Paths => "revision-details",
                Revision::Tree(_) => "revision-tree",
                Revision::Blob(_) => "revision-blob",
                Revision::Blame { .. } => "revision-blame",
                Revision::Trace { .. } => "revision-trace",
                Revision::History(_) => "revision-history",
                Revision::Diff { .. } => "revision-diff",
            },
            Self::Changes { .. } => "changes",
            #[cfg(windows)]
            Self::Find { .. } => "find",
            #[cfg(windows)]
            Self::ReviewDirect { .. } => "review-direct",
            Self::Scan { .. } => "scan",
            Self::Verify { .. } => "verify",
            Self::Read { request, .. } => match request.mode.as_str() {
                "oldest" => "oldest",
                "window" => "window",
                "restore" => "restore",
                "page" if request.offset > 0 => "next",
                _ => "read",
            },
            #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
            Self::FetchReview { .. } => "fetch-review",
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            Self::WorkHistory(_) => "work-history",
            #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
            Self::Selected { .. } | Self::Follow { .. } => "selection",
        }
    }
}

#[cfg(all(target_os = "macos", feature = "manager-branches"))]
pub fn branches(
    source: &Source,
    plan: crate::session::branches::Plan,
    cancel: &AtomicBool,
) -> Result<super_git_core::git::log::branches::Snapshot, String> {
    invoke(source, Operation::Branches(Box::new(plan)), cancel)
}

pub fn track(
    source: &Source,
    query: crate::tracking::Request,
    cancel: &AtomicBool,
) -> Result<crate::tracking::Report, String> {
    invoke(source, Operation::Track(Box::new(query)), cancel)
}

#[cfg(all(
    target_os = "macos",
    not(any(feature = "fetch-practice", feature = "workspace-write-lab"))
))]
pub fn fetch_review(
    group: &[crate::fetch::Member],
    cancel: &AtomicBool,
) -> Result<crate::fetch::Group, String> {
    let (first, others) = group.split_first().ok_or(FAILED)?;
    if others.len() >= 4 {
        return Err(FAILED.into());
    }
    let source = Source::Member {
        id: first.repo,
        checkout: Box::new(first.checkout.clone()),
        boundary: None,
    };
    invoke(
        &source,
        Operation::FetchReview {
            others: others.to_vec(),
        },
        cancel,
    )
}

pub fn overview(source: &Source, cancel: &AtomicBool) -> Result<crate::overview::Summary, String> {
    invoke(source, Operation::Overview, cancel)
}

pub fn signals(
    source: &Source,
    plan: &crate::signals::Plan,
    cancel: &AtomicBool,
) -> Result<crate::signals::Output, String> {
    invoke(
        source,
        Operation::Signals {
            anchor: Box::new(plan.anchor.clone()),
            action: plan.action.clone(),
        },
        cancel,
    )
}
pub fn link(
    source: &Source,
    check: &crate::links::Check,
    cancel: &AtomicBool,
) -> Result<crate::links::Output, String> {
    let Source::Member { id, checkout, .. } = source else {
        return Err(FAILED.into());
    };
    if *id != check.repo {
        return Err(FAILED.into());
    }
    check.accepts(checkout)?;
    invoke(source, Operation::Link(Box::new(check.clone())), cancel)
}

#[cfg(target_os = "macos")]
pub fn patch(
    source: &Source,
    plan: &crate::patch_export::Plan,
    cancel: &AtomicBool,
) -> Result<crate::patch_export::Output, String> {
    invoke(source, Operation::Patch(Box::new(plan.clone())), cancel)
}

#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
pub fn selected(
    source: &Source,
    rows: Vec<crate::revision::Anchor>,
    feed: Feed,
    action: Action,
    cancel: &AtomicBool,
) -> Result<selected::Output, String> {
    let operation = match feed {
        Feed::Pinned => {
            let comparison = match action {
                Action::Files => None,
                Action::Diff(comparison) => Some(comparison),
                Action::Stats { .. } => return Err(FAILED.into()),
            };
            Operation::Selected { rows, comparison }
        }
        Feed::Follow => Operation::Follow { rows, action },
    };
    invoke(source, operation, cancel)
}

#[cfg(target_os = "macos")]
pub fn statistics(
    source: &Source,
    plan: &crate::revision::statistics::Plan,
    cancel: &AtomicBool,
) -> Result<crate::revision::statistics::Output, String> {
    invoke(
        source,
        Operation::Statistics(Box::new(plan.clone())),
        cancel,
    )
}

#[cfg(all(target_os = "macos", feature = "workspace-write-lab", not(test)))]
pub(crate) fn recorded_work(
    source: &Source,
    request: crate::writer::history::ProofRead,
    cancel: &AtomicBool,
) -> Result<crate::writer::history::Evidence, String> {
    invoke(source, Operation::WorkHistory(Box::new(request)), cancel)
}

pub fn union(
    source: &Source,
    rows: Vec<crate::revision::Anchor>,
    action: Action,
    cancel: &AtomicBool,
) -> Result<selected::Output, String> {
    invoke(source, Operation::Union { rows, action }, cancel)
}

pub fn revision(
    source: &Source,
    plan: &crate::revision::Plan,
    cancel: &AtomicBool,
) -> Result<crate::revision::Output, String> {
    invoke(
        source,
        Operation::Revision {
            anchor: Box::new(plan.anchor.clone()),
            action: plan.action.clone(),
        },
        cancel,
    )
}

// The parent derives the only permitted source from the primary pin.
// A workspace comparison has its own worker and cannot run a preview.
pub fn changes(
    source: &Source,
    request: crate::changes::Request,
    cancel: &AtomicBool,
) -> Result<crate::changes::Reply, String> {
    invoke(source, Operation::Changes { request }, cancel)
}

// Internal requests must carry the Manager Practice boundary as well as
// a checkout grant. A regular Organizer profile has no such boundary.
pub(crate) fn practice_boundary(root: &Path) -> bool {
    let Some(base) = root.parent() else {
        return false;
    };
    root.is_absolute()
        && root.file_name() == Some("repos".as_ref())
        && base.parent().is_some_and(|p| p.ends_with("organizer/v1"))
        && base
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| {
                ["practice-v1", "practice-check"]
                    .iter()
                    .any(|p| name == *p || name.starts_with(&format!("{p}-")))
            })
}

#[cfg(target_os = "macos")]
fn check_committed_example(
    source: &Source,
    anchor: &crate::revision::Anchor,
) -> Result<(), String> {
    let Source::Member {
        id,
        checkout,
        boundary: Some(root),
    } = source
    else {
        return Err(FAILED.into());
    };
    if !practice_boundary(root)
        || !checkout.path.starts_with(root)
        || !checkout.git_dir.starts_with(root)
        || checkout
            .scope
            .as_ref()
            .is_some_and(|scope| !scope.root.starts_with(root))
        || *id != anchor.repo
        || checkout.identity != anchor.identity
    {
        return Err(FAILED.into());
    }
    crate::changes::settings::require_local(&checkout.path).map_err(|_| FAILED)?;
    crate::changes::settings::require_local(&checkout.git_dir).map_err(|_| FAILED)?;
    Ok(())
}

fn sample_library(source: &Source) -> Result<(Library, Repository), String> {
    let Source::Member {
        id,
        checkout,
        boundary: Some(root),
    } = source
    else {
        return Err(FAILED.into());
    };
    // Even a private pipe request may not turn an ordinary folder into
    // this fixed comparison fixture. Require the synthetic layout and tip.
    if !cfg!(target_os = "macos")
        || !practice_boundary(root)
        || !checkout.main
        || checkout.path.as_os_str() != root.join("Map 1k").as_os_str()
        || checkout.git_dir.as_os_str() != checkout.path.join(".git").as_os_str()
    {
        return Err(FAILED.into());
    }
    let library = Library::checkout_bound(checkout, *id, Some(root))?;
    let repos = library.catalog();
    let [pin] = repos.as_slice() else {
        return Err(FAILED.into());
    };
    if pin.id != *id
        || pin.identity != checkout.identity
        || pin.branch.as_deref() != Some("main")
        || pin.head.as_deref() != Some(crate::preview::HEAD)
    {
        return Err(FAILED.into());
    }
    Ok((library, pin.clone()))
}

fn compare_sample(
    source: &Source,
    request: crate::changes::Request,
) -> Result<crate::changes::Reply, String> {
    let (library, pin) = sample_library(source)?;
    let data = crate::changes::read(crate::changes::Scope::SyntheticLab, &library, &pin, request)?;
    library.location(pin.id)?;
    Ok(data)
}

pub fn preview(
    source: &Source,
    request: crate::preview::Request,
    message: Option<&str>,
    cancel: &AtomicBool,
) -> Result<crate::preview::Reply, String> {
    let op = Operation::Preview {
        request,
        message: message.map(str::to_owned),
    };
    if serde_json::to_vec(&(source, &op))
        .map_err(|_| FAILED)?
        .len()
        > INPUT
    {
        return Err("REVIEW_TOO_LARGE".into());
    }
    invoke(source, op, cancel)
}

pub fn catalog(source: &Source, cancel: &AtomicBool) -> Result<Vec<Repository>, String> {
    #[cfg(feature = "organizer-changes")]
    if crate::SEALED && matches!(source, Source::Member { .. }) {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        return crate::sealed_changes::catalog(source, cancel);
    }
    invoke(source, Operation::Catalog, cancel)
}

pub fn read(
    source: &Source,
    identity: &str,
    request: ReadRequest,
    cancel: &AtomicBool,
) -> Result<Page, String> {
    #[cfg(feature = "organizer-changes")]
    if crate::SEALED {
        return crate::sealed_changes::read(source, identity, request, cancel);
    }
    invoke(
        source,
        Operation::Read {
            identity: identity.to_owned(),
            request,
        },
        cancel,
    )
}

#[cfg(feature = "primary-logs")]
pub fn primary_log(
    folder: PathBuf,
    query: crate::organizer::primary::Query,
    cancel: &AtomicBool,
) -> Result<crate::organizer::primary::Read, String> {
    invoke(
        &Source::Folder(folder),
        Operation::Primary(Box::new(query)),
        cancel,
    )
}

#[cfg(feature = "primary-logs")]
pub fn primary_seed(grant: &Primary, cancel: &AtomicBool) -> Result<Seed, String> {
    invoke(
        &Source::Folder(grant.path.clone()),
        Operation::PrimarySeed(Box::new(grant.clone())),
        cancel,
    )
}

#[cfg(feature = "primary-logs")]
pub fn primary_proof(grant: &Primary, cancel: &AtomicBool) -> Result<Witness, String> {
    invoke(
        &Source::Folder(grant.path.clone()),
        Operation::PrimaryProof(Box::new(grant.clone())),
        cancel,
    )
}

pub fn family(
    path: PathBuf,
    boundary: Option<PathBuf>,
    cancel: &AtomicBool,
) -> Result<Vec<Checkout>, String> {
    invoke(
        &Source::Folder(path),
        Operation::Family { boundary },
        cancel,
    )
}
#[cfg(windows)]
pub fn find(
    root: PathBuf,
    prior: Option<FinderCursor>,
    expected: Option<String>,
    cancel: &AtomicBool,
) -> Result<FinderBatch, String> {
    invoke(
        &Source::Folder(root),
        Operation::Find { prior, expected },
        cancel,
    )
}

#[cfg(windows)]
pub fn review_direct(
    grant: DirectGrant,
    boundary: Option<PathBuf>,
    cancel: &AtomicBool,
    before_dispatch: impl FnOnce() -> Result<(), String>,
) -> Result<Vec<Checkout>, String> {
    let selected = Source::Folder(grant.item().path.clone());
    invoke_checked(
        &selected,
        Operation::ReviewDirect {
            grant: Box::new(grant),
            boundary,
        },
        cancel,
        before_dispatch,
    )
}

pub fn scan(
    root: PathBuf,
    prior: Option<Cursor>,
    expected: Option<String>,
    cancel: &AtomicBool,
) -> Result<Batch, String> {
    invoke(
        &Source::Folder(root),
        Operation::Scan { prior, expected },
        cancel,
    )
}

pub fn verify(
    root: Option<&(PathBuf, String)>,
    entries: &[Checkout],
    boundary: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if entries.is_empty() || entries.len() > 100 {
        return Err(LIMIT.into());
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    let budget = || {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.to_owned());
        }
        if Instant::now() >= deadline {
            return Err("Review timed out. Select a smaller batch.".to_owned());
        }
        Ok(())
    };
    let Some((path, id)) = root else {
        // All checked rows in a direct review belong to the same family.
        // Compare every selected proposal against one new family snapshot.
        let source = Source::Member {
            id: 0,
            checkout: Box::new(entries[0].clone()),
            boundary: boundary.map(Path::to_owned),
        };
        let fresh: Vec<Checkout> = invoke(&source, Operation::ReviewFamily, cancel)?;
        if !entries.iter().all(|entry| fresh.contains(entry)) {
            return Err("The checkout family changed. Review it again.".into());
        }
        return budget();
    };
    let witness = || -> Result<Vec<String>, String> {
        discovery::verify_root(path, id)?;
        entries
            .iter()
            .map(|entry| discovery::approval_witness(path, entry))
            .collect()
    };
    let before = witness()?;
    // Bound pipe size and recheck the earliest candidates after the last
    // batch. No subset reaches the profile if one grant fails.
    for group in entries.chunks(10) {
        budget()?;
        invoke::<()>(
            &Source::Folder(path.clone()),
            Operation::Verify {
                root_id: Some(id.clone()),
                entries: group.to_vec(),
            },
            cancel,
        )?;
    }
    if witness()? != before {
        return Err("The reviewed folders changed. Start a new search.".into());
    }
    budget()?;
    Ok(())
}

fn verify_entries(root: &Path, root_id: Option<&str>, entries: &[Checkout]) -> Result<(), String> {
    if entries.is_empty() || entries.len() > 10 {
        return Err(LIMIT.into());
    }
    if let Some(id) = root_id {
        discovery::verify_root(root, id)?;
    }
    for entry in entries {
        match (&entry.scope, root_id) {
            (Some(scope), Some(_)) if scope.root.as_os_str() == root.as_os_str() => (),
            (None, None) => (),
            _ => return Err(FAILED.into()),
        }
        Library::verify_registration(entry)?;
    }
    if let Some(id) = root_id {
        discovery::verify_root(root, id)?;
    }
    Ok(())
}

pub(crate) const OFFLINE: &[(&str, &str)] = &[
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_PAGER", "cat"),
    ("GIT_TRACE2", "0"),
    ("GIT_TRACE2_EVENT", "0"),
    ("GIT_TRACE2_PERF", "0"),
];

fn git_path() -> Result<OsString, String> {
    // Discard empty entries, the working directory, user shims and unrelated
    // tools. A missing Git must fail here before the OS tries another lookup.
    let supplied = env::var_os("PATH").ok_or(GIT)?;
    env::split_paths(&supplied)
        .find(|dir| platform::trusted_git(dir))
        .map(PathBuf::into_os_string)
        .ok_or_else(|| GIT.to_string())
}

fn command(home: &Path, mode: &str) -> Result<Command, String> {
    let mut command = Command::new(env::current_exe().map_err(|_| FAILED)?);
    command
        .arg(mode)
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_clear()
        .env("PATH", git_path()?)
        // Core removes explicit Git config paths. Empty HOME + XDG prevent
        // falling back to the user's global settings in that case too.
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("TMPDIR", home)
        .env("LC_ALL", "C")
        .envs(OFFLINE.iter().copied());
    if mode == "--worktree-reader" {
        #[cfg(target_os = "macos")]
        crate::changes::settings::configure(&mut command)?;
        #[cfg(not(target_os = "macos"))]
        return Err(FAILED.into());
    }
    platform::configure(&mut command, home)?;
    Ok(command)
}

fn bytes(input: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| FAILED)?;
    if data.len() > limit {
        return Err(LIMIT.into());
    }
    Ok(data)
}

// A caller may set TMPDIR to a subdirectory of the very checkout we are
// about to read. Refuse before creating even a transient worker home there.
pub(crate) fn check_scratch(path: &Path) -> Result<(), String> {
    for parent in path.ancestors() {
        if parent
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
        {
            return Err(FAILED.into());
        }
        match std::fs::symlink_metadata(parent.join(".git")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(FAILED.into()),
        }
    }
    Ok(())
}

fn invoke<T: DeserializeOwned>(
    source: &Source,
    operation: Operation,
    cancel: &AtomicBool,
) -> Result<T, String> {
    invoke_checked(source, operation, cancel, || Ok(()))
}

fn invoke_checked<T: DeserializeOwned>(
    source: &Source,
    operation: Operation,
    cancel: &AtomicBool,
    before_dispatch: impl FnOnce() -> Result<(), String>,
) -> Result<T, String> {
    let span = crate::timing::Span::start("worker", operation.timing_name());
    let result = dispatch(source, operation, cancel, before_dispatch, &span);
    span.end(match result.as_ref().err().map(String::as_str) {
        None => "ok",
        Some(CANCELLED) => "cancel",
        Some(TIMEOUT_ERROR) => "timeout",
        Some(_) => "error",
    });
    result
}

fn dispatch<T: DeserializeOwned>(
    source: &Source,
    operation: Operation,
    cancel: &AtomicBool,
    before_dispatch: impl FnOnce() -> Result<(), String>,
    span: &crate::timing::Span,
) -> Result<T, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let tracking = matches!(operation, Operation::Track(_));
    let workspace = matches!(operation, Operation::Changes { .. })
        && (matches!(source, Source::Member { boundary: None, .. })
            || cfg!(all(target_os = "macos", feature = "workspace-write-lab")));
    #[cfg(target_os = "macos")]
    let local_scratch =
        workspace || matches!(operation, Operation::Patch(_) | Operation::Statistics(_));
    #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
    let local_scratch = local_scratch || matches!(operation, Operation::FetchReview { .. });
    #[cfg(feature = "primary-logs")]
    let local_scratch = local_scratch
        || matches!(
            operation,
            Operation::Primary(_) | Operation::PrimarySeed(_) | Operation::PrimaryProof(_)
        );
    #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
    let local_scratch = local_scratch
        || matches!(
            operation,
            Operation::Follow {
                action: Action::Stats { .. },
                ..
            }
        );
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    let local_scratch = local_scratch || matches!(operation, Operation::WorkHistory(_));
    let data = serde_json::to_vec(&(source, &operation)).map_err(|_| FAILED)?;
    if data.len() > if tracking { FAMILY_INPUT } else { INPUT } {
        return Err(LIMIT.into());
    }
    // The fixed Work samples use the in-memory reader, never a child
    // process, folder broker, or generic Git operation.
    if crate::SEALED {
        return Err(FAILED.into());
    }
    #[cfg(not(target_os = "macos"))]
    let local_scratch = false;
    let home = scratch(local_scratch)?;
    let mode = if workspace {
        "--worktree-reader"
    } else if tracking {
        "--family-observer"
    } else {
        "--worker"
    };
    let mut cmd = command(home.path(), mode)?;
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    if crate::timing::active() {
        if workspace || !cost::example(source, &operation) {
            return Err(FAILED.into());
        }
        cmd.env(cost::SWITCH, "1");
    }
    let child = cmd.spawn().map_err(|_| FAILED)?;
    span.step("spawn");
    exchange_observed(child, data, cancel, before_dispatch, span)
}

fn scratch(local: bool) -> Result<tempfile::TempDir, String> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let temp = env::temp_dir().canonicalize().map_err(|_| FAILED)?;
    check_scratch(&temp)?;
    if local {
        #[cfg(target_os = "macos")]
        crate::changes::settings::require_local(&temp)?;
        #[cfg(not(target_os = "macos"))]
        return Err(FAILED.into());
    }
    builder
        .prefix("sg-history-")
        .tempdir_in(&temp)
        .map_err(|_| FAILED.into())
}

// Only used after termination, when no further group signal will be sent.
// Let normal cancellations reap locally, including when spawning an I/O
// thread failed. A slow OS teardown must not block the window indefinitely.
fn reap_stopped(mut child: Child) -> Result<(), String> {
    for _ in 0..10 {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(FAILED.into()),
        }
    }
    thread::Builder::new()
        .spawn(move || child.wait())
        .map(|_| ())
        .map_err(|_| FAILED.into())
}

#[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
pub(crate) fn check_objects(mut command: Command, cancel: &AtomicBool) -> Result<bool, String> {
    // Only the read-only integrity scan is interruptible. Never send a
    // timeout signal to a process holding an index or ref transaction.
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    platform::configure(&mut command, Path::new("/usr/bin"))?;
    let mut child = command.spawn().map_err(|_| FAILED)?;
    let tree = platform::Tree::attach(&child)?;
    let start = Instant::now();
    loop {
        let exited = match tree.exited(&mut child) {
            Ok(done) => done,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => false,
            Err(_) => return Err(FAILED.into()),
        };
        let stop = cancel.load(Ordering::Acquire) || start.elapsed() >= TIMEOUT;
        if stop || exited {
            let stopped = tree.stop(exited);
            if !exited {
                if stopped.is_err() {
                    let _ = child.kill();
                }
                reap_stopped(child)?;
                return Err(FAILED.into());
            }
            let done = child.wait().map_err(|_| FAILED)?;
            stopped?;
            return Ok(!stop && done.success());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
fn exchange<T: DeserializeOwned>(
    child: Child,
    data: Vec<u8>,
    cancel: &AtomicBool,
    before_dispatch: impl FnOnce() -> Result<(), String>,
) -> Result<T, String> {
    let span = crate::timing::Span::start("worker", "read");
    exchange_observed(child, data, cancel, before_dispatch, &span)
}

fn exchange_observed<T: DeserializeOwned>(
    mut child: Child,
    data: Vec<u8>,
    cancel: &AtomicBool,
    before_dispatch: impl FnOnce() -> Result<(), String>,
    span: &crate::timing::Span,
) -> Result<T, String> {
    // No request bytes are sent until the whole tree can be stopped.
    let tree = match platform::Tree::attach(&child) {
        Ok(tree) => tree,
        Err(error) => {
            let _ = child.kill();
            reap_stopped(child)?;
            return Err(error);
        }
    };
    // A window can close or a review can expire during process creation.
    // Check at the pipe boundary while the worker is still waiting for input.
    if let Err(reason) = before_dispatch() {
        if tree.stop(false).is_err() {
            let _ = child.kill();
        }
        reap_stopped(child)?;
        return Err(reason);
    }
    let mut input = child.stdin.take().expect("piped stdin");
    let output = child.stdout.take().expect("piped stdout");
    // A descendant can keep either pipe open after the worker has exited.
    // Never tie the deadline to an implicit scope join on an inherited handle.
    let started = Instant::now();
    let writer = thread::Builder::new().spawn(move || input.write_all(&data));
    let reader = thread::Builder::new().spawn(move || bytes(output, cost::pipe_limit()));
    // Dispatch has been scheduled, not necessarily consumed by the child.
    span.step("sent");
    let abort = || {
        if cancel.load(Ordering::Acquire) {
            Some(CANCELLED)
        } else if started.elapsed() >= TIMEOUT {
            Some(TIMEOUT_ERROR)
        } else {
            None
        }
    };
    let pause = Duration::from_millis(5);
    loop {
        let exited = match tree.exited(&mut child) {
            Ok(done) => done,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => false,
            // In particular, ECHILD is not proof that this PID is still ours.
            Err(_) => return Err(FAILED.into()),
        };
        let failure = abort().or_else(|| (writer.is_err() || reader.is_err()).then_some(FAILED));
        if exited || failure.is_some() {
            if exited {
                span.step("exit");
            }
            // A successful worker has no legitimate background work either.
            // Release the group/job before reaping or joining either pipe.
            let stopped = tree.stop(exited);
            if !exited {
                if stopped.is_err() {
                    let _ = child.kill();
                }
                reap_stopped(child)?;
                stopped?;
                return Err(failure.unwrap_or(FAILED).into());
            }
            let status = child.wait().map_err(|_| FAILED)?;
            stopped?;
            if let Some(reason) = failure {
                return Err(reason.into());
            }
            if !status.success() {
                return Err(FAILED.into());
            }
            break;
        }
        thread::sleep(pause);
    }
    let writer = writer.map_err(|_| FAILED)?;
    let reader = reader.map_err(|_| FAILED)?;
    while !writer.is_finished() || !reader.is_finished() {
        if let Some(reason) = abort() {
            return Err(reason.into());
        }
        thread::sleep(pause);
    }
    writer.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
    let response = reader.join().map_err(|_| FAILED)??;
    span.step("pipes");
    if let Some(reason) = abort() {
        return Err(reason.into());
    }
    let response = cost::response(&response, span)?;
    serde_json::from_slice::<Result<T, String>>(response).map_err(|_| FAILED)?
}

fn reply(value: Result<impl Serialize, String>) -> Result<(), String> {
    let response = {
        let _serialization = metrics::start(Kind::Serialize);
        serde_json::to_vec(&value).map_err(|_| FAILED)?
    };
    if response.len() > OUTPUT {
        return Err(LIMIT.into());
    }
    let _output = metrics::start(Kind::Output);
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&response)
        .and_then(|_| stdout.flush())
        .map_err(|_| FAILED.into())
}

pub(crate) fn verify_environment(workspace: bool) -> Result<(), String> {
    let system = workspace && env::var_os("SG_CHANGES_MODE").as_deref() == Some("native".as_ref());
    if OFFLINE.iter().any(|(k, v)| {
        let expected = if system && matches!(*k, "GIT_CONFIG_NOSYSTEM" | "GIT_ATTR_NOSYSTEM") {
            None
        } else {
            Some(std::ffi::OsStr::new(v))
        };
        env::var_os(k).as_deref() != expected
    }) || env::vars_os().any(|(key, _)| {
        let name = key.to_string_lossy().to_ascii_uppercase();
        name.starts_with("GIT_") && !OFFLINE.iter().any(|(allowed, _)| name == *allowed)
    }) || env::var_os("PATH") != Some(git_path()?)
        || (!workspace && env::var_os("HOME") != env::var_os("XDG_CONFIG_HOME"))
        || env::var_os("HOME").is_none()
    {
        return Err(FAILED.into());
    }
    Ok(())
}

// The labs share a reader executable with their GUI, but never accept
// standalone folders, Manager Practice probes or the other lab's grants.
#[cfg(any(feature = "fetch-practice", feature = "workspace-write-lab"))]
fn lab_source(source: &Source, operation: &Operation) -> bool {
    let (path, root) = match (source, operation) {
        (
            Source::Member {
                checkout,
                boundary: Some(root),
                ..
            },
            _,
        ) => (&checkout.path, root),
        (
            Source::Folder(path),
            Operation::Family {
                boundary: Some(root),
            },
        ) if cfg!(feature = "workspace-write-lab") => (path, root),
        _ => return false,
    };
    let Some(base) = root.parent().and_then(Path::parent) else {
        return false;
    };
    if !root.is_absolute() || root.file_name() != Some("repos".as_ref()) {
        return false;
    }
    let (prefix, names): (&str, &[&str]) = if cfg!(feature = "fetch-practice") {
        (
            "fetch-lab/organizer/v1",
            &["atlas", "comet", "beacon", "Atlas Review"],
        )
    } else {
        ("writer-lab/organizer/v1", &["Atlas", "Garden"])
    };
    base.ends_with(prefix)
        && names
            .iter()
            .any(|name| root.join(name).as_os_str() == path.as_os_str())
}

/// Private child path, before GUI initialization. Only reader-owned display
/// errors cross the pipe. Never serialize process diagnostics or OS errors.
pub fn serve(tracking: bool, workspace: bool) -> Result<(), String> {
    let recording = cost::begin(workspace)?;
    {
        let _environment = metrics::start(Kind::Environment);
        verify_environment(workspace)?;
    }
    let input = {
        let _input = metrics::start(Kind::Input);
        bytes(
            io::stdin().lock(),
            if tracking { FAMILY_INPUT } else { INPUT },
        )?
    };
    let (source, operation): (Source, Operation) = {
        let _decode = metrics::start(Kind::Decode);
        serde_json::from_slice(&input).map_err(|_| FAILED)?
    };
    if recording.is_some() && !cost::example(&source, &operation) {
        return Err(FAILED.into());
    }
    {
        let _dispatch = metrics::start(Kind::Dispatch);
        serve_request(tracking, workspace, source, operation)?;
    }
    if let Some(recording) = recording {
        cost::finish(recording)?;
    }
    Ok(())
}

fn serve_request(
    tracking: bool,
    workspace: bool,
    source: Source,
    operation: Operation,
) -> Result<(), String> {
    #[cfg(feature = "primary-logs")]
    if crate::PRIMARY_LOGS {
        use crate::organizer::primary;
        let Source::Folder(path) = &source else {
            return Err(FAILED.into());
        };
        if tracking || workspace {
            return Err(FAILED.into());
        }
        return match operation {
            Operation::Primary(query) => reply(primary::read(path, *query)),
            Operation::PrimarySeed(grant) => reply(primary::seed(path, &grant)),
            Operation::PrimaryProof(grant) => reply(primary::proof(path, &grant)),
            _ => Err(FAILED.into()),
        };
    }
    #[cfg(any(feature = "fetch-practice", feature = "workspace-write-lab"))]
    if !lab_source(&source, &operation) {
        return Err(FAILED.into());
    }
    if workspace {
        // Keep global Git settings out of every other request, especially
        // the isolated index preview. A path from a folder probe is no grant.
        #[cfg(target_os = "macos")]
        if let (
            Source::Member {
                id,
                checkout,
                boundary,
            },
            Operation::Changes { request },
        ) = (&source, operation)
        {
            if cfg!(feature = "workspace-write-lab") != boundary.is_some() {
                return Err(FAILED.into());
            }
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            {
                let root = boundary.as_ref().ok_or(FAILED)?;
                let profile = root.parent().ok_or(FAILED)?.join("profile");
                crate::writer::validate_location(&profile, checkout)?;
                if root.file_name() != Some("repos".as_ref()) {
                    return Err(FAILED.into());
                }
            }
            return reply(crate::changes::workspace(
                checkout,
                *id,
                request,
                boundary.as_deref(),
            ));
        }
        return Err(FAILED.into());
    }
    if tracking != matches!(operation, Operation::Track(_)) {
        return Err(FAILED.into());
    }
    // Ordinary Organizer probes cannot borrow an experimental worker.
    #[cfg(target_os = "macos")]
    if crate::ISOLATED_LAB
        && matches!(
            operation,
            Operation::Patch(_)
                | Operation::Statistics(_)
                | Operation::Preview { .. }
                | Operation::Changes { .. }
                | Operation::Scan { .. }
        )
    {
        return Err(FAILED.into());
    }
    match operation {
        #[cfg(all(target_os = "macos", feature = "manager-branches"))]
        Operation::Branches(plan) => reply(plan.read(&source)),
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        Operation::WorkHistory(query) => reply(crate::writer::history::read_proof(&source, *query)),
        #[cfg(target_os = "macos")]
        Operation::Patch(plan) => {
            let anchor = plan.anchor();
            check_committed_example(&source, anchor)?;
            reply(
                bound(&source, anchor.repo, &anchor.identity)
                    .and_then(|library| crate::patch_export::inspect(&library, *plan)),
            )
        }
        #[cfg(target_os = "macos")]
        Operation::Statistics(plan) => {
            let anchor = &plan.anchor;
            check_committed_example(&source, anchor)?;
            reply(
                bound(&source, anchor.repo, &anchor.identity)
                    .and_then(|library| crate::revision::statistics::inspect(&library, *plan)),
            )
        }
        #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
        Operation::Selected { rows, comparison } => {
            let action = comparison.map_or(Action::Files, Action::Diff);
            inspect_rows(&source, Feed::Pinned, &rows, action)
        }
        #[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
        Operation::Follow { rows, action } => inspect_rows(&source, Feed::Follow, &rows, action),
        Operation::Union { rows, action } => {
            if !crate::STANDARD_ORGANIZER
                || !cfg!(any(target_os = "macos", windows))
                || matches!(
                    &source,
                    Source::Member {
                        boundary: Some(_),
                        ..
                    }
                )
                || matches!(action, Action::Stats { .. })
            {
                return Err(FAILED.into());
            }
            reply((|| {
                if !(2..=super_git_core::git::log::files::selected::MAX_COMMITS)
                    .contains(&rows.len())
                {
                    return Err(FAILED.to_owned());
                }
                let first = &rows[0];
                let library = bound(&source, first.repo, &first.identity)?;
                selected::inspect_union(&library, &rows, action)
            })())
        }
        Operation::Revision { anchor, action } => {
            if matches!(action, crate::revision::Action::Paths)
                && (!crate::STANDARD_ORGANIZER
                    || matches!(
                        source,
                        Source::Member {
                            boundary: Some(_),
                            ..
                        }
                    ))
            {
                return Err(FAILED.into());
            }
            let identity = anchor.identity.clone();
            // Revision inspection owns the final member check. Return
            // directly without doing more work on the checkout.
            reply(
                bound(&source, anchor.repo, &identity)
                    .and_then(|lib| crate::revision::inspect(&lib, &identity, *anchor, action)),
            )
        }
        Operation::Signals { anchor, action } => {
            let row = &anchor.row;
            let identity = row.identity.clone();
            reply(
                bound(&source, row.repo, &identity)
                    .and_then(|lib| crate::signals::inspect(&lib, &identity, *anchor, action)),
            )
        }
        Operation::Link(check) => {
            let Source::Member { id, checkout, .. } = &source else {
                return Err(FAILED.into());
            };
            if *id != check.repo {
                return Err(FAILED.into());
            }
            check.accepts(checkout)?;
            reply(
                bound(&source, *id, &checkout.identity)
                    .and_then(|lib| crate::links::inspect(&lib, *check)),
            )
        }
        Operation::Track(query) => {
            let Source::Member {
                checkout, boundary, ..
            } = &source
            else {
                return Err(FAILED.into());
            };
            reply(crate::tracking::inspect(
                checkout,
                *query,
                boundary.as_deref(),
            ))
        }
        #[cfg(all(target_os = "macos", not(feature = "workspace-write-lab")))]
        Operation::FetchReview { others } => {
            if crate::ISOLATED_LAB {
                return Err(FAILED.into());
            }
            let Source::Member {
                id,
                checkout,
                boundary: None,
            } = source
            else {
                return Err(FAILED.into());
            };
            if others.len() >= 4 {
                return Err(FAILED.into());
            }
            let mut members = vec![crate::fetch::Member {
                repo: id,
                checkout: *checkout,
            }];
            members.extend(others);
            reply(Ok(crate::fetch::offline(&members)))
        }
        Operation::Overview => {
            let Source::Member { id, checkout, .. } = &source else {
                return Err(FAILED.into());
            };
            if !cfg!(target_os = "macos") {
                return Err(FAILED.into());
            }
            reply(
                bound(&source, *id, &checkout.identity)
                    .and_then(|lib| crate::overview::inspect(&lib, *id)),
            )
        }
        Operation::Preview { request, message } => {
            reply(sample_library(&source).and_then(|(library, pin)| {
                let preview = crate::preview::inspect(&library, &pin, request, message.as_deref())?;
                library.location(pin.id)?;
                Ok(preview)
            }))
        }
        Operation::Changes { request } => reply(compare_sample(&source, request)),
        #[cfg(feature = "primary-logs")]
        Operation::Primary(_) | Operation::PrimarySeed(_) | Operation::PrimaryProof(_) => {
            Err(FAILED.into())
        }
        Operation::Catalog => reply(
            match source {
                Source::Practice(root) => Library::practice(&root),
                Source::Folder(path) => Library::folder(&path),
                Source::Member {
                    id,
                    checkout,
                    boundary,
                } => Library::checkout_bound(&checkout, id, boundary.as_deref()).and_then(|lib| {
                    if lib.location(id)?.identity != checkout.identity {
                        return Err(FAILED.into());
                    }
                    Ok(lib)
                }),
            }
            .map(|lib| lib.catalog()),
        ),
        Operation::Read { identity, request } => reply(
            bound(&source, request.repo, &identity)
                .and_then(|lib| lib.read_bound(request, &identity)),
        ),
        Operation::ReviewFamily => match source {
            Source::Member {
                checkout, boundary, ..
            } => reply(Library::review_family(&checkout, boundary.as_deref())),
            _ => Err(FAILED.into()),
        },
        Operation::Family { boundary } => reply(Library::preview_family(
            selected_path(&source)?,
            boundary.as_deref(),
        )),
        #[cfg(windows)]
        Operation::Find { prior, expected } => {
            let root = selected_path(&source)?;
            reply(discovery::windows::scan(
                root,
                prior.as_ref(),
                expected.as_deref(),
            ))
        }
        #[cfg(windows)]
        Operation::ReviewDirect { grant, boundary } => {
            if selected_path(&source)?.as_os_str() != grant.item().path.as_os_str() {
                return Err(FAILED.into());
            }
            reply(discovery::windows::review_direct(
                *grant,
                boundary.as_deref(),
            ))
        }
        Operation::Scan { prior, expected } => {
            let root = selected_path(&source)?;
            reply(match expected {
                Some(id) if prior.is_none() => discovery::scan_saved(root, &id),
                None => discovery::scan(root, prior.as_ref()),
                _ => Err(FAILED.into()),
            })
        }
        Operation::Verify { root_id, entries } => reply(verify_entries(
            selected_path(&source)?,
            root_id.as_deref(),
            &entries,
        )),
    }
}

#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
fn inspect_rows(
    source: &Source,
    feed: Feed,
    rows: &[crate::revision::Anchor],
    action: Action,
) -> Result<(), String> {
    feed.validate(rows.len())?;
    let first = rows.first().ok_or(FAILED)?;
    if let Action::Stats { parent, .. } = &action {
        if crate::ISOLATED_LAB
            || feed != Feed::Follow
            || rows.len() != 1
            || !matches!(parent, None | Some(1))
        {
            return Err(FAILED.into());
        }
        check_committed_example(source, first)?;
    } else {
        match source {
            Source::Practice(_) => {}
            Source::Member {
                checkout,
                boundary: Some(root),
                ..
            } if practice_boundary(root)
                && checkout.path.starts_with(root)
                && checkout.git_dir.starts_with(root)
                && checkout
                    .scope
                    .as_ref()
                    .is_none_or(|s| s.root.starts_with(root)) => {}
            _ => return Err(FAILED.into()),
        }
    }
    let library = bound(source, first.repo, &first.identity)?;
    reply(selected::inspect(&library, rows, feed, action))
}

fn selected_path(source: &Source) -> Result<&Path, String> {
    if let Source::Folder(path) = source {
        Ok(path)
    } else {
        Err(FAILED.into())
    }
}

fn bound(source: &Source, repo: usize, identity: &str) -> Result<Library, String> {
    match source {
        Source::Practice(root) => Library::practice_member(root, repo, identity),
        Source::Folder(path) if repo == 0 => Library::folder_bound(path, identity),
        Source::Member {
            id,
            checkout,
            boundary,
        } if *id == repo && identity == checkout.identity => {
            Library::checkout_bound(checkout, repo, boundary.as_deref())
        }
        _ => Err(FAILED.into()),
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::process::{kill_process_group, waitid, Pid, Signal, WaitId, WaitIdOptions};
    use std::os::unix::process::CommandExt;

    pub fn trusted_git(dir: &Path) -> bool {
        let Some(root) = dir.to_str().and_then(|path| match path {
            "/opt/homebrew/bin" => Some("/opt/homebrew/Cellar/git"),
            "/usr/local/bin" => Some("/usr/local/Cellar/git"),
            "/usr/bin" | "/Library/Developer/CommandLineTools/usr/bin" => Some(path),
            _ => None,
        }) else {
            return false;
        };
        dir.join("git")
            .canonicalize()
            .is_ok_and(|path| path.starts_with(root) && path.is_file())
    }

    pub fn configure(command: &mut Command, _: &Path) -> Result<(), String> {
        command.process_group(0);
        Ok(())
    }

    pub struct Tree(Pid);

    impl Tree {
        pub fn attach(child: &Child) -> Result<Self, String> {
            Ok(Self(Pid::from_child(child)))
        }

        pub fn exited(&self, _: &mut Child) -> io::Result<bool> {
            // Child::try_wait would reap the leader, releasing its numeric
            // PID before we can safely address the private process group.
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            Ok(waitid(WaitId::Pid(self.0), options)?.is_some())
        }

        pub fn stop(self, _exited: bool) -> Result<(), String> {
            match kill_process_group(self.0, Signal::KILL) {
                // The unreaped leader can already be the only group member.
                Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
                // Darwin can also return EPERM for a group containing only
                // its zombie leader. Never excuse this for a live worker.
                // Success still requires a clean exit and complete pipes.
                #[cfg(target_os = "macos")]
                Err(rustix::io::Errno::PERM) if _exited => Ok(()),
                Err(_) => Err(FAILED.into()),
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    pub fn trusted_git(dir: &Path) -> bool {
        let Some(name) = dir.to_str() else {
            return false;
        };
        if ![
            r"C:\Program Files\Git\cmd",
            r"C:\Program Files\Git\bin",
            r"C:\Program Files (x86)\Git\cmd",
            r"C:\Program Files (x86)\Git\bin",
        ]
        .iter()
        .any(|entry| name.eq_ignore_ascii_case(entry))
        {
            return false;
        }
        let git = dir.join("git.exe");
        git.is_file()
            && git.canonicalize().is_ok_and(|resolved| {
                resolved.to_str().is_some_and(|path| {
                    path.eq_ignore_ascii_case(&format!(r"\\?\{}", git.display()))
                })
            })
    }

    pub fn configure(command: &mut Command, home: &Path) -> Result<(), String> {
        // The executable directory may precede PATH in Windows lookup.
        let exe = env::current_exe().map_err(|_| FAILED)?;
        if exe
            .with_file_name("git.exe")
            .try_exists()
            .map_err(|_| FAILED)?
        {
            return Err(FAILED.into());
        }
        let system = env::var_os("SystemRoot").ok_or(FAILED)?;
        if !system
            .to_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(r"C:\Windows"))
        {
            return Err(FAILED.into());
        }
        command
            .creation_flags(CREATE_NO_WINDOW)
            .env("SystemRoot", system)
            .env("NoDefaultCurrentDirectoryInExePath", "1")
            .env("USERPROFILE", home)
            .env("TEMP", home)
            .env("TMP", home);
        Ok(())
    }

    pub struct Tree(OwnedHandle);

    impl Tree {
        pub fn attach(child: &Child) -> Result<Self, String> {
            // SAFETY: no inherited job handle or name; OwnedHandle is the
            // sole owner. All structures and handles outlive these calls.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return Err(FAILED.into());
                }
                let job = OwnedHandle::from_raw_handle(handle);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of_val(&limits) as u32,
                ) == 0
                    || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
                {
                    return Err(FAILED.into());
                }
                Ok(Self(job))
            }
        }

        pub fn exited(&self, child: &mut Child) -> io::Result<bool> {
            // The owned job handle does not depend on a numeric PID.
            Ok(child.try_wait()?.is_some())
        }

        pub fn stop(self, _exited: bool) -> Result<(), String> {
            // Consuming the last job handle also applies KILL_ON_JOB_CLOSE
            // before any wait on inherited pipes, even if termination fails.
            // SAFETY: the owned job stays open for the entire call.
            if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
                return Err(FAILED.into());
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_pipe_limit_and_oversize_rejection() {
        assert_eq!(bytes(&b"abc"[..], 3).unwrap(), b"abc");
        assert_eq!(bytes(&b"abcd"[..], 3).unwrap_err(), LIMIT);
        let source = Source::Folder(PathBuf::from("x".repeat(INPUT)));
        assert_eq!(
            catalog(&source, &AtomicBool::new(false)).unwrap_err(),
            LIMIT
        );
    }

    #[test]
    fn full_family_has_a_separate_bounded_pipe() {
        let member = Checkout {
            name: "Map".into(),
            main: false,
            scope: None,
            branch: "main".into(),
            path: PathBuf::from("w".repeat(220)),
            git_dir: PathBuf::from("d".repeat(220)),
            member_id: "m".repeat(71),
            identity: "i".repeat(64),
            instance: "n".repeat(71),
            family: "f".repeat(71),
        };
        let operation = Operation::Track(Box::new(crate::tracking::Request::Preview {
            registered: vec![member; 100],
        }));
        let batch = serde_json::to_vec(&operation).unwrap();
        assert!(batch.len() > INPUT);
        assert!(bytes(batch.as_slice(), INPUT).is_err());
        assert_eq!(bytes(batch.as_slice(), FAMILY_INPUT).unwrap(), batch);
        assert!(bytes(&vec![0; FAMILY_INPUT + 1][..], FAMILY_INPUT).is_err());
    }

    #[test]
    fn cancellation_precedes_worker_launch() {
        let source = Source::Practice(PathBuf::new());
        assert_eq!(
            catalog(&source, &AtomicBool::new(true)).unwrap_err(),
            CANCELLED
        );
    }

    #[test]
    fn no_relative_path_or_tool_shims() {
        for entry in ["", ".", "..", "bin", "/tmp/bin", "git", r"C:\Tools\Git\cmd"] {
            assert!(!platform::trusted_git(Path::new(entry)));
        }
    }
    #[test]
    fn temporary_home_cannot_live_under_a_checkout() {
        let temp = tempfile::tempdir().unwrap();
        let child = temp.path().join("nested");
        std::fs::create_dir(&child).unwrap();
        std::fs::write(temp.path().join(".git"), "invalid").unwrap();
        assert!(check_scratch(&child).is_err());
    }

    #[test]
    fn expired_at_dispatch_releases_worker_without_sending_a_grant() {
        const CHILD: &str = "SG_WAIT_FOR_GRANT";
        if env::var_os(CHILD).is_some() {
            let mut input = Vec::new();
            io::stdin().read_to_end(&mut input).unwrap();
            if !input.is_empty() {
                std::fs::File::create_new("received").unwrap();
            }
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "worker::tests::expired_at_dispatch_releases_worker_without_sending_a_grant",
            ])
            .env(CHILD, "1")
            .current_dir(home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        platform::configure(&mut command, home.path()).unwrap();
        let child = command.spawn().unwrap();
        let result: Result<String, _> =
            exchange(child, b"grant".to_vec(), &AtomicBool::new(false), || {
                Err("expired".into())
            });
        assert_eq!(result.unwrap_err(), "expired");
        assert!(!home.path().join("received").exists());
    }

    #[test]
    fn cancel_live_worker() {
        // This copy of the test binary serves as a deliberately stalled
        // child. No Git operation or pre-existing process is involved.
        const CHILD: &str = "SUPER_GIT_LOG_TEST_CHILD";
        if env::var_os(CHILD).is_some() {
            thread::sleep(Duration::from_secs(10));
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "worker::tests::cancel_live_worker"])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        platform::configure(&mut command, home.path()).unwrap();
        let child = command.spawn().unwrap();
        let token = AtomicBool::new(false);
        let start = Instant::now();
        thread::scope(|threads| {
            threads.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                token.store(true, Ordering::Release);
            });
            let result: Result<String, _> = exchange(child, vec![0; INPUT], &token, || Ok(()));
            assert_eq!(result.unwrap_err(), CANCELLED);
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn normal_worker_with_no_descendant_returns_its_reply() {
        let home = tempfile::tempdir().unwrap();
        let mut command = Command::new("/usr/bin/printf");
        command
            .arg(r#"{"Ok":"ready"}"#)
            .current_dir(home.path())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        platform::configure(&mut command, home.path()).unwrap();
        let child = command.spawn().unwrap();
        let reply: String = exchange(child, vec![], &AtomicBool::new(false), || Ok(())).unwrap();
        assert_eq!(reply, "ready");
    }

    #[test]
    fn failed_worker_cannot_leave_a_pipe_holder() {
        // All three processes are copies of this test. The descendant owns
        // stdout, even though the worker that created it has already exited.
        const ROLE: &str = "SUPER_GIT_TEST_PIPE_HOLDER";
        let mut command = Command::new(env::current_exe().unwrap());
        command.args([
            "--exact",
            "worker::tests::failed_worker_cannot_leave_a_pipe_holder",
        ]);
        match env::var(ROLE).as_deref() {
            Ok("worker") => {
                // As in serve(), wait for the host to install the job before
                // allowing a descendant to inherit either pipe.
                let mut data = Vec::new();
                io::stdin().read_to_end(&mut data).unwrap();
                assert_eq!(data, b"start");
                let mut sleeper = command
                    .env(ROLE, "descendant")
                    .stdin(Stdio::null())
                    .stdout(Stdio::inherit())
                    .spawn()
                    .unwrap();
                let start = Instant::now();
                while !Path::new("ready").exists() {
                    assert!(start.elapsed() < Duration::from_secs(5));
                    assert!(sleeper.try_wait().unwrap().is_none());
                    thread::sleep(Duration::from_millis(5));
                }
                std::process::exit(7);
            }
            Ok("descendant") => {
                std::fs::File::create_new("ready").unwrap();
                thread::sleep(Duration::from_millis(1000));
                std::fs::File::create_new("survived").unwrap();
                std::process::exit(0);
            }
            _ => {}
        }
        let home = tempfile::tempdir().unwrap();
        command
            .current_dir(home.path())
            .env(ROLE, "worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        platform::configure(&mut command, home.path()).unwrap();
        let child = command.spawn().unwrap();
        let result: Result<String, _> =
            exchange(child, b"start".to_vec(), &AtomicBool::new(false), || Ok(()));
        assert_eq!(result.unwrap_err(), FAILED);
        assert!(home.path().join("ready").exists());
        // Returning an error early without stopping the descendant would
        // appear just as fast. Give it time to produce the independent marker.
        thread::sleep(Duration::from_millis(1150));
        assert!(!home.path().join("survived").exists());
    }
}
