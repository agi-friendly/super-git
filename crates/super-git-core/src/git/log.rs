//! A local, single-HEAD log. History-edit limits belong to write planning.
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::config::store::repository_id;
use crate::git::command::trace::TraceCommand;
use crate::git::command::Git;
use crate::git::repository::normalize_existing_path;
use crate::git::worktree::parse_worktree_list;
use crate::model::WorktreeInfo;
use crate::Result;

pub mod catalog;
mod changes;
pub mod checkpoint;
pub mod cues;
pub(crate) mod filters;
pub mod locate;
pub mod overview;
pub mod refs;
pub use changes::FileChange;

const PAGE_SIZE: usize = 100;

// Read both identities and their original offsets in the same walk. A
// rewritten commit may keep its author and change its committer. Keep
// the existing committer date and epoch for display and cross-log order.
const LOG_FORMAT: &str = "--format=%H%x00%P%x00%an%x00%cn%x00%aI%x00%cI%x00%cs%x00%ct%x00%s";

#[derive(Debug, Deserialize)]
pub struct LogRequest {
    pub path: PathBuf,
    pub family: Option<String>,
    pub git_dir: Option<PathBuf>,
    pub cursor: Option<Cursor>,
    pub selection: Option<String>,
    #[serde(default)]
    pub metadata_only: bool,
    #[serde(default)]
    pub include_changes: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Cursor {
    pub tip: String,
    pub offset: usize,
}

#[derive(Debug, Serialize)]
pub struct LogPage {
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub name: String,
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub worktrees: Vec<WorktreeInfo>,
    pub commits: Vec<LogCommit>,
    pub next: Option<Cursor>,
    pub selection_available: bool,
    pub changes: Option<Vec<FileChange>>,
    pub changes_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LogCommit {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub committer: String,
    pub authored_at: String,
    pub committed_at: String,
    pub date: String,
    pub timestamp: i64,
    pub subject: String,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn full_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

// The saved family identifies a path. Related commits also need to detect
// a replacement clone at that same path. All linked roots share this directory.
// Neither directory mtime nor ctime is stable when Git updates its contents.
#[cfg(unix)]
fn repository_instance(common: &std::path::Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::MetadataExt;

    let metadata = fs::metadata(common)?;
    let mut digest = Sha256::new();
    digest.update(b"super-git.local-instance.v1\0");
    digest.update(metadata.dev().to_be_bytes());
    digest.update(metadata.ino().to_be_bytes());
    if let Some(birth) = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
    {
        digest.update(birth.as_nanos().to_be_bytes());
    }
    Ok(format!("sha256:{:x}", digest.finalize()))
}

// Normal history remains usable where the stronger local check is unavailable.
#[cfg(not(unix))]
fn repository_instance(_common: &std::path::Path) -> io::Result<String> {
    Ok(String::new())
}

/// A common repository can outlive a linked checkout. Bind both the
/// working directory and its own Git directory, using the same identity
/// that the first family catalog used for existing profiles.
pub fn worktree_generation(path: &Path, git_dir: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"super-git.family.member.v1");
    for dir in [path, git_dir] {
        if !dir.is_absolute() || !fs::symlink_metadata(dir)?.is_dir() {
            return Err(invalid("Expected a local checkout and Git directory."));
        }
        let generation = repository_instance(dir)?;
        if generation.is_empty() {
            return Err(invalid("Cannot verify local directory generation."));
        }
        for field in [dir.as_os_str().as_encoded_bytes(), generation.as_bytes()] {
            digest.update((field.len() as u64).to_be_bytes());
            digest.update(field);
        }
    }
    Ok(format!("sha256:{:x}", digest.finalize()))
}

pub fn read_log(request: LogRequest) -> Result<LogPage> {
    read_page(request, false, None)
}

/// The desktop must also avoid side effects on split-index timestamps.
/// Existing write previews have their own split-index rejection contract.
pub fn read_desktop_log(request: LogRequest) -> Result<LogPage> {
    read_page(request, true, None)
}

/// An explicit picker has already located the nearest checkout marker.
/// Its absence or damage must not redirect the read to another repository.
pub fn read_desktop_log_at(request: LogRequest, expected_root: &Path) -> Result<LogPage> {
    read_page(request, true, Some(expected_root))
}

fn checkout(
    git: &Git,
    request: &LogRequest,
    expected_root: Option<&Path>,
) -> Result<(LogPage, PathBuf)> {
    let folder = normalize_existing_path(&request.path)?;
    // Refuse Git versions without offline reads, even on a partial clone.
    let path = fs::canonicalize(
        git.run_path_in(&folder, ["--no-lazy-fetch", "rev-parse", "--show-toplevel"])?,
    )?;
    if expected_root.is_some_and(|root| root != path) {
        return Err(invalid("Git found a different checkout from the selected marker.").into());
    }
    let common = fs::canonicalize(git.run_path_in(
        &path,
        [
            "--no-lazy-fetch",
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ],
    )?)?;
    let git_dir = fs::canonicalize(git.run_path_in(
        &path,
        ["--no-lazy-fetch", "rev-parse", "--absolute-git-dir"],
    )?)?;
    let family = repository_id(&common);
    // Git can discover a parent repository when a nested checkout disappears.
    // Never restore the old selection against that newly discovered root.
    if request.family.as_ref().is_some_and(|id| id != &family)
        || request.git_dir.as_ref().is_some_and(|dir| dir != &git_dir)
        || (request.family.is_some() && request.path != path)
    {
        return Err(invalid("Worktree identity changed. Open the folder explicitly.").into());
    }

    let output = git.run_bytes_in(
        &path,
        ["--no-lazy-fetch", "worktree", "list", "--porcelain", "-z"],
    )?;
    let worktrees = parse_worktree_list(&output.stdout);
    let current = worktrees
        .iter()
        .find(|tree| !tree.bare && tree.path == path)
        .ok_or_else(|| invalid("Cannot identify this worktree in Git's list."))?;
    let name = worktrees[0]
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let head = current
        .head
        .clone()
        .filter(|sha| !sha.bytes().all(|b| b == b'0'));
    // An unborn branch still has a symbolic HEAD. A broken branch ref
    // can also yield an all-zero object ID, but no branch name.
    if head.is_none() && current.branch.is_none() {
        return Err(invalid("Cannot resolve this worktree's HEAD.").into());
    }
    let page = LogPage {
        family,
        instance: repository_instance(&common)?,
        #[cfg(unix)]
        member_id: worktree_generation(&path, &git_dir)?,
        #[cfg(not(unix))]
        member_id: String::new(),
        name,
        path,
        git_dir,
        branch: current.branch.clone(),
        head,
        worktrees,
        commits: Vec::new(),
        next: None,
        selection_available: request.selection.is_none(),
        changes: None,
        changes_error: None,
    };
    Ok((page, common))
}

fn read_page(
    request: LogRequest,
    read_only: bool,
    expected_root: Option<&Path>,
) -> Result<LogPage> {
    let git = Git::default();
    let (mut page, _) = checkout(&git, &request, expected_root)?;
    if let Some(cursor) = &request.cursor {
        if page.head.as_ref() != Some(&cursor.tip) {
            return Err(invalid("HEAD changed while browsing. Reload the log.").into());
        }
    }
    // The pinned target can be unborn or different from the displayed log.
    // A failed status read must never be presented as an empty change list.
    if request.include_changes {
        match changes::read(&git, &page, read_only) {
            Ok(files) => page.changes = Some(files),
            Err(error) => page.changes_error = Some(error.to_string()),
        }
    }
    let Some(tip) = &page.head else {
        return Ok(page);
    };
    if !full_id(tip) {
        return Err(invalid("Invalid HEAD in worktree list.").into());
    }
    if request.metadata_only {
        return Ok(page);
    }
    let offset = request.cursor.map_or(0, |cursor| cursor.offset);
    // One extra row distinguishes an exact page boundary from a continuation.
    // NUL framing keeps tabs, quotes and graph-like text out of the parser.
    let output = git.run_bytes_in(
        &page.path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--no-decorate",
            "--no-patch",
            "--encoding=UTF-8",
            "-z",
            LOG_FORMAT,
            &format!("--skip={offset}"),
            &format!("--max-count={}", PAGE_SIZE + 1),
            tip,
            "--",
        ],
    )?;
    page.commits = parse_log(&output.stdout)?;
    if page.commits.len() > PAGE_SIZE {
        page.commits.truncate(PAGE_SIZE);
        page.next = Some(Cursor {
            tip: tip.clone(),
            offset: offset
                .checked_add(PAGE_SIZE)
                .ok_or_else(|| invalid("Invalid log offset."))?,
        });
    }
    if let Some(sha) = request.selection {
        // Avoid walking every page for a saved commit lost to a rewrite.
        page.selection_available = page.commits.iter().any(|row| row.sha == sha)
            || (page.next.is_some()
                && full_id(&sha)
                && sha.len() == tip.len()
                && git
                    .try_run_in(
                        &page.path,
                        [
                            "--no-lazy-fetch",
                            "--no-replace-objects",
                            "merge-base",
                            "--is-ancestor",
                            &sha,
                            tip,
                        ],
                    )?
                    .success);
    }
    Ok(page)
}

fn parse_log(output: &[u8]) -> io::Result<Vec<LogCommit>> {
    if !output.is_empty() && !output.ends_with(b"\0") {
        return Err(invalid("Truncated log record."));
    }
    let output = std::str::from_utf8(output).map_err(|_| invalid("Non-UTF-8 commit metadata."))?;
    let mut fields = output.split_terminator('\0');
    let mut rows = Vec::new();
    while let Some(sha) = fields.next() {
        let mut next = || {
            fields
                .next()
                .ok_or_else(|| invalid("Incomplete log record."))
        };
        let parents: Vec<_> = next()?.split_ascii_whitespace().map(String::from).collect();
        if !full_id(sha)
            || parents
                .iter()
                .any(|id| !full_id(id) || id.len() != sha.len())
        {
            return Err(invalid("Invalid commit or parent ID."));
        }
        rows.push(LogCommit {
            sha: sha.into(),
            parents,
            author: next()?.into(),
            committer: next()?.into(),
            authored_at: next()?.into(),
            committed_at: next()?.into(),
            date: next()?.into(),
            timestamp: next()?
                .parse()
                .map_err(|_| invalid("Invalid commit timestamp."))?,
            subject: next()?.into(),
        });
    }
    Ok(rows)
}

// A warning can mean a partially unreadable directory despite exit 0.
// Drain stderr concurrently, discarding private text and avoiding pipe deadlock.
fn bounded_read(git: &Git, path: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut command = offline(git, path);
    command.args(args);
    bounded_output(command, None, 8 * 1024 * 1024)
}

fn offline(git: &Git, path: &Path) -> Command {
    let mut command = git.read_command();
    command
        .arg("-C")
        .arg(path)
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_PAGER", "cat")
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_ATTR_SOURCE")
        .args(["--no-lazy-fetch", "--no-replace-objects"]);
    command
}

pub(crate) fn bounded_output(
    mut command: Command,
    input: Option<Vec<u8>>,
    limit: u64,
) -> Result<Vec<u8>> {
    let (mut child, timer) = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .traced_spawn()?;
    // check-attr can fill its output pipe before it has consumed the input.
    let writer = input.map(|data| {
        let mut pipe = child.stdin.take().expect("piped stdin");
        std::thread::spawn(move || pipe.write_all(&data))
    });
    let mut stderr = child.stderr.take().expect("piped stderr");
    let warnings = std::thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
    let mut data = Vec::new();
    let result = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(limit + 1)
        .read_to_end(&mut data);
    if result.is_err() || data.len() as u64 > limit {
        let _ = child.kill();
    }
    let status = child.wait()?;
    timer.finish(status);
    if let Some(handle) = writer {
        handle
            .join()
            .map_err(|_| invalid("Cannot send paths to Git."))??
    }
    result?;
    let warning_bytes = warnings
        .join()
        .map_err(|_| invalid("Cannot check Git warnings."))??;
    if !status.success() || warning_bytes != 0 || data.len() as u64 > limit {
        return Err(
            invalid("Git returned a warning, error or incomplete output. Status unknown.").into(),
        );
    }
    Ok(data)
}

#[cfg(test)]
mod tests;
