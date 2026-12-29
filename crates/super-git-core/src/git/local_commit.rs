//! Commit reviewed index versions. Never stage a working file implicitly.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::git::command::Git;
use crate::Result;

mod execute;
pub mod history;
#[cfg(all(test, unix))]
mod observation_tests;
mod reconcile;
mod review;
pub mod stage;
mod subset;
pub use execute::{execute, execute_with_outcome, ExecuteFailure, Outcome, Receipt};
pub use reconcile::{reconcile, reconcile_attempt, ReconcileInput};
pub use review::{inspect, Review};

// Older callers must continue to reconcile their choices with the whole index.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitScope {
    #[default]
    All,
    Selected,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommitInput {
    pub path: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_id: Option<String>,
    pub git_dir: PathBuf,
    pub branch: String,
    pub head: String,
    pub message: String,
    pub selected: Vec<String>,
    #[serde(default)]
    pub scope: CommitScope,
}

impl CommitInput {
    fn verify_member(&self) -> Result<()> {
        verify_member(&self.path, &self.git_dir, &self.member_id)
    }
}

#[derive(Debug, Serialize)]
pub struct CommitPreview {
    pub plan_id: String,
    pub review: Review,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

// A work run may share every Git input with another run. Its UUID must
// survive preview, confirmation and recovery without becoming a path.
fn validate_work_id(work_id: Option<&str>) -> Result<()> {
    let Some(id) = work_id else {
        return Ok(());
    };
    let uuid = id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
    if !uuid {
        return Err(invalid("A work commit requires a UUID.").into());
    }
    Ok(())
}

// Linked checkouts can be re-created under the same family, path and
// administrative name. Reject stale selections before running Git and
// recheck after the slower approval work, including under the write locks.
fn verify_member(path: &Path, git_dir: &Path, member_id: &str) -> Result<()> {
    if member_id.is_empty() || crate::git::log::worktree_generation(path, git_dir)? != member_id {
        return Err(invalid("Repository identity changed. Reopen the work target.").into());
    }
    Ok(())
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

// The command-line overrides hide the original setting from config --get.
// Check all declarations before a write, including ones added since a tab
// was opened. Never send a configured command or path to the UI or trace.
fn index_preferences(git: &Git, path: &Path) -> Result<bool> {
    let mut cmd = git.read_command();
    cmd.arg("-C").arg(path).args([
        "--no-lazy-fetch",
        "config",
        "--includes",
        "--show-scope",
        "--null",
        "--get-regexp",
        r"^core\.(fsmonitor|untrackedcache)$",
    ]);
    let bytes = crate::git::log::bounded_output(cmd, None, 64 * 1024)?;
    Ok(supported_index_preferences(&bytes))
}

fn supported_index_preferences(bytes: &[u8]) -> bool {
    // Require both forced values in the expected scope even on an empty
    // repository. A truncated response cannot establish a safe default.
    let Some(raw) = bytes
        .strip_suffix(b"command\0core.untrackedcache\nfalse\0command\0core.fsmonitor\nfalse\0")
    else {
        return false;
    };
    if raw.is_empty() {
        return true;
    }
    let Some(raw) = raw.strip_suffix(b"\0") else {
        return false;
    };
    let mut records = raw.split(|&b| b == 0);
    let mut monitor = false;
    let mut cache = false;
    while let Some(scope) = records.next() {
        if !matches!(scope, b"system" | b"global" | b"local") {
            return false;
        }
        let Some(pair) = records.next() else {
            return false;
        };
        let Some(pos) = pair.iter().position(|&b| b == b'\n') else {
            return false;
        };
        let value = &pair[pos + 1..];
        if !value.eq_ignore_ascii_case(b"false") && !value.eq_ignore_ascii_case(b"true") {
            return false;
        }
        match &pair[..pos] {
            b"core.fsmonitor" if !monitor => monitor = true,
            b"core.untrackedcache" if !cache => cache = true,
            _ => return false,
        }
    }
    true
}

// The plumbing below cannot reproduce a project's hook or signing workflow.
// Decline it before writing objects. Do not silently weaken either policy.
fn check_policy(input: &CommitInput, blockers: &mut Vec<String>) -> Result<()> {
    let git = Git::default();
    let path = &input.path;
    if !index_preferences(&git, path)? {
        blockers.push("Monitor or untracked cache settings need a separate Git workflow.".into());
    }
    for key in [
        "core.hooksPath",
        "commit.gpgSign",
        "extensions.refStorage",
        "core.sparseCheckout",
    ] {
        let setting = git.try_run_in(path, ["--no-lazy-fetch", "config", "--get", key])?;
        if setting.status == Some(1) {
            continue;
        }
        if !setting.success {
            return Err(invalid(format!("Cannot verify {key}")).into());
        }
        let value = setting.stdout.trim().to_ascii_lowercase();
        let supported = match key {
            "extensions.refStorage" => value == "files",
            "core.hooksPath" => false,
            _ => matches!(value.as_str(), "no" | "false" | "off" | "0"),
        };
        if !supported {
            blockers.push(format!(
                "{key} requires a different commit workflow. Use your configured Git client."
            ));
        }
    }
    let hooks = git.run_path_in(
        path,
        [
            "--no-lazy-fetch",
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "hooks",
        ],
    )?;
    for name in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "reference-transaction",
        "post-index-change",
    ] {
        if exists(&hooks.join(name))? {
            blockers.push(format!(
                "This checkout uses a {name} hook. Commit with your configured Git client."
            ));
        }
    }
    let configured = git.try_run_in(
        path,
        [
            "--no-lazy-fetch",
            "config",
            "--name-only",
            "--get-regexp",
            "^hook\\.",
        ],
    )?;
    if configured.status != Some(1) {
        blockers
            .push("Configured hooks require a commit through your configured Git client.".into());
    }
    Ok(())
}

pub fn preview(input: &CommitInput) -> Result<CommitPreview> {
    let mut plan = build_plan(input)?;
    check_unfinished_commit(input, &mut plan.review)?;
    Ok(plan)
}

// A pending receipt blocks execution but is not part of the original plan's hash.
fn check_unfinished_commit(input: &CommitInput, review: &mut Review) -> Result<()> {
    if exists(&input.git_dir.join("super-git-commits/pending.json"))? {
        review.blockers.push("Unfinished local commit. Check HEAD, the reflog and pending receipt before continuing.".into());
    }
    Ok(())
}

fn inspect_with_policy(input: &CommitInput) -> Result<Review> {
    let mut review = inspect(input)?;
    check_policy(input, &mut review.blockers)?;
    if exists(&input.git_dir.join("super-git-stage/pending.json"))? {
        review.blockers.push(
            "Unfinished staging operation. Check the index and staging receipt before continuing."
                .into(),
        );
    }
    Ok(review)
}

/// The host checks the saved draft without sending its text to the content reader.
pub fn message_blocker(message: &str) -> Option<&'static str> {
    (message.contains('\0') || message.len() > 65_536 || message.trim().is_empty())
        .then_some("Enter a non-empty message up to 64 KiB without NUL characters.")
}

// The full policy oracle can inspect hooks and unrelated working files.
// Keep it out of the shipped content-only interface.
#[cfg(all(test, unix))]
fn inspect_staged_content(input: &CommitInput) -> Result<Review> {
    let one_path = matches!(input.selected.as_slice(), [path]
        if !path.contains('\0') && path.split('/').all(|name| !matches!(name, "" | "." | "..")));
    if input.scope != CommitScope::Selected
        || !one_path
        || input.work_id.is_some()
        || !input.message.is_empty()
    {
        return Err(
            invalid("Content review requires one selected path and no draft or work ID.").into(),
        );
    }
    let mut review = inspect_with_policy(input)?;
    check_unfinished_commit(input, &mut review)?;
    input.verify_member()?;
    Ok(review)
}

fn build_plan(input: &CommitInput) -> Result<CommitPreview> {
    let mut review = inspect_with_policy(input)?;
    if let Some(reason) = message_blocker(&input.message) {
        review.blockers.push(reason.into());
    }
    input.verify_member()?;
    let plan_id = hash(&serde_json::to_vec(&(
        "super-git.commit.v2",
        input,
        &review,
    ))?);
    Ok(CommitPreview { plan_id, review })
}

#[cfg(test)]
mod tests {
    use super::{message_blocker, supported_index_preferences};

    #[test]
    fn host_checks_the_original_message_with_the_same_byte_limit_as_preview() {
        let limit = "é".repeat(32_768);
        assert_eq!(message_blocker(&limit), None);
        let reason = Some("Enter a non-empty message up to 64 KiB without NUL characters.");
        for message in ["", "\n\t ", "draft\0", &format!("{limit}x")] {
            assert_eq!(message_blocker(message), reason);
        }
    }

    #[test]
    fn require_complete_scoped_preferences_before_approving_a_write() {
        let forced = "command\0core.untrackedcache\nfalse\0command\0core.fsmonitor\nfalse\0";
        let accepted =
            format!("global\0core.untrackedcache\nTRUE\0local\0core.fsmonitor\nfalse\0{forced}");
        assert!(supported_index_preferences(forced.as_bytes()));
        assert!(supported_index_preferences(accepted.as_bytes()));
        for prefix in [
            "local\0core.fsmonitor\n./monitor\0",
            "local\0core.fsmonitor\ntrue\0local\0core.fsmonitor\nfalse\0",
            "local\0core.untrackedcache\nkeep\0",
            "worktree\0core.fsmonitor\ntrue\0",
            "local\0core.fsmonitor\0",
            "local\0core.fsmonitor\ntrue",
            "global\0",
        ] {
            assert!(!supported_index_preferences(
                format!("{prefix}{forced}").as_bytes()
            ));
        }
        assert!(!supported_index_preferences(
            accepted.trim_end_matches('\0').as_bytes()
        ));
        assert!(!supported_index_preferences(
            b"command\0core.fsmonitor\nfalse\0"
        ));
    }
}
