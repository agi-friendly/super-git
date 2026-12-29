//! Read an exact historical commit. A verified result is evidence about
//! that commit only, never permission to resume or repeat a write.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Deserializer, Serialize};

use super::reconcile::{historical_receipt, verify_contents};
use super::{invalid, ReconcileInput};
use crate::git::command::{trace::TraceCommand, Git};
use crate::git::log::locate::{locate, LocateRequest, LocateState};
use crate::git::log::refs::graph_boundary;
use crate::git::log::{read_log, LogRequest};
use crate::Result;

mod changed_paths;
pub(in crate::git) use changed_paths::selected_paths;
pub use changed_paths::ChangedPaths;
pub mod incoming;
pub mod ref_detail;
#[cfg(all(test, unix))]
mod tests;

const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryRequest {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub sha: String,
    #[serde(default, deserialize_with = "explicit_proof")]
    pub proof: Option<WorkProof>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkProof {
    pub work_id: String,
    pub plan_id: String,
    pub parent: String,
    pub branch: String,
    pub tree: String,
}

// Only an omitted field means a general history lookup. Never silently
// downgrade a broken work receipt (including an explicit null) to that mode.
fn explicit_proof<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<WorkProof>, D::Error> {
    WorkProof::deserialize(d).map(Some)
}

#[derive(Debug, Serialize)]
pub struct CommitDetails {
    pub sha: String,
    pub subject: String,
    pub message: String,
    pub author: String,
    pub date: String,
    pub parents: Vec<String>,
    pub tree: String,
    pub files: Vec<ChangedFile>,
    pub patch: String,
    pub verified: bool,
}

#[derive(Debug, Serialize)]
pub struct ChangedFile {
    pub path: String,
    pub status: String,
}

/// A path list is a read-only projection. Never interpret a receipt here
/// or silently discard its verification requirements.
pub fn changed_paths(request: HistoryRequest) -> Result<ChangedPaths> {
    if request.proof.is_some() {
        return Err(invalid("Choose an ordinary log row without a work receipt.").into());
    }
    ChangedPaths::project(inspect_history(request, None, changed_paths::read_commit)?)
}

pub fn inspect(request: HistoryRequest) -> Result<CommitDetails> {
    inspect_history(request, None, commit_details)
}

/// Verify a native work receipt for the original checkout generation.
/// A reachable older commit can be inspected without resolving a lost write.
pub fn inspect_member(request: HistoryRequest, expected_member: &str) -> Result<CommitDetails> {
    if request.proof.is_none() {
        return Err(invalid("A work receipt is required for this checkout.").into());
    }
    super::verify_member(&request.path, &request.git_dir, expected_member)?;
    inspect_history(request, Some(expected_member), commit_details)
}

fn inspect_history(
    request: HistoryRequest,
    expected_member: Option<&str>,
    load: fn(&Path, &str) -> Result<CommitDetails>,
) -> Result<CommitDetails> {
    let page = read_log(LogRequest {
        path: request.path.clone(),
        git_dir: Some(request.git_dir.clone()),
        family: Some(request.family.clone()),
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })?;
    if page.instance.is_empty() || page.instance != request.instance {
        return Err(invalid("The original repository instance is unavailable.").into());
    }
    if expected_member.is_some_and(|member| member != page.member_id) {
        return Err(invalid("The original checkout generation is unavailable.").into());
    }
    let tip = page
        .head
        .ok_or_else(|| invalid("This checkout has no history."))?;
    if !oid(&request.sha, tip.len()) {
        return Err(
            invalid("A full commit ID in this repository's object format is required.").into(),
        );
    }

    // An override on another commit can change reachability without
    // changing any byte of the selected commit or its receipt.
    let git = Git::default();
    let boundary = graph_boundary(&git, &page.path)?;

    // Bind the saved work before reading its patch. A missing or mismatched
    // receipt must never fall back to a plain object lookup.
    let evidence = if let Some(proof) = request.proof {
        let check = ReconcileInput {
            path: request.path.clone(),
            git_dir: request.git_dir.clone(),
            family: request.family.clone(),
            instance: request.instance.clone(),
            work_id: Some(proof.work_id),
            plan_id: proof.plan_id,
            head: proof.parent,
            branch: proof.branch,
        };
        let receipt = historical_receipt(&check, expected_member)?;
        if receipt.commit != request.sha || receipt.tree != proof.tree {
            return Err(
                invalid("The historical commit differs from the saved work receipt.").into(),
            );
        }
        Some((check, receipt))
    } else {
        None
    };

    let mut details = load(&request.path, &request.sha)?;
    if let Some((_, receipt)) = &evidence {
        if receipt.tree != details.tree || details.parents != [receipt.parent.as_str()] {
            return Err(
                invalid("The historical commit differs from the saved work receipt.").into(),
            );
        }
        for (id, kind) in [(&receipt.tree, "tree"), (&receipt.parent, "commit")] {
            if read(&request.path, &["cat-file", "-t", id])? != format!("{kind}\n").as_bytes() {
                return Err(
                    invalid("Invalid parent or tree in the historical work receipt.").into(),
                );
            }
        }
    }

    // The branch can have advanced since the original commit. It must still
    // contain this ID and remain stable while assembling this inspection.
    let current = locate(LocateRequest {
        path: request.path,
        git_dir: request.git_dir,
        family: request.family,
        instance: request.instance,
        sha: request.sha,
    })?;
    if current.state != LocateState::Available {
        return Err(
            invalid("The commit is unavailable in this checkout's current history.").into(),
        );
    }
    if current.head != Some(tip) || current.branch != page.branch {
        return Err(invalid("The current branch or HEAD changed. Reload the history.").into());
    }
    if let Some((check, receipt)) = evidence {
        if historical_receipt(&check, expected_member)? != receipt {
            return Err(invalid("The receipt changed during verification.").into());
        }
        details.verified = true;
    }
    if graph_boundary(&git, &page.path)? != boundary {
        return Err(invalid("History changed during verification. Reload the history.").into());
    }
    Ok(details)
}

fn oid(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// All history views use the same object checks and first-parent patch.
// Each caller separately establishes that its own history includes the SHA.
fn commit_details(path: &Path, sha: &str) -> Result<CommitDetails> {
    let mut details = metadata(path, sha, read)?;
    (details.files, details.patch) =
        first_parent_diff(path, sha, details.parents.first().map(String::as_str))?;
    Ok(details)
}

fn metadata(
    path: &Path,
    sha: &str,
    read: fn(&Path, &[&str]) -> Result<Vec<u8>>,
) -> Result<CommitDetails> {
    let object = read(path, &["cat-file", "commit", sha])?;
    if object.contains(&0) {
        return Err(invalid("The commit contains an unsupported NUL byte.").into());
    }
    verify_contents(path, sha, &object)?;
    let formatted = read(
        path,
        &[
            "log",
            "--no-walk",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--no-decorate",
            "--no-patch",
            "--no-ext-diff",
            "--no-textconv",
            "--encoding=UTF-8",
            "--format=format:%H%x00%T%x00%P%x00%an%x00%aI%x00%s%x00%B",
            sha,
            "--",
        ],
    )?;
    let fields: Vec<_> = utf8(&formatted)?.split('\0').collect();
    let [id, tree, parents, author, date, subject, message] = fields.as_slice() else {
        return Err(invalid("Incomplete commit metadata.").into());
    };
    let parents: Vec<_> = parents.split_ascii_whitespace().map(String::from).collect();
    if *id != sha || !oid(tree, sha.len()) || parents.iter().any(|p| !oid(p, sha.len())) {
        return Err(invalid("Git returned a different or incomplete commit.").into());
    }
    // A shallow boundary or graft can hide or replace parents in a Git walk.
    // Never present such a change as a root commit or compare a made-up base.
    let mut headers = object.split(|byte| *byte == b'\n');
    if headers.next() != Some(format!("tree {tree}").as_bytes())
        || !headers
            .map_while(|line| line.strip_prefix(b"parent "))
            .eq(parents.iter().map(String::as_bytes))
    {
        return Err(invalid("The original commit's full parent list is unavailable.").into());
    }
    Ok(CommitDetails {
        sha: sha.into(),
        tree: (*tree).into(),
        parents,
        author: (*author).into(),
        date: (*date).into(),
        subject: (*subject).into(),
        message: (*message).into(),
        files: Vec::new(),
        patch: String::new(),
        verified: false,
    })
}

// The lightweight list and the explicit patch must describe identical
// endpoints in the same order, even when a rename heuristic would fold them.
const FIRST_PARENT: &[&str] = &[
    "diff-tree",
    "-r",
    "--no-commit-id",
    "--raw",
    "-z",
    "--no-renames",
    "--no-abbrev",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--ignore-submodules=none",
    "--submodule=short",
    "--no-relative",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--full-index",
];

fn first_parent_diff(
    path: &Path,
    sha: &str,
    parent: Option<&str>,
) -> Result<(Vec<ChangedFile>, String)> {
    // Keep raw NUL-delimited names and the corresponding patch in one read.
    // Renames become one deletion and one addition, with no name heuristics.
    let mut args = FIRST_PARENT.to_vec();
    args.extend(["--patch", parent.unwrap_or("--root"), sha, "--"]);
    let raw = read(path, &args)?;
    if raw.is_empty() {
        return Ok((vec![], String::new()));
    }
    let (names, patch) = utf8(&raw)?
        .split_once("\0\0")
        .ok_or_else(|| invalid("Missing patch."))?;
    let mut fields = names.split('\0');
    let mut files = Vec::new();
    while let Some(header) = fields.next() {
        let status = header.split_ascii_whitespace().last().unwrap_or_default();
        let name = fields
            .next()
            .ok_or_else(|| invalid("Incomplete change list."))?;
        if !matches!(status, "A" | "M" | "D" | "T") || name.is_empty() {
            return Err(invalid("Unsupported change record.").into());
        }
        files.push(ChangedFile {
            path: name.into(),
            status: status.into(),
        });
    }
    if !patch.starts_with("diff --git ") || patch.contains('\0') {
        return Err(invalid("Incomplete or non-text patch.").into());
    }
    Ok((files, patch.into()))
}

fn utf8(data: &[u8]) -> Result<&str> {
    std::str::from_utf8(data)
        .map_err(|_| invalid("Commit details require UTF-8 paths and text.").into())
}

fn command(path: &Path, args: &[&str]) -> Command {
    let mut command = Git::default().read_command();
    command
        .arg("-C")
        .arg(path)
        .env("LC_ALL", "C")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "--no-pager",
            "--no-lazy-fetch",
            "--no-replace-objects",
            "-c",
            "core.quotePath=false",
        ])
        .args(args);
    command
}

fn read(path: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let (mut child, execution) = command(path, args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .measured_spawn()?;
    let mut data = Vec::new();
    let result = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data);
    if result.is_err() || data.len() as u64 > MAX_BYTES {
        let _ = child.kill();
    }
    let status = child.wait()?;
    drop(execution);
    result?;
    if data.len() as u64 > MAX_BYTES {
        return Err(
            invalid("Commit metadata or patch exceeds 1 MiB. Partial results are hidden.").into(),
        );
    }
    if !status.success() {
        return Err(invalid("Could not read the local commit or its parent.").into());
    }
    Ok(data)
}
