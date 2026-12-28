//! Recover a lost response, never an interrupted write. A completed record
//! and the exact local Git state must independently agree.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use super::{exists, hash, invalid, CommitInput, Receipt};
use crate::git::command::trace::TraceCommand;
use crate::git::command::Git;
use crate::git::log::{read_log, LogPage, LogRequest};
use crate::Result;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReconcileInput {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_id: Option<String>,
    pub branch: String,
    pub head: String,
    pub plan_id: String,
}

// Keep receipt files free of paths and messages. This checksum detects a
// misplaced or damaged receipt; it does not authenticate an untrusted host.
pub(super) fn binding(
    path: &Path,
    git_dir: &Path,
    family: &str,
    instance: &str,
    member_id: &str,
    work_id: Option<&str>,
    receipt: &Receipt,
) -> Result<String> {
    Ok(hash(&serde_json::to_vec(&(
        "super-git.commit-binding.v2",
        path,
        git_dir,
        family,
        instance,
        member_id,
        work_id,
        receipt,
    ))?))
}

// Older completed work can still be inspected. This digest must never
// authorize a new execution or be emitted by the current writer.
fn legacy_binding(
    path: &Path,
    git_dir: &Path,
    family: &str,
    instance: &str,
    work_id: Option<&str>,
    receipt: &Receipt,
) -> Result<String> {
    if let Some(id) = work_id {
        return Ok(hash(&serde_json::to_vec(&(
            "super-git.work-commit-binding.v1",
            path,
            git_dir,
            family,
            instance,
            id,
            receipt,
        ))?));
    }
    // Unscoped commitments retain their original serialized binding.
    Ok(hash(&serde_json::to_vec(&(
        "super-git.commit-binding.v1",
        path,
        git_dir,
        family,
        instance,
        receipt,
    ))?))
}

fn identifier(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn checkout(path: &Path, git_dir: &Path, family: &str, instance: &str) -> Result<LogPage> {
    let page = read_log(LogRequest {
        path: path.to_owned(),
        git_dir: Some(git_dir.to_owned()),
        family: Some(family.into()),
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })?;
    if instance.is_empty() || instance != page.instance {
        return Err(invalid("The original repository instance is unavailable.").into());
    }
    verify_idle(&page.git_dir)?;
    Ok(page)
}

fn verify_idle(git_dir: &Path) -> Result<()> {
    for name in ["super-git-commits", "super-git-stage"] {
        let dir = git_dir.join(name);
        if exists(&dir)?
            && (!fs::symlink_metadata(&dir)?.is_dir() || exists(&dir.join("pending.json"))?)
        {
            return Err(
                invalid("An incomplete or invalid operation record requires inspection.").into(),
            );
        }
    }
    if exists(&git_dir.join("index.lock"))? || exists(&git_dir.join("HEAD.lock"))? {
        return Err(invalid("The checkout is busy.").into());
    }
    Ok(())
}

pub(super) fn can_review_again(input: &CommitInput, plan_id: &str) -> Result<bool> {
    // A failed revalidation may also be a replay *after* success. Even if
    // HEAD has moved, never report that plan as safe to try again.
    input.verify_member()?;
    let page = checkout(&input.path, &input.git_dir, &input.family, &input.instance)?;
    if page.member_id != input.member_id {
        return Ok(false);
    }
    if !identifier(plan_id, 64) {
        return Ok(true);
    }
    let dir = input.git_dir.join("super-git-commits");
    Ok(!exists(&dir.join(format!("{plan_id}.json")))?
        && !exists(&dir.join(format!("{plan_id}.binding")))?)
}

fn read_record(path: &Path) -> Result<Vec<u8>> {
    const LIMIT: u64 = 64 * 1024;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || fs::canonicalize(path)? != path || metadata.len() > LIMIT {
        return Err(invalid("Invalid local receipt path or size.").into());
    }
    let file = File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata()?;
        if opened.nlink() != 1 || metadata.dev() != opened.dev() || metadata.ino() != opened.ino() {
            return Err(invalid("Linked or replaced local receipt.").into());
        }
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != metadata.len() {
        return Err(invalid("Local receipt changed during verification.").into());
    }
    Ok(bytes)
}

fn bound_receipt(
    input: &ReconcileInput,
    expected_member: Option<&str>,
) -> Result<(LogPage, Receipt)> {
    if let Some(member) = expected_member {
        super::verify_member(&input.path, &input.git_dir, member)?;
    }
    let page = checkout(&input.path, &input.git_dir, &input.family, &input.instance)?;
    if expected_member.is_some_and(|member| member != page.member_id) {
        return Err(invalid("The original checkout generation is unavailable.").into());
    }
    let dir = page.git_dir.join("super-git-commits");
    let receipt: Receipt =
        serde_json::from_slice(&read_record(&dir.join(format!("{}.json", input.plan_id)))?)?;
    let length = input.head.len();
    if input.plan_id != receipt.plan_id
        || input.head != receipt.parent
        || input.branch != receipt.branch
        || !identifier(&receipt.commit, length)
        || !identifier(&receipt.tree, length)
    {
        return Err(invalid("Receipt, branch or current HEAD differs from this plan.").into());
    }
    let expected = binding(
        &page.path,
        &page.git_dir,
        &page.family,
        &page.instance,
        &page.member_id,
        input.work_id.as_deref(),
        &receipt,
    )?;
    let stored = read_record(&dir.join(format!("{}.binding", input.plan_id)))?;
    let matches = if stored == expected.as_bytes() {
        true
    } else if expected_member.is_some() {
        false
    } else {
        let legacy = legacy_binding(
            &page.path,
            &page.git_dir,
            &page.family,
            &page.instance,
            input.work_id.as_deref(),
            &receipt,
        )?;
        stored == legacy.as_bytes()
    };
    if !matches {
        return Err(invalid("Receipt does not belong to this checkout.").into());
    }
    super::verify_member(&page.path, &page.git_dir, &page.member_id)?;
    Ok((page, receipt))
}

// A historical receipt proves association only. Its caller must independently
// check the object and current ancestry. It cannot resolve a pending write.
pub(super) fn historical_receipt(
    input: &ReconcileInput,
    expected_member: Option<&str>,
) -> Result<Receipt> {
    validate_input(input)?;
    if expected_member.is_some() {
        require_attempt(input)?;
    }
    let (_, receipt) = bound_receipt(input, expected_member)?;
    Ok(receipt)
}

fn completed(input: &ReconcileInput, expected_member: Option<&str>) -> Result<Receipt> {
    let (page, receipt) = bound_receipt(input, expected_member)?;
    if page.head.as_ref() != Some(&receipt.commit) || page.branch.as_ref() != Some(&receipt.branch)
    {
        return Err(invalid("Receipt, branch or current HEAD differs from this plan.").into());
    }
    let git = Git::default();
    let reference = format!("refs/heads/{}", receipt.branch);
    let symbolic = git.run_bytes_in(
        &page.path,
        ["--no-lazy-fetch", "symbolic-ref", "--no-recurse", "HEAD"],
    )?;
    let tip = git.run_bytes_in(
        &page.path,
        [
            "--no-lazy-fetch",
            "show-ref",
            "--hash",
            "--verify",
            &reference,
        ],
    )?;
    if symbolic.stdout != format!("{reference}\n").as_bytes()
        || tip.stdout != format!("{}\n", receipt.commit).as_bytes()
    {
        return Err(invalid("The checked-out branch no longer names the recorded commit.").into());
    }
    if let Some(member) = expected_member {
        super::verify_member(&input.path, &input.git_dir, member)?;
        verify_idle(&input.git_dir)?;
    }
    Ok(receipt)
}

fn verify_object(path: &Path, receipt: &Receipt) -> Result<()> {
    let git = Git::default();
    for (id, kind) in [
        (&receipt.commit, "commit"),
        (&receipt.tree, "tree"),
        (&receipt.parent, "commit"),
    ] {
        let actual = git.run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "cat-file",
                "-t",
                id,
            ],
        )?;
        if actual.stdout.trim() != kind {
            return Err(invalid("Unexpected object type in completed receipt.").into());
        }
    }
    let raw = git
        .run_bytes_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "cat-file",
                "commit",
                &receipt.commit,
            ],
        )?
        .stdout;
    let text = std::str::from_utf8(&raw).map_err(|_| invalid("Invalid local commit encoding."))?;
    let (header, _) = text
        .split_once("\n\n")
        .ok_or_else(|| invalid("Invalid local commit."))?;
    let lines: Vec<_> = header.lines().collect();
    if lines.len() != 4
        || lines[0] != format!("tree {}", receipt.tree)
        || lines[1] != format!("parent {}", receipt.parent)
        || !lines[2].starts_with("author ")
        || !lines[3].starts_with("committer ")
    {
        return Err(invalid("The recorded tree and single parent could not be verified.").into());
    }
    verify_contents(path, &receipt.commit, &raw)
}

pub(super) fn verify_contents(path: &Path, commit: &str, raw: &[u8]) -> Result<()> {
    let git = Git::default();
    // Confirm the content address without -w. A loose object with the right
    // filename alone is insufficient evidence of its contents.
    let (mut child, timer) = git
        .read_command()
        .arg("-C")
        .arg(path)
        .args([
            "--no-lazy-fetch",
            "--no-replace-objects",
            "hash-object",
            "-t",
            "commit",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .traced_spawn()?;
    let write = child.stdin.take().expect("piped input").write_all(raw);
    let output = child.wait_with_output()?;
    timer.finish(output.status);
    write?;
    if !output.status.success() || output.stdout != format!("{commit}\n").as_bytes() {
        return Err(invalid("Commit contents differ from the receipt.").into());
    }
    Ok(())
}

fn validate_input(input: &ReconcileInput) -> Result<()> {
    super::validate_work_id(input.work_id.as_deref())?;
    // Validate before deriving filenames or Git arguments from a saved ID.
    if !identifier(&input.plan_id, 64)
        || !matches!(input.head.len(), 40 | 64)
        || !identifier(&input.head, input.head.len())
        || input.instance.is_empty()
    {
        return Err(invalid(
            "A full original parent, repository instance and plan ID are required.",
        )
        .into());
    }
    Ok(())
}

pub fn reconcile(input: &ReconcileInput) -> Result<Receipt> {
    verify_completion(input, None)
}

/// Check a recorded write attempt without issuing a new approval. Only a
/// v2 binding proves the member and the exact UUID generated for this attempt.
pub fn reconcile_attempt(input: &ReconcileInput, member_id: &str) -> Result<Receipt> {
    require_attempt(input)?;
    verify_completion(input, Some(member_id))
}

fn require_attempt(input: &ReconcileInput) -> Result<()> {
    // Native attempt IDs are canonical lowercase UUIDv4. Older callers
    // can also have unscoped or non-v4 records.
    if !input.work_id.as_deref().is_some_and(|id| {
        id.as_bytes().get(14) == Some(&b'4')
            && matches!(id.as_bytes().get(19), Some(b'8' | b'9' | b'a' | b'b'))
            && !id.bytes().any(|b| b.is_ascii_uppercase())
    }) {
        return Err(invalid("The approved attempt UUID is required.").into());
    }
    Ok(())
}

fn verify_completion(input: &ReconcileInput, expected_member: Option<&str>) -> Result<Receipt> {
    validate_input(input)?;
    let receipt = completed(input, expected_member)?;
    verify_object(&input.path, &receipt)?;
    if completed(input, expected_member)? != receipt {
        return Err(invalid("Receipt changed during verification.").into());
    }
    Ok(receipt)
}
