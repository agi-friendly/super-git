use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use super::{build_plan, exists, hash, invalid, preview, CommitInput, CommitPreview, Review};
use crate::git::command::Git;
use crate::Result;

#[derive(Debug, Serialize)]
pub struct Receipt {
    pub plan_id: String,
    pub parent: String,
    pub branch: String,
    pub tree: String,
    pub commit: String,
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
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (Ok(ours), Ok(now)) = (self.file.metadata(), fs::symlink_metadata(&self.path))
            else {
                return;
            };
            if (ours.dev(), ours.ino()) != (now.dev(), now.ino()) {
                return;
            }
        }
        let _ = fs::remove_file(&self.path);
    }
}

pub(super) fn command(input: &CommitInput) -> Command {
    let mut cmd = Git::default().write_command();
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
            "core.fsmonitor=false",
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
        .output()?;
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
        .output()?;
    if !matches.status.success() {
        return Err(invalid("Candidate tree differs from the current staged entries.").into());
    }

    Ok(tree)
}

fn prepare_objects(input: &CommitInput, review: &Review, plan_id: &str) -> Result<Receipt> {
    let index = fs::read(input.git_dir.join("index"))?;
    if hash(&index) != review.index_hash {
        return Err(invalid("Index changed since review.").into());
    }
    let tree = if review.remaining_staged.is_empty() {
        complete_tree(input, &index)?
    } else {
        super::subset::selected_tree(input, review)?
    };
    let mut child = command(input)
        .args(["commit-tree", &tree, "-p", &input.head, "-F", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut message = input.message.clone();
    if !message.ends_with('\n') {
        message.push('\n');
    }
    let write_result = child.stdin.take().unwrap().write_all(message.as_bytes());
    let output = child.wait_with_output()?;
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
        .output()?;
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
        .output()?;
    let oid = command(input)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()?;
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
fn advance(input: &CommitInput, receipt: &Receipt, sent: &mut bool) -> Result<()> {
    let reference = format!("refs/heads/{}", input.branch);
    if !command(input)
        .args(["check-ref-format", &reference])
        .output()?
        .status
        .success()
    {
        return Err(invalid("Invalid branch name.").into());
    }
    let mut child = command(input)
        .args([
            "update-ref",
            "-m",
            "commit: Super Git local commit",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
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
        verify_head(input, &receipt.parent)?;
        revalidate(build_plan(input)?, &receipt.plan_id)?;
        *sent = true;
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
    result?;
    if !status.success() {
        return Err(invalid("Git did not confirm the transaction.").into());
    }
    verify_head(input, &receipt.commit)
}

fn write_record(path: &Path, data: &impl Serialize) -> Result<()> {
    let mut file = File::create_new(path)?;
    serde_json::to_writer(&mut file, data)?;
    file.sync_all()?;
    Ok(())
}

pub fn execute(input: &CommitInput, plan_id: &str, confirmed: bool) -> Result<Receipt> {
    if !confirmed {
        return Err(invalid("Review and explicitly confirm this local commit.").into());
    }
    // Validate even the administrative directory before creating any files.
    revalidate(preview(input)?, plan_id)?;
    let _lock = IndexLock::acquire(input)?;
    let review = revalidate(preview(input)?, plan_id)?;
    verify_head(input, &input.head)?;
    let dir = input.git_dir.join("super-git-commits");
    if !exists(&dir)? {
        fs::create_dir(&dir)?;
    }
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(invalid("Invalid receipt directory.").into());
    }
    let pending = dir.join("pending.json");
    let completed = dir.join(format!("{plan_id}.json"));
    if exists(&completed)? {
        return Err(invalid("This plan already has a receipt. Inspect HEAD.").into());
    }
    write_record(
        &pending,
        &serde_json::json!({
            "plan_id": plan_id, "branch": input.branch, "parent": input.head
        }),
    )?;
    let mut sent = false;
    let result = (|| -> Result<Receipt> {
        let receipt = prepare_objects(input, &review, plan_id)?;
        // After a crash the candidate must be identifiable even if Git
        // advanced the branch before sending its acknowledgement.
        let mut prepared = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut prepared, &receipt)?;
        prepared.as_file().sync_all()?;
        prepared.persist(&pending).map_err(|err| err.error)?;
        File::open(&dir)?.sync_all()?;
        advance(input, &receipt, &mut sent)?;
        if hash(&fs::read(input.git_dir.join("index"))?) != review.index_hash {
            return Err(invalid("Index changed during execution.").into());
        }
        write_record(&completed, &receipt)?;
        Ok(receipt)
    })();
    if sent && result.is_err() {
        return Err(invalid("Commit outcome uncertain. Do not retry. Check HEAD, reflog and super-git-commits/pending.json in this worktree's Git directory.").into());
    }
    fs::remove_file(pending).map_err(|_| {
        invalid("Receipt cleanup failed. Do not retry. Inspect HEAD and pending.json.")
    })?;
    result
}
