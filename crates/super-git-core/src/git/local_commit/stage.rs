//! Review a real index change separately from the later local commit.
//! The working versions are frozen in a private Git object directory first.
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{check_policy, exists, hash, invalid, CommitInput, CommitScope};
use crate::git::command::Git;
use crate::git::log::{read_desktop_log, LogPage, LogRequest};
use crate::Result;

#[cfg(target_os = "macos")]
mod attempt;
mod install;
mod shadow;
#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub use attempt::{execute_attempt, reconcile_attempt};
use shadow::Shadow;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageInput {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub head: String,
    pub branch: String,
    pub selected: Vec<String>,
}

impl StageInput {
    fn verify_member(&self) -> Result<()> {
        super::verify_member(&self.path, &self.git_dir, &self.member_id)
    }
}

#[derive(Debug, Serialize)]
pub struct StageReview {
    pub branch: String,
    pub head: String,
    pub paths: Vec<String>,
    pub overwrites: Vec<String>,
    pub remaining_staged: Vec<String>,
    pub patch: String,
    pub blockers: Vec<String>,
    index_hash: String,
    working_hash: String,
    before_tree: String,
    after_tree: String,
}

impl StageReview {
    /// Bind a displayed status snapshot to the bytes that actually seeded
    /// the private index, even if the live index has since changed back.
    pub fn matches_source_index(&self, sha256: &str) -> bool {
        !self.index_hash.is_empty() && self.index_hash == sha256
    }
}

#[derive(Debug, Serialize)]
pub struct StagePreview {
    pub plan_id: String,
    pub review: StageReview,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StageReceipt {
    pub plan_id: String,
    pub paths: Vec<String>,
    pub previous_index: String,
    pub staged_index: String,
}

struct Candidate {
    plan: StagePreview,
    index: Vec<u8>,
    objects: Shadow,
}

// A replacement checkout can have the same path, refs and index bytes.
// Require the pinned local instance even when no catalog entry exists.
fn verified_target(input: &StageInput, include_changes: bool) -> Result<LogPage> {
    input.verify_member()?;
    let page = read_desktop_log(LogRequest {
        path: input.path.clone(),
        family: Some(input.family.clone()),
        git_dir: Some(input.git_dir.clone()),
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes,
    })?;
    if input.instance.is_empty()
        || input.instance != page.instance
        || input.member_id != page.member_id
    {
        return Err(invalid("Repository identity changed. Reopen the work target.").into());
    }
    if page.head.as_ref() != Some(&input.head) || page.branch.as_ref() != Some(&input.branch) {
        return Err(invalid("The branch or HEAD changed. Reload the target.").into());
    }
    input.verify_member()?;
    Ok(page)
}

fn unique_branch(input: &StageInput, page: &LogPage) -> Result<()> {
    let branch = Git::default().run_bytes_in(
        &input.path,
        ["--no-lazy-fetch", "symbolic-ref", "--no-recurse", "HEAD"],
    )?;
    if branch.stdout != format!("refs/heads/{}\n", input.branch).as_bytes()
        || page
            .worktrees
            .iter()
            .filter(|tree| tree.branch.as_ref() == Some(&input.branch))
            .count()
            != 1
    {
        return Err(invalid("A unique, checked-out local branch is required.").into());
    }
    Ok(())
}

fn inspect(input: &StageInput) -> Result<StageReview> {
    let page = verified_target(input, true)?;
    unique_branch(input, &page)?;
    let changes = page
        .changes
        .ok_or_else(|| invalid("Cannot verify the working tree."))?;
    let paths: BTreeSet<_> = input.selected.iter().cloned().collect();
    if paths.is_empty() || paths.len() != input.selected.len() || paths.len() > 128 {
        return Err(invalid("Choose 1 to 128 distinct working paths.").into());
    }
    for marker in [
        "REBASE_HEAD",
        "rebase-merge",
        "rebase-apply",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "sequencer",
        "MERGE_HEAD",
        "AUTO_MERGE",
        "BISECT_START",
        "BISECT_LOG",
        "SQUASH_MSG",
        "super-git-commits/pending.json",
        "super-git-stage/pending.json",
    ] {
        if exists(&input.git_dir.join(marker))? {
            return Err(invalid(format!(
                "Resolve the unfinished operation ({marker}) before staging."
            ))
            .into());
        }
    }
    let mut seen = BTreeSet::new();
    let mut overwrites = Vec::new();
    let mut remaining_staged = Vec::new();
    for file in &changes {
        if !seen.insert(&file.path) || file.conflict || file.original.is_some() {
            return Err(invalid(
                "Resolve conflicts, duplicates or renames before selective staging.",
            )
            .into());
        }
        if paths.contains(&file.path) {
            if !matches!(file.worktree, 'M' | 'D' | '?')
                || !matches!(file.index, ' ' | 'A' | 'M' | '?')
            {
                return Err(invalid(
                    "Pick only ordinary working edits, deletions or untracked files.",
                )
                .into());
            }
            if matches!(file.index, 'A' | 'M') {
                overwrites.push(file.path.clone());
            }
        } else if !matches!(file.index, ' ' | '?') {
            remaining_staged.push(file.path.clone());
        }
    }
    if paths.iter().any(|path| !seen.contains(path)) {
        return Err(
            invalid("A chosen file is missing, ignored or unchanged. Reload the target.").into(),
        );
    }
    let mut blockers = Vec::new();
    check_policy(
        &CommitInput {
            path: page.path,
            family: page.family,
            instance: page.instance,
            member_id: page.member_id,
            work_id: None,
            git_dir: page.git_dir,
            branch: input.branch.clone(),
            head: input.head.clone(),
            selected: vec![],
            message: String::new(),
            scope: CommitScope::All,
        },
        &mut blockers,
    )?;
    if !blockers.is_empty() {
        return Err(invalid(blockers.join(" ")).into());
    }
    let paths: Vec<_> = paths.into_iter().collect();
    let working_hash = fingerprint(&input.path, &paths)?;
    Ok(StageReview {
        head: input.head.clone(),
        branch: input.branch.clone(),
        paths,
        overwrites,
        remaining_staged,
        blockers,
        working_hash,
        index_hash: String::new(),
        before_tree: String::new(),
        after_tree: String::new(),
        patch: String::new(),
    })
}

// Read only Git-reported relative names. A literal path must never expand to a
// directory, traverse a symlink or silently consume a different working file.
fn fingerprint(root: &Path, paths: &[String]) -> Result<String> {
    let mut digest = Sha256::new();
    let mut total = 0u64;
    for path in paths {
        let mut current = root.to_owned();
        let mut components = Path::new(path).components().peekable();
        while let Some(component) = components.next() {
            if !matches!(component, Component::Normal(_)) {
                return Err(invalid("Expected a relative working file.").into());
            }
            current.push(component);
            if !exists(&current)? {
                digest.update(b"absent");
                break;
            }
            let metadata = fs::symlink_metadata(&current)?;
            if components.peek().is_some() && metadata.is_dir() {
                continue;
            }
            if components.peek().is_some() || !metadata.is_file() {
                return Err(invalid("Only regular working files can be staged.").into());
            }
            total = total.saturating_add(metadata.len());
            if total > 8 * 1024 * 1024 {
                return Err(invalid("Choose at most 8 MiB of working files.").into());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                digest.update(metadata.permissions().mode().to_be_bytes());
            }
            let data = fs::read(&current)?;
            if data.contains(&0) || std::str::from_utf8(&data).is_err() {
                return Err(invalid("Only UTF-8 text files can be staged here.").into());
            }
            digest.update(Sha256::digest(data));
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn prepare(input: &StageInput) -> Result<Candidate> {
    let mut review = inspect(input)?;
    let live = input.git_dir.join("index");
    if !fs::symlink_metadata(&live)?.is_file() {
        return Err(invalid("A regular Git index is required.").into());
    }
    // Read the exact self-contained bytes used to seed the disposable
    // index. A change after the status read cannot introduce a split base.
    let source = crate::git::desktop_index::Snapshot::capture(&input.git_dir)?;
    source.verify(input.head.len() / 2, false)?;
    let old = source.bytes();
    review.index_hash = hash(old);
    let mut objects = Shadow::new(input, old)?;
    let index = objects.stage(old, &mut review)?;
    if crate::git::desktop_index::Snapshot::capture(&input.git_dir)? != source
        || fingerprint(&input.path, &review.paths)? != review.working_hash
    {
        return Err(invalid("The index or working files changed during staging review.").into());
    }
    verified_target(input, false)?;
    let plan_id = hash(&serde_json::to_vec(&(
        "super-git.stage.v3",
        input,
        &review,
    ))?);
    Ok(Candidate {
        plan: StagePreview { plan_id, review },
        objects,
        index,
    })
}

pub fn preview(input: &StageInput) -> Result<StagePreview> {
    Ok(prepare(input)?.plan)
}

pub fn execute(
    input: &StageInput,
    plan_id: &str,
    confirmed: bool,
    replace_staged: bool,
) -> Result<StageReceipt> {
    authorize(input, plan_id, confirmed, replace_staged)?;
    install::execute_locked(input, plan_id)
}

fn authorize(
    input: &StageInput,
    plan_id: &str,
    confirmed: bool,
    replace_staged: bool,
) -> Result<()> {
    if !confirmed {
        return Err(invalid("Explicit staging confirmation required.").into());
    }
    let first = prepare(input)?;
    if first.plan.plan_id != plan_id || !first.plan.review.blockers.is_empty() {
        return Err(invalid("Staging review expired. Reload and review again.").into());
    }
    if !first.plan.review.overwrites.is_empty() && !replace_staged {
        return Err(invalid(
            "Explicit approval to replace the previous staged versions is required.",
        )
        .into());
    }
    drop(first);
    input.verify_member()
}
