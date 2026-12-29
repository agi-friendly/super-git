//! The renderer selects rows. Native grants retain the exact checkout,
//! snapshot, raw Git path tokens and parent comparisons between reads.
use crate::reader::{Library, ReadRequest};
use serde::{Deserialize, Serialize};
use super_git_core::git::command::metrics::{self, Kind};
use super_git_core::git::log::files::blame::{range_trace, BlameRequest, LineRange};
use super_git_core::git::{
    local_commit::history,
    log::{files, refs},
};

mod blame;
#[cfg(target_os = "macos")]
pub mod statistics;
#[cfg(test)]
mod tests;
mod viewer;
pub use viewer::{Reply, Viewer};

const INVALID: &str = "Reopen the selected commit from a current log.";
const CHANGED: &str = "The checkout or history changed. Reload the log and try again.";
const UNAVAILABLE: &str =
    "Cannot verify the local snapshot or comparison. Reload the log or choose a smaller path.";
const DETAILS: &str =
    "Details unavailable. Verify the full parents and UTF-8 metadata and patch within 1 MiB.";

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Open {
        ticket: String,
        row: usize,
        mode: Mode,
    },
    Browse {
        ticket: String,
        index: usize,
    },
    Ancestor {
        ticket: String,
        depth: usize,
    },
    History {
        ticket: String,
        index: Option<usize>,
    },
    Blame {
        ticket: String,
        #[serde(deserialize_with = "Option::deserialize")]
        range: Option<LineRange>,
    },
    Trace {
        ticket: String,
        range: LineRange,
    },
    Compare {
        ticket: String,
        index: usize,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Details,
    Files,
    Head,
}

// Only native navigation and the isolated worker may construct these types.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub repo: usize,
    pub identity: String,
    pub scope: String,
    pub snapshot: String,
    pub offset: usize,
    pub selection: String,
    pub branch: Option<String>,
    pub head: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Action {
    Details,
    Head,
    Tree(String),
    Blob(String),
    Blame {
        token: String,
        range: Option<LineRange>,
    },
    Trace {
        token: String,
        range: LineRange,
    },
    History(String),
    Diff {
        token: String,
        revision: String,
        parent: Option<String>,
    },
}

impl Action {
    fn token(&self) -> &str {
        match self {
            Self::Details | Self::Head => "",
            Self::Tree(token)
            | Self::Blob(token)
            | Self::Blame { token, .. }
            | Self::Trace { token, .. }
            | Self::History(token)
            | Self::Diff { token, .. } => token,
        }
    }
}

pub struct Plan {
    pub anchor: Anchor,
    pub action: Action,
    previous: String,
    #[cfg(target_os = "macos")]
    details_row: Option<(String, usize)>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Output {
    anchor: Anchor,
    action: Action,
    source: String,
    snapshot: String,
    body: Body,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
enum Body {
    Details(Details),
    Files(Files),
    Blame(Box<blame::WorkerOutput>),
    Trace(Box<range_trace::Trace>),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Details {
    sha: String,
    subject: String,
    message: String,
    author: String,
    date: String,
    parents: Vec<String>,
    tree: String,
    files: Vec<ChangedFile>,
    patch: String,
    verified: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ChangedFile {
    status: String,
    path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Files {
    selection: String,
    token: String,
    entries: Vec<Node>,
    #[serde(flatten)]
    preview: Preview,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Node {
    token: String,
    #[serde(flatten)]
    display: Entry,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Entry {
    name: String,
    mode: String,
    kind: String,
    oid: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Preview {
    #[serde(default)]
    trace_available: bool,
    #[serde(default)]
    blame_available: bool,
    label: String,
    history: Vec<Change>,
    text: Option<String>,
    size: Option<u64>,
    notice: Option<String>,
    partial: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Change {
    revision: String,
    parent: Option<String>,
    parent_number: Option<usize>,
    parent_count: usize,
    subject: String,
    status: String,
    label: String,
    previous_label: Option<String>,
}

pub fn inspect(
    library: &Library,
    identity: &str,
    anchor: Anchor,
    action: Action,
) -> Result<Output, String> {
    inspect_with_probe(library, identity, anchor, action, || {})
}

// One fresh pair of location checks surrounds every revision operation.
// Do not reuse either observation for a second action, even on the same
// Library. The core separately verifies row membership and object evidence.
fn inspect_with_probe(
    library: &Library,
    identity: &str,
    anchor: Anchor,
    action: Action,
    before_postflight: impl FnOnce(),
) -> Result<Output, String> {
    if identity.is_empty() || anchor.identity != identity {
        return Err(CHANGED.into());
    }
    let checkout = library.location(anchor.repo)?;
    if checkout.identity != identity {
        return Err(CHANGED.into());
    }
    let scope = ReadRequest {
        repo: anchor.repo,
        scope: anchor.scope.clone(),
        snapshot: Some(anchor.snapshot.clone()),
        offset: anchor.offset,
        mode: "window".into(),
    }
    .checked_scope()?;
    let mut query = refs::RefRequest {
        path: checkout.path,
        git_dir: checkout.git_dir,
        family: checkout.family,
        instance: checkout.instance,
        head: anchor.head.clone(),
        branch: anchor.branch.clone(),
        scope,
        offset: anchor.offset,
        selection: Some(anchor.selection.clone()),
    };

    let mut snapshot = anchor.snapshot.clone();
    let body = if let Action::Blame { token, range } = &action {
        if token.is_empty() {
            return Err(CHANGED.into());
        }
        let result = files::blame::inspect(BlameRequest {
            query,
            member_id: checkout.member_id.clone(),
            token: token.clone(),
            range: *range,
        })
        .map_err(|_| UNAVAILABLE)?;
        Body::Blame(Box::new(blame::WorkerOutput {
            anchor: anchor.clone(),
            result,
        }))
    } else if let Action::Trace { token, range } = &action {
        if !library.trace_example(anchor.repo) {
            return Err(INVALID.into());
        }
        let trace = range_trace::inspect(range_trace::TraceRequest {
            query,
            member_id: checkout.member_id.clone(),
            token: token.clone(),
            range: *range,
        })
        .map_err(|_| UNAVAILABLE)?;
        Body::Trace(Box::new(trace))
    } else if matches!(action, Action::Details) {
        Body::Details(details(query)?)
    } else {
        if matches!(action, Action::Head) {
            // A viewed remote ref is not the checkout's HEAD. Resolve the
            // checkout once and freeze that separate scope for later reads.
            check_row(&query)?;
            let head = query.head.as_ref().ok_or(INVALID)?;
            query.scope = refs::Scope {
                kind: "head".into(),
                name: None,
                snapshot: None,
            };
            query.offset = 0;
            query.selection = None;
            let page = refs::read(query.clone()).map_err(|_| CHANGED)?;
            if page.commits.first().map(|row| &row.sha) != Some(head) {
                return Err(CHANGED.into());
            }
            snapshot = page.snapshot;
            query.scope.snapshot = Some(snapshot.clone());
            query.selection = Some(head.clone());
        }
        let mut files = files_at(query, &checkout.member_id, &action)?;
        // A linked worktree can display its own committed text. The blame
        // engine currently requires the primary object directory.
        files.preview.blame_available = checkout.main && matches!(action, Action::Blob(_));
        files.preview.trace_available =
            files.preview.blame_available && library.trace_example(anchor.repo);
        Body::Files(files)
    };
    before_postflight();
    let after = library.location(anchor.repo)?;
    if after.identity != identity || after.member_id != checkout.member_id {
        return Err(CHANGED.into());
    }
    Ok(Output {
        anchor,
        action,
        source: after.name,
        snapshot,
        body,
    })
}

fn check_row(query: &refs::RefRequest) -> Result<(), String> {
    let _phase = metrics::start(Kind::RowProof);
    let mut check = query.clone();
    check.selection = None;
    let page = refs::read(check).map_err(|_| CHANGED)?;
    if query.scope.snapshot.as_ref() != Some(&page.snapshot)
        || !page
            .commits
            .iter()
            .any(|row| Some(&row.sha) == query.selection.as_ref())
    {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn details(query: refs::RefRequest) -> Result<Details, String> {
    let result = if query.scope.kind == "head" {
        // The HEAD history reader establishes reachability. This viewer
        // additionally needs the exact page to survive the inspection.
        check_row(&query)?;
        let result = history::inspect(history::HistoryRequest {
            path: query.path.clone(),
            git_dir: query.git_dir.clone(),
            family: query.family.clone(),
            instance: query.instance.clone(),
            sha: query.selection.clone().ok_or(INVALID)?,
            proof: None,
        })
        .map_err(|_| DETAILS)?;
        check_row(&query)?;
        result
    } else {
        history::ref_detail::inspect(query).map_err(|_| DETAILS)?
    };
    display_data(result)
}

fn files_at(query: refs::RefRequest, member: &str, action: &Action) -> Result<Files, String> {
    let kind = match action {
        Action::Details | Action::Blame { .. } | Action::Trace { .. } => return Err(INVALID.into()),
        Action::Head | Action::Tree(_) => "tree",
        Action::Blob(_) => "blob",
        Action::History(_) => "history",
        Action::Diff { .. } => "diff",
    };
    let query = serde_json::to_value(query).map_err(|_| INVALID)?;
    let mut input = serde_json::json!({
        "query": query,
        "member_id": member,
        "action": kind,
        "token": action.token(),
    });
    if let Action::Diff {
        revision, parent, ..
    } = action
    {
        input["revision"] = revision.clone().into();
        input["parent"] = parent.clone().into();
    }
    let request = serde_json::from_value(input).map_err(|_| INVALID)?;
    display_data(files::inspect(request).map_err(|_| UNAVAILABLE)?)
}

// The private core DTOs are serialize-only. Bound the encoded size too:
// control characters can expand considerably when encoded for the pipe.
fn display_data<T: serde::de::DeserializeOwned>(value: impl Serialize) -> Result<T, String> {
    let bytes = serde_json::to_vec(&value).map_err(|_| UNAVAILABLE)?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("This preview exceeds the desktop reader limit.".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE.into())
}
