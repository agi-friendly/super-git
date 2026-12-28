//! Resolve a saved, explicit commit reference against one local checkout.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use super::refs::{self, RefRequest, Scope};
use super::{bounded_read, full_id, invalid, read_log, LogRequest};
use crate::git::command::{trace::TraceCommand, Git};
use crate::{Result, SuperGitError};

#[cfg(all(test, unix))]
mod tests;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocateRequest {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub sha: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LocateState {
    Available,
    MissingCheckout,
    IdentityChanged,
    MissingCommit,
    OutsideHistory,
    InvalidId,
}

#[derive(Debug, Serialize)]
pub struct LocateResult {
    pub state: LocateState,
    pub subject: Option<String>,
    pub head: Option<String>,
    pub branch: Option<String>,
}

impl LocateResult {
    fn unavailable(state: LocateState) -> Self {
        Self {
            state,
            subject: None,
            head: None,
            branch: None,
        }
    }
}

enum Checkout {
    Ready {
        head: Option<String>,
        branch: Option<String>,
    },
    Unavailable(LocateState),
}

fn checkout(request: &LocateRequest) -> Result<Checkout> {
    use Checkout::Unavailable;
    use LocateState::{IdentityChanged, MissingCheckout};

    if !request.path.is_absolute() || !request.git_dir.is_absolute() {
        return Ok(Unavailable(IdentityChanged));
    }
    // Discover the actual root before comparing identities. A vanished nested
    // repository can leave a folder where Git now discovers an ancestor.
    let page = match read_log(LogRequest {
        path: request.path.clone(),
        family: None,
        git_dir: None,
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    }) {
        Ok(page) => page,
        Err(SuperGitError::PathDoesNotExist(_) | SuperGitError::PathIsNotDirectory(_)) => {
            return Ok(Unavailable(MissingCheckout));
        }
        Err(SuperGitError::GitCommandFailed { .. })
            if !request.path.join(".git").try_exists()? || !request.git_dir.try_exists()? =>
        {
            return Ok(Unavailable(MissingCheckout));
        }
        Err(error) => return Err(error),
    };
    if page.instance.is_empty() {
        return Err(invalid("Local repository identity is unavailable on this platform.").into());
    }
    if page.path != request.path
        || page.git_dir != request.git_dir
        || page.family != request.family
        || page.instance != request.instance
    {
        return Ok(Unavailable(IdentityChanged));
    }
    Ok(Checkout::Ready {
        head: page.head,
        branch: page.branch,
    })
}

pub fn locate(request: LocateRequest) -> Result<LocateResult> {
    if !full_id(&request.sha) {
        return Ok(LocateResult::unavailable(LocateState::InvalidId));
    }
    let (head, branch) = match checkout(&request)? {
        Checkout::Unavailable(state) => return Ok(LocateResult::unavailable(state)),
        Checkout::Ready { head, branch } => (head, branch),
    };
    let git = Git::default();
    let boundary = refs::graph_boundary(&git, &request.path)?;
    let length = match &head {
        Some(oid) => oid.len(),
        None => match git
            .run_in(
                &request.path,
                [
                    "--no-lazy-fetch",
                    "rev-parse",
                    "--show-object-format=storage",
                ],
            )?
            .stdout
            .trim()
        {
            "sha1" => 40,
            "sha256" => 64,
            _ => return Err(invalid("Unsupported Git object format.").into()),
        },
    };
    let sha = request.sha.to_ascii_lowercase();
    let state = if sha.len() == length {
        verify_commit(&git, &request.path, &sha, head.as_deref())?
    } else {
        LocateState::InvalidId
    };
    let subject = if state == LocateState::Available {
        Some(read_subject(&git, &request.path, &sha)?)
    } else {
        None
    };
    recheck(
        &request,
        boundary,
        LocateResult {
            state,
            subject,
            head,
            branch,
        },
    )
}

fn read_subject(git: &Git, path: &Path, sha: &str) -> Result<String> {
    let log = bounded_read(
        git,
        path,
        &[
            "log",
            "--no-walk",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--no-decorate",
            "--no-patch",
            "--encoding=UTF-8",
            "--format=%H%x00%s",
            sha,
            "--",
        ],
    )?;
    let log = std::str::from_utf8(&log).map_err(|_| invalid("Non-UTF-8 commit subject."))?;
    let line = log.strip_suffix('\n').unwrap_or(log);
    let (actual, subject) = line
        .split_once('\0')
        .ok_or_else(|| invalid("Incomplete commit record."))?;
    if actual != sha {
        return Err(invalid("Git resolved a different commit.").into());
    }
    Ok(subject.to_owned())
}

// Links retain a scope name, never an old page approval. Rediscover the
// checkout and require current reachability even when HEAD contains the ID.
pub fn locate_ref(request: LocateRequest, scope: Scope) -> Result<LocateResult> {
    if !matches!(scope.kind.as_str(), "ref" | "all") || scope.snapshot.is_some() {
        return Err(
            invalid("A saved link requires a named or combined scope without a snapshot.").into(),
        );
    }
    // Reuse the ordinary checkout, instance, object type and ID checks.
    // OutsideHistory here means only that HEAD cannot reach the commit.
    let mut result = locate(request.clone())?;
    if !matches!(
        result.state,
        LocateState::Available | LocateState::OutsideHistory
    ) {
        return Ok(result);
    }
    let sha = request.sha.to_ascii_lowercase();
    let mut query = RefRequest {
        path: request.path,
        git_dir: request.git_dir,
        family: request.family,
        instance: request.instance,
        head: result.head.clone(),
        branch: result.branch.clone(),
        scope,
        offset: 0,
        selection: Some(sha.clone()),
    };
    let page = refs::read(query.clone())?;
    if !page.selection_available {
        result.state = LocateState::OutsideHistory;
        result.subject = None;
    } else if result.state == LocateState::OutsideHistory {
        let subject = read_subject(&Git::default(), &query.path, &sha)?;
        query.scope.snapshot = Some(page.snapshot);
        if !refs::read(query)?.selection_available {
            return Err(invalid("The saved history changed. Reopen the link.").into());
        }
        result.state = LocateState::Available;
        result.subject = Some(subject);
    }
    Ok(result)
}

fn verify_commit(git: &Git, path: &Path, sha: &str, head: Option<&str>) -> Result<LocateState> {
    // Batch-check reports missing objects without confusing them with a
    // command failure. Do not peel tags or accept a same-named branch.
    let (mut child, execution) = git
        .read_command()
        .arg("-C")
        .arg(path)
        .args([
            "--no-lazy-fetch",
            "--no-replace-objects",
            "cat-file",
            "--batch-check=%(objectname) %(objecttype)",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .measured_spawn()?;
    let written = writeln!(child.stdin.take().expect("piped input"), "{sha}");
    let result = child.wait_with_output()?;
    drop(execution);
    written?;
    if !result.status.success() {
        return Err(invalid("Git could not check the local object.").into());
    }
    if result.stdout == format!("{sha} missing\n").as_bytes() {
        return Ok(LocateState::MissingCommit);
    }
    if result.stdout != format!("{sha} commit\n").as_bytes() {
        return Ok(LocateState::InvalidId);
    }
    let Some(tip) = head else {
        return Ok(LocateState::OutsideHistory);
    };
    let check = git.try_run_in(
        path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "merge-base",
            "--is-ancestor",
            sha,
            tip,
        ],
    )?;
    match check.status {
        Some(0) => Ok(LocateState::Available),
        Some(1) => Ok(LocateState::OutsideHistory),
        _ => Err(invalid("Cannot verify ancestry in local history.").into()),
    }
}

fn recheck(
    request: &LocateRequest,
    boundary: Option<[u8; 32]>,
    result: LocateResult,
) -> Result<LocateResult> {
    // A branch switch or deepening can change membership without moving the tip.
    match checkout(request)? {
        Checkout::Unavailable(state) => Ok(LocateResult::unavailable(state)),
        Checkout::Ready { head, branch } if head == result.head && branch == result.branch => {
            if refs::graph_boundary(&Git::default(), &request.path)? != boundary {
                return Err(invalid("History changed during lookup. Reload and retry.").into());
            }
            Ok(result)
        }
        Checkout::Ready { .. } => {
            Err(invalid("HEAD or branch changed during lookup. Reload and retry.").into())
        }
    }
}
