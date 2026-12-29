use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use super::reconcile::{binding, can_review_again};
use super::{build_plan, exists, hash, invalid, preview, CommitInput, CommitPreview, Review};
use crate::git::command::trace::TraceCommand;
use crate::git::command::Git;
use crate::git::desktop_index::Snapshot;
use crate::Result;

#[cfg(all(test, unix))]
mod tests;

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub plan_id: String,
    pub parent: String,
    pub branch: String,
    pub tree: String,
    pub commit: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    NotApplied,
    Uncertain,
}

#[derive(Debug)]
pub struct ExecuteFailure {
    pub outcome: Outcome,
    pub error: crate::SuperGitError,
}

// Review failures are eligible for a new preview only when no other writer
// or receipt could account for this plan. Never infer an outcome from prose.
#[derive(PartialEq, Eq)]
enum Progress {
    BeforeUpdate,
    LockOrReceipt,
    Sent,
}

fn revalidate(plan: CommitPreview, expected: &str) -> Result<Review> {
    if !plan.review.blockers.is_empty() {
        return Err(invalid(plan.review.blockers.join(" ")).into());
    }
    if expected != plan.plan_id {
        return Err(
            invalid("Review expired. Reload the worktree and review the changes again.").into(),
        );
    }
    Ok(plan.review)
}

// Git coordinates writers with index.lock. Never rename this file over the
// live index. A separate temporary copy supplies the tree to commit.
struct IndexLock {
    path: PathBuf,
    file: File,
}

impl IndexLock {
    fn acquire(input: &CommitInput) -> io::Result<Self> {
        let path = input.git_dir.join("index.lock");
        let file = File::create_new(&path)
            .map_err(|_| invalid("Index is busy or unavailable. Check other Git operations."))?;
        Ok(Self { path, file })
    }

    // A descriptor stays valid after another process unlinks index.lock.
    // Only the exclusive name still pointing to our file protects the index.
    fn held(&self) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (Ok(ours), Ok(now)) = (self.file.metadata(), fs::symlink_metadata(&self.path))
            else {
                return false;
            };
            now.is_file()
                && now.nlink() == 1
                && now.len() == 0
                && (ours.dev(), ours.ino()) == (now.dev(), now.ino())
        }
        #[cfg(not(unix))]
        {
            let _ = &self.file;
            false
        }
    }

    fn verify(&self, input: &CommitInput) -> Result<()> {
        input.verify_member()?;
        if !self.held() {
            return Err(invalid("Index lock lost. Inspect the checkout and local receipt.").into());
        }
        Ok(())
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        if self.held() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(super) fn command(input: &CommitInput) -> Command {
    let mut cmd = Git::default().desktop_write_command();
    cmd.arg("-C")
        .arg(&input.path)
        .arg("--git-dir")
        .arg(&input.git_dir)
        .arg("--work-tree")
        .arg(&input.path)
        .args([
            "--no-lazy-fetch",
            "--no-replace-objects",
            "-c",
            "user.useConfigOnly=true",
            "-c",
            "i18n.commitEncoding=UTF-8",
        ])
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

pub(super) fn object_id(bytes: &[u8], len: usize) -> io::Result<String> {
    let id = std::str::from_utf8(bytes).unwrap_or("").trim();
    if id.len() != len || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(invalid("Git did not return a full object ID."));
    }
    Ok(id.into())
}

fn complete_tree(input: &CommitInput, index: &[u8]) -> Result<String> {
    let mut copy = tempfile::NamedTempFile::new()?;
    copy.write_all(index)?;
    copy.flush()?;
    let written = command(input)
        .env("GIT_INDEX_FILE", copy.path())
        .arg("write-tree")
        .traced_output()?;
    if !written.status.success() {
        return Err(invalid("Cannot create a tree from the reviewed index.").into());
    }
    let tree = object_id(&written.stdout, input.head.len())?;
    let matches = command(input)
        .args([
            "diff-index",
            "--cached",
            "--quiet",
            "--no-ext-diff",
            "--no-textconv",
            &tree,
            "--",
        ])
        .traced_output()?;
    if !matches.status.success() {
        return Err(invalid("Candidate tree differs from the current staged entries.").into());
    }

    Ok(tree)
}

fn reviewed_index(input: &CommitInput, review: &Review) -> Result<Snapshot> {
    let index = Snapshot::capture(&input.git_dir)?;
    index.verify(input.head.len() / 2, false)?;
    if hash(index.bytes()) != review.index_hash {
        return Err(invalid("Index changed since review.").into());
    }
    Ok(index)
}

fn prepare_objects(
    input: &CommitInput,
    review: &Review,
    plan_id: &str,
    lock: &IndexLock,
) -> Result<Receipt> {
    input.verify_member()?;
    let index = reviewed_index(input, review)?;
    lock.verify(input)?;
    let tree = if review.remaining_staged.is_empty() {
        complete_tree(input, index.bytes())?
    } else {
        super::subset::selected_tree(input, review)?
    };
    lock.verify(input)?;
    let (mut child, timer) = command(input)
        .args(["commit-tree", &tree, "-p", &input.head, "-F", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .traced_spawn()?;
    let mut message = input.message.clone();
    if !message.ends_with('\n') {
        message.push('\n');
    }
    let write_result = child.stdin.take().unwrap().write_all(message.as_bytes());
    let output = child.wait_with_output()?;
    timer.finish(output.status);
    write_result?;
    if !output.status.success() {
        return Err(invalid("Git could not create the reviewed commit object.").into());
    }
    let commit = object_id(&output.stdout, input.head.len())?;
    let receipt = Receipt {
        commit,
        tree,
        plan_id: plan_id.into(),
        parent: input.head.clone(),
        branch: input.branch.clone(),
    };
    let raw = command(input)
        .args(["cat-file", "commit", &receipt.commit])
        .traced_output()?;
    let contents = std::str::from_utf8(&raw.stdout).unwrap_or_default();
    let (header, body) = contents
        .split_once("\n\n")
        .ok_or_else(|| invalid("Invalid candidate object."))?;
    let fields: Vec<_> = header.lines().collect();
    if !raw.status.success()
        || fields.len() != 4
        || fields[0] != format!("tree {}", receipt.tree)
        || fields[1] != format!("parent {}", receipt.parent)
        || !fields[2].starts_with(&format!("author {} ", review.author))
        || !fields[3].starts_with(&format!("committer {} ", review.committer))
        || body != message
    {
        return Err(invalid(
            "Candidate identity, parent, message or tree changed. No branch was moved.",
        )
        .into());
    }
    Ok(receipt)
}

fn verify_head(input: &CommitInput, expected: &str) -> Result<()> {
    let symbolic = command(input)
        .args(["symbolic-ref", "--no-recurse", "HEAD"])
        .traced_output()?;
    let oid = command(input)
        .args(["rev-parse", "--verify", "HEAD"])
        .traced_output()?;
    if !symbolic.status.success()
        || !oid.status.success()
        || symbolic.stdout != format!("refs/heads/{}\n", input.branch).as_bytes()
        || object_id(&oid.stdout, input.head.len())? != expected
    {
        return Err(invalid("The checked-out branch or HEAD changed.").into());
    }
    Ok(())
}

// The transaction locks the named branch and its HEAD reflog. Check the
// symbolic target while prepared: two branches may have the same old tip.
fn advance(
    input: &CommitInput,
    receipt: &Receipt,
    progress: &mut Progress,
    lock: &IndexLock,
) -> Result<()> {
    lock.verify(input)?;
    let reference = format!("refs/heads/{}", input.branch);
    if !command(input)
        .args(["check-ref-format", &reference])
        .traced_output()?
        .status
        .success()
    {
        return Err(invalid("Invalid branch name.").into());
    }
    let (mut child, timer) = command(input)
        .args([
            "update-ref",
            "-m",
            "commit: Super Git local commit",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .traced_spawn()?;
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut request = child.stdin.take().unwrap();
    let result = (|| -> Result<()> {
        writeln!(
            request,
            "start\noption no-deref\nupdate {reference} {} {}\nprepare",
            receipt.commit, receipt.parent
        )?;
        request.flush()?;
        for expected in ["start: ok\n", "prepare: ok\n"] {
            let mut response = String::new();
            output.read_line(&mut response)?;
            if response != expected {
                return Err(invalid(
                    "Cannot lock the reviewed branch. Check for concurrent Git work.",
                )
                .into());
            }
        }
        // Refuse ref backends which cannot give this workflow the expected locks.
        if !input.git_dir.join("HEAD.lock").is_file() {
            return Err(invalid("Could not verify a locked HEAD. Commit cancelled.").into());
        }
        *progress = Progress::BeforeUpdate;
        verify_head(input, &receipt.parent)?;
        let review = revalidate(build_plan(input)?, &receipt.plan_id)?;
        // A full review runs several Git commands. Do not publish if it
        // outlived the index lock or the exact reviewed bytes.
        reviewed_index(input, &review)?;
        lock.verify(input)?;
        *progress = Progress::Sent;
        writeln!(request, "commit")?;
        request.flush()?;
        let mut response = String::new();
        output.read_line(&mut response)?;
        if response != "commit: ok\n" {
            return Err(invalid("Missing transaction receipt.").into());
        }
        Ok(())
    })();
    // EOF before 'commit' aborts a prepared ref transaction.
    drop(request);
    let status = child.wait()?;
    timer.finish(status);
    result?;
    if !status.success() {
        return Err(invalid("Git did not confirm the transaction.").into());
    }
    verify_head(input, &receipt.commit)?;
    lock.verify(input)
}

fn write_record(path: &Path, data: &impl Serialize) -> Result<()> {
    let mut file = File::create_new(path)?;
    serde_json::to_writer(&mut file, data)?;
    file.sync_all()?;
    Ok(())
}

pub fn execute(input: &CommitInput, plan_id: &str, confirmed: bool) -> Result<Receipt> {
    execute_with_outcome(input, plan_id, confirmed).map_err(|failure| failure.error)
}

/// Execute the reviewed commit and distinguish not-applied from uncertain failures.
/// The failure is boxed to keep the result compact on all supported targets;
/// its outcome and underlying error are unchanged.
pub fn execute_with_outcome(
    input: &CommitInput,
    plan_id: &str,
    confirmed: bool,
) -> std::result::Result<Receipt, Box<ExecuteFailure>> {
    let mut progress = Progress::BeforeUpdate;
    execute_inner(input, plan_id, confirmed, &mut progress).map_err(|error| {
        let outcome = if progress == Progress::BeforeUpdate
            && can_review_again(input, plan_id).unwrap_or(false)
        {
            Outcome::NotApplied
        } else {
            Outcome::Uncertain
        };
        Box::new(ExecuteFailure { outcome, error })
    })
}

fn execute_inner(
    input: &CommitInput,
    plan_id: &str,
    confirmed: bool,
    progress: &mut Progress,
) -> Result<Receipt> {
    if !confirmed {
        return Err(invalid("Review and explicitly confirm this local commit.").into());
    }
    // Validate even the administrative directory before creating any files.
    revalidate(preview(input)?, plan_id)?;
    input.verify_member()?;
    *progress = Progress::LockOrReceipt;
    let lock = IndexLock::acquire(input)?;
    *progress = Progress::BeforeUpdate;
    let review = revalidate(preview(input)?, plan_id)?;
    verify_head(input, &input.head)?;
    lock.verify(input)?;
    *progress = Progress::LockOrReceipt;
    let dir = input.git_dir.join("super-git-commits");
    if !exists(&dir)? {
        fs::create_dir(&dir)?;
    }
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(invalid("Invalid receipt directory.").into());
    }
    let pending = dir.join("pending.json");
    let completed = dir.join(format!("{plan_id}.json"));
    let binding_path = dir.join(format!("{plan_id}.binding"));
    if exists(&completed)? || exists(&binding_path)? {
        return Err(invalid("This plan already has a receipt. Inspect HEAD.").into());
    }
    lock.verify(input)?;
    write_record(
        &pending,
        &serde_json::json!({
            "plan_id": plan_id, "branch": input.branch, "parent": input.head
        }),
    )?;
    let result = (|| -> Result<Receipt> {
        *progress = Progress::BeforeUpdate;
        let receipt = prepare_objects(input, &review, plan_id, &lock)?;
        *progress = Progress::LockOrReceipt;
        lock.verify(input)?;
        // After a crash the candidate must be identifiable even if Git
        // advanced the branch before sending its acknowledgement.
        let mut prepared = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut prepared, &receipt)?;
        prepared.as_file().sync_all()?;
        lock.verify(input)?;
        prepared.persist(&pending).map_err(|err| err.error)?;
        File::open(&dir)?.sync_all()?;
        advance(input, &receipt, progress, &lock)?;
        reviewed_index(input, &review)?;
        // A recoverable completion binds the exact checkout to the receipt.
        // Keep the original JSON shape for single-commit consumers.
        let digest = binding(
            &input.path,
            &input.git_dir,
            &input.family,
            &input.instance,
            &input.member_id,
            input.work_id.as_deref(),
            &receipt,
        )?;
        lock.verify(input)?;
        let mut file = File::create_new(&binding_path)?;
        file.write_all(digest.as_bytes())?;
        file.sync_all()?;
        lock.verify(input)?;
        write_record(&completed, &receipt)?;
        File::open(&dir)?.sync_all()?;
        Ok(receipt)
    })();
    // Preserve pending evidence if the checkout or writer changed.
    let ownership = lock.verify(input);
    if *progress == Progress::Sent && (result.is_err() || ownership.is_err()) {
        return Err(invalid("Commit outcome uncertain. Do not retry. Check HEAD, reflog and super-git-commits/pending.json in this worktree's Git directory.").into());
    }
    ownership?;
    fs::remove_file(pending).map_err(|_| {
        *progress = Progress::LockOrReceipt;
        invalid("Receipt cleanup failed. Do not retry. Inspect HEAD and pending.json.")
    })?;
    result
}
