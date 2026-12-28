use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path};
use std::process::{Command, Stdio};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{exists, hash, subset, CommitInput, CommitScope};
use crate::git::command::trace::TraceCommand;
use crate::git::command::Git;
use crate::git::log::{bounded_output, filters::WorktreeGit, read_log, FileChange, LogRequest};
use crate::{Result, SuperGitError};

#[cfg(test)]
mod tests;

const MAX_DIFF_BYTES: usize = 1024 * 1024;

#[derive(Debug, Default, Serialize)]
pub struct Review {
    pub branch: String,
    pub head: String,
    pub author: String,
    pub committer: String,
    pub staged_paths: Vec<String>,
    pub remaining_staged: Vec<String>,
    pub staged_diff: String,
    pub unstaged_diff: String,
    pub excluded: Vec<String>,
    pub blockers: Vec<String>,
    pub index_hash: String,
    pub staged_entries_hash: String,
    pub worktree_hash: String,
}

fn invalid(message: &str) -> SuperGitError {
    SuperGitError::PreviewPreconditionFailed {
        action: "local_commit".into(),
        code: "review_unavailable".into(),
        message: message.into(),
    }
}

pub fn inspect(input: &CommitInput) -> Result<Review> {
    super::validate_work_id(input.work_id.as_deref())?;
    input.verify_member()?;
    let page = read_log(LogRequest {
        path: input.path.clone(),
        family: Some(input.family.clone()),
        git_dir: Some(input.git_dir.clone()),
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: true,
    })?;
    if input.instance.is_empty()
        || input.instance != page.instance
        || input.member_id != page.member_id
    {
        return Err(invalid(
            "Repository identity changed. Reopen the work target.",
        ));
    }
    let git = Git::default();
    if page.head.as_ref() != Some(&input.head) || page.branch.as_ref() != Some(&input.branch) {
        return Err(invalid(
            "A current local branch and matching HEAD are required. Reload the work target.",
        ));
    }
    // Porcelain can resolve through another symbolic ref. Only a direct
    // branch is eligible for the later compare-and-swap.
    let branch = git.run_bytes_in(
        &page.path,
        ["--no-lazy-fetch", "symbolic-ref", "--no-recurse", "HEAD"],
    )?;
    if branch.stdout != format!("refs/heads/{}\n", input.branch).as_bytes() {
        return Err(invalid(
            "The pinned branch has changed. Reload the work target.",
        ));
    }
    // Preserve an explicit review blocker without asking Git to open the
    // split index. Even rev-parse --shared-index-path can freshen its base.
    if crate::git::desktop_index::shared_marker(&page.git_dir)? {
        input.verify_member()?;
        return Ok(Review {
            branch: input.branch.clone(),
            head: input.head.clone(),
            blockers: vec!["Split indexes require a different commit workflow.".into()],
            ..Review::default()
        });
    }
    let changes = page
        .changes
        .ok_or_else(|| invalid("Git status unavailable. Reload the work target."))?;
    let index = crate::git::desktop_index::Snapshot::capture(&page.git_dir)?;
    index.verify(input.head.len() / 2, false)?;
    let index_hash = hash(index.bytes());
    let mut blockers = Vec::new();
    // A forced checkout can put one ref under several worktrees. Moving it
    // here would silently change the other checkout's HEAD against its index.
    if page
        .worktrees
        .iter()
        .filter(|tree| tree.branch.as_deref() == Some(input.branch.as_str()))
        .count()
        != 1
    {
        blockers.push("This branch is checked out in multiple worktrees.".into());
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
    ] {
        if exists(&page.git_dir.join(marker))? {
            blockers.push(format!(
                "Finish the in-progress Git operation ({marker}) first."
            ));
            break;
        }
    }

    let mut staged = BTreeSet::new();
    let mut excluded = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for file in &changes {
        if !seen.insert(&file.path) {
            blockers.push(format!("Resolve multiple states for {} first.", file.path));
        }
        if file.conflict {
            blockers.push(format!("Resolve the conflict in {} first.", file.path));
            continue;
        }
        if file.index != ' ' && file.index != '?' {
            staged.insert(file.path.clone());
        }
        if file.worktree != ' ' {
            excluded.insert(file.path.clone());
        }
    }
    let selected: BTreeSet<_> = input.selected.iter().cloned().collect();
    if staged.is_empty() {
        blockers.push("Nothing is staged. Stage changes in Git before committing.".into());
    } else if input.scope == CommitScope::Selected {
        if selected.is_empty()
            || selected.len() != input.selected.len()
            || !selected.is_subset(&staged)
        {
            blockers.push(
                "Choose one or more staged paths. Exclude unstaged and untracked paths.".into(),
            );
        }
    } else if selected != staged || selected.len() != input.selected.len() {
        blockers
            .push("Select exactly the staged paths. Draft choices never change the index.".into());
    }

    let included = if input.scope == CommitScope::Selected {
        staged.intersection(&selected).cloned().collect()
    } else {
        staged.clone()
    };
    let remaining_staged: Vec<_> = staged.difference(&included).cloned().collect();
    let author = identity(&git, &page.path, "GIT_AUTHOR_IDENT", &mut blockers);
    let committer = identity(&git, &page.path, "GIT_COMMITTER_IDENT", &mut blockers);
    // An unmerged index has several entries per file and no single candidate.
    let (staged_entries_hash, staged_diff, unstaged_diff) =
        if changes.iter().any(|file| file.conflict) {
            (String::new(), String::new(), String::new())
        } else {
            let view = WorktreeGit::new(&page.path, &page.git_dir, page.head.as_deref())?;
            let (entries, patch) =
                staged_patch(&git, input, &included, &staged, &mut blockers, &view)?;
            let mut working = diff_command(&git, &page.path);
            view.isolate(&mut working);
            working.arg("--");
            let bytes = bounded_output(working, None, MAX_DIFF_BYTES as u64)?;
            view.recheck()?;
            (entries, patch, patch_text(&bytes)?)
        };
    let worktree_hash = working_files(&page.path, &changes)?;
    if crate::git::desktop_index::Snapshot::capture(&page.git_dir)? != index {
        return Err(invalid(
            "The index changed during review. Reload the work target.",
        ));
    }
    input.verify_member()?;
    Ok(Review {
        branch: input.branch.clone(),
        head: input.head.clone(),
        author,
        committer,
        staged_paths: included.into_iter().collect(),
        remaining_staged,
        staged_diff,
        unstaged_diff,
        excluded: excluded.into_iter().collect(),
        blockers,
        index_hash,
        staged_entries_hash,
        worktree_hash,
    })
}

fn identity(git: &Git, path: &Path, name: &str, blockers: &mut Vec<String>) -> String {
    let output = git.run_bytes_in(
        path,
        [
            "--no-lazy-fetch",
            "-c",
            "user.useConfigOnly=true",
            "var",
            name,
        ],
    );
    // The commit time is assigned at execution. Identity must stay stable
    // across the user's time spent reading the preview.
    if let Some(person) = output
        .as_ref()
        .ok()
        .and_then(|result| std::str::from_utf8(&result.stdout).ok())
        .and_then(|text| text.rsplit_once("> "))
        .map(|(person, _)| person)
    {
        return format!("{person}>");
    }
    blockers.push(format!(
        "Configure a Git name and email for {name} before committing."
    ));
    String::new()
}

pub(super) fn diff_command(git: &Git, path: &Path) -> Command {
    let mut command = git.read_command();
    // Porcelain diff can write stat-only refreshes even with optional
    // locks disabled. A review must leave the live index byte-identical.
    command.arg("-C").arg(path).env("LC_ALL", "C").args([
        "--no-lazy-fetch",
        "--no-replace-objects",
        "--literal-pathspecs",
        "-c",
        "core.quotePath=false",
        "-c",
        "diff.autoRefreshIndex=false",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-relative",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--full-index",
        "--no-abbrev",
        "--find-renames=50%",
        "--ignore-submodules=none",
        "--submodule=short",
    ]);
    command
}

pub(super) fn read_diff(mut command: Command) -> Result<Vec<u8>> {
    let (mut child, timer) = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .traced_spawn()?;
    let mut data = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take((MAX_DIFF_BYTES + 1) as u64)
        .read_to_end(&mut data);
    if read.is_err() || data.len() > MAX_DIFF_BYTES {
        let _ = child.kill();
    }
    let status = child.wait()?;
    timer.finish(status);
    read?;
    if data.len() > MAX_DIFF_BYTES {
        return Err(invalid(
            "Diff exceeds 1 MiB. A partial review cannot authorize a commit.",
        ));
    }
    if !status.success() {
        return Err(invalid("Git could not produce a complete diff."));
    }
    Ok(data)
}

fn staged_patch(
    git: &Git,
    input: &CommitInput,
    included: &BTreeSet<String>,
    staged: &BTreeSet<String>,
    blockers: &mut Vec<String>,
    view: &WorktreeGit<'_>,
) -> Result<(String, String)> {
    // An empty filter means every path to Git. Never broaden a selection.
    if included.is_empty() && !staged.is_empty() {
        return Ok((String::new(), String::new()));
    }
    // Never let diff reuse a same-size working file as an optimization for
    // a staged blob. Read the same verified copy as the working diff.
    let empty = tempfile::tempdir()?;
    let mut command = diff_command(git, empty.path());
    view.cached_index(&mut command);
    command
        .env("GIT_DIR", &input.git_dir)
        .env("GIT_WORK_TREE", empty.path());
    command.args(["--cached", "--raw", "-z", "--patch", &input.head, "--"]);
    if included != staged {
        command.args(included);
    }
    let raw = read_diff(command)?;
    if raw.is_empty() && staged.is_empty() {
        return Ok((String::new(), String::new()));
    }
    // NUL-separated raw records end with an extra NUL before the patch.
    let end = raw
        .windows(2)
        .position(|b| b == b"\0\0")
        .ok_or_else(|| invalid("Missing staged patch."))?;
    let (metadata, body) = raw.split_at(end);
    if changed_paths(metadata)? != *included {
        return Err(invalid("Staged paths changed. Reload the work target."));
    }
    let patch = patch_text(&body[2..])?;
    let headers = patch
        .lines()
        .filter(|line| line.starts_with("diff --git "))
        .count();
    if headers != included.len() {
        blockers.push("Cannot review all staged changes as one complete patch.".into());
    }
    if patch.lines().any(|line| line.starts_with("Binary files ")) {
        blockers.push("Binary staged changes cannot be reviewed here.".into());
    }
    let digest = hash(metadata);
    if included != staged {
        // Validate omitted entries as well as the paths shown in the patch.
        subset::index_updates(input, included, staged, &digest, view)?;
    }
    Ok((digest, patch))
}

fn patch_text(bytes: &[u8]) -> Result<String> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| invalid("Only UTF-8 patches can be reviewed."))?;
    if text.contains('\0') {
        return Err(invalid("Binary content cannot be reviewed as text."));
    }
    Ok(text.to_owned())
}

fn changed_paths(metadata: &[u8]) -> Result<BTreeSet<String>> {
    let text =
        std::str::from_utf8(metadata).map_err(|_| invalid("Invalid staged path encoding."))?;
    let mut records = text.split('\0');
    let mut paths = BTreeSet::new();
    while let Some(header) = records.next() {
        let fields: Vec<_> = header
            .trim_start_matches(':')
            .split_ascii_whitespace()
            .collect();
        let [old, new, _, _, status] = fields.as_slice() else {
            return Err(invalid("Incomplete staged metadata."));
        };
        if ![old, new]
            .iter()
            .all(|mode| matches!(**mode, "000000" | "100644" | "100755" | "120000"))
        {
            return Err(invalid(
                "Submodules and unsupported index entries cannot be committed here.",
            ));
        }
        if status.starts_with(['R', 'C']) {
            records
                .next()
                .ok_or_else(|| invalid("Missing rename source."))?;
        }
        let path = records
            .next()
            .ok_or_else(|| invalid("Missing staged path."))?;
        if !paths.insert(path.to_owned()) {
            return Err(invalid("Duplicate staged path."));
        }
    }
    Ok(paths)
}

fn working_files(root: &Path, changes: &[FileChange]) -> Result<String> {
    let mut hash = Sha256::new();
    // Never use an unverified draft path for disk reads. Untracked paths
    // are excluded by name. Only tracked files need content fingerprints.
    hash.update(serde_json::to_vec(changes)?);
    for change in changes.iter().filter(|c| c.index != '?') {
        for name in change.original.iter().chain([&change.path]) {
            hash_working_entry(&mut hash, root, name)?;
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn hash_working_entry(hash: &mut Sha256, root: &Path, name: &str) -> Result<()> {
    // A symlink at an ancestor of a removed tracked file must not cause a
    // read outside the checkout. For a leaf symlink, only the link text matters.
    let mut full = root.to_owned();
    let mut parts = Path::new(name).components().peekable();
    while let Some(part) = parts.next() {
        if !matches!(part, Component::Normal(_)) {
            return Err(invalid("Invalid relative path in Git status."));
        }
        full.push(part);
        let metadata = match fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                hash.update(b"missing");
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        };
        if parts.peek().is_some() {
            if !metadata.is_dir() {
                return Err(invalid("A changed path has a non-directory ancestor."));
            }
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            hash.update(metadata.permissions().mode().to_be_bytes());
        }
        if metadata.is_symlink() {
            hash.update(Sha256::digest(
                fs::read_link(&full)?.as_os_str().as_encoded_bytes(),
            ));
        } else if metadata.is_file() {
            hash.update(file_hash(&full)?);
        } else {
            return Err(invalid(
                "Cannot review a changed submodule, directory or special file.",
            ));
        }
    }
    Ok(())
}

fn file_hash(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut block = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut block)?;
        if count == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&block[..count]);
    }
}
