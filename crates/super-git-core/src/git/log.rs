//! A local, single-HEAD log. History-edit limits belong to write planning.
use crate::git::command::metrics::{self, Kind};
#[cfg(any(not(windows), test))]
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::config::store::repository_id;
use crate::git::command::trace::TraceCommand;
use crate::git::command::Git;
#[cfg(not(windows))]
use crate::git::repository::normalize_existing_path;
use crate::git::worktree::parse_worktree_list;
use crate::model::WorktreeInfo;
use crate::Result;

#[cfg(all(unix, feature = "branch-practice"))]
pub mod branches;
pub mod catalog;
mod changes;
pub mod checkpoint;
pub mod committed_patch;
mod coordinates;
pub mod cues;
pub mod files;
pub(crate) mod filters;
pub mod locate;
pub mod overview;
#[cfg(all(target_os = "macos", feature = "primary-logs"))]
pub mod primary_page;
pub mod refs;
#[cfg(all(windows, feature = "changes-practice"))]
pub mod sample_handle;
#[cfg(windows)]
mod windows_identity;
pub mod working_diff;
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    pub tip: String,
    pub offset: usize,
    pub snapshot: String,
    pub member_id: String,
    pub next_sha: String,
    pub next_parents: Vec<String>,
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
    pub snapshot: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shallow: Option<bool>,
    pub next: Option<Cursor>,
    pub selection_available: bool,
    pub changes: Option<Vec<FileChange>>,
    pub changes_error: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(
    all(target_os = "macos", feature = "primary-logs"),
    derive(Deserialize)
)]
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
#[cfg(not(any(unix, windows)))]
fn repository_instance(_common: &std::path::Path) -> io::Result<String> {
    Ok(String::new())
}

#[cfg(windows)]
fn repository_instance(common: &Path) -> io::Result<String> {
    windows_identity::generation(common)
}

/// A common repository can outlive a linked checkout. Bind both the
/// working directory and its own Git directory, using the same identity
/// that the first family catalog used for existing profiles.
pub fn worktree_generation(path: &Path, git_dir: &Path) -> io::Result<String> {
    #[cfg(windows)]
    {
        let _ = (path, git_dir);
        Err(invalid(
            "Cannot verify local directory generation for Windows writes.",
        ))
    }
    #[cfg(not(windows))]
    read_member_generation(path, git_dir)
}

/// Identity for offline browsing only. Windows write approval requires
/// its own validated locking and replacement contract.
pub fn read_member_generation(path: &Path, git_dir: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(b"super-git.family.member.v1");
    for dir in [path, git_dir] {
        #[cfg(not(windows))]
        if !dir.is_absolute() || !fs::symlink_metadata(dir)?.is_dir() {
            return Err(invalid("Expected a local checkout and Git directory."));
        }
        #[cfg(windows)]
        let generation = windows_identity::exact_generation(dir)?;
        #[cfg(not(windows))]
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

/// Reuse the local history identities after the sealed sample reader has
/// proved a fixed primary checkout. No Git command or directory discovery.
#[cfg(feature = "changes-practice")]
pub fn sample_coordinates(path: &Path) -> io::Result<(String, String, String)> {
    let admin = path.join(".git");
    Ok((
        repository_id(&admin),
        repository_instance(&admin)?,
        read_member_generation(path, &admin)?,
    ))
}

/// Windows native metadata access for a trusted, already resolved canonical
/// local path. No renderer authority and no Git invocation. Missing optional
/// metadata is distinguished from a redirected, aliased, changing or large file.
#[cfg(windows)]
pub fn read_local_metadata_exact(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    if !(1..=64 * 1024).contains(&limit) {
        return Err(invalid("Invalid local metadata read limit."));
    }
    match windows_identity::read_exact(path) {
        Ok(held) => held.read_bounded(limit as u64).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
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

fn canonical_git_dir(path: PathBuf) -> io::Result<PathBuf> {
    #[cfg(windows)]
    return windows_identity::directory(&path).map(|(path, _)| path);
    #[cfg(not(windows))]
    fs::canonicalize(path)
}

fn checkout(
    git: &Git,
    request: &LogRequest,
    expected_root: Option<&Path>,
) -> Result<(LogPage, PathBuf)> {
    let _phase = metrics::start(Kind::Checkout);
    #[cfg(not(windows))]
    let folder = normalize_existing_path(&request.path)?;
    #[cfg(windows)]
    let folder = windows_identity::directory(&request.path)?.0;
    #[cfg(windows)]
    let trusted_layout = {
        let _pre = metrics::start(Kind::NativePre);
        catalog::windows_preflight(&folder)?
    };
    // Only a bound, exact root can use the same working directory for all
    // three questions. A subfolder must still discover the top first.
    let (top, observed) = if coordinates::eligible(&folder, request, expected_root) {
        let locations = coordinates::read(git, &folder)?;
        (locations.top, Some((locations.common, locations.git_dir)))
    } else {
        let top = git.run_path_in(&folder, ["--no-lazy-fetch", "rev-parse", "--show-toplevel"])?;
        (top, None)
    };
    let path = canonical_git_dir(top)?;
    #[cfg(windows)]
    if !windows_identity::same_directory(&folder, &path) {
        return Err(invalid("Git found a different checkout from the selected marker.").into());
    }
    #[cfg(windows)]
    let mismatched_root =
        expected_root.is_some_and(|root| !windows_identity::same_directory(root, &path));
    #[cfg(not(windows))]
    let mismatched_root = expected_root.is_some_and(|root| root != path);
    if mismatched_root {
        return Err(invalid("Git found a different checkout from the selected marker.").into());
    }
    // Opening an admin path is allowed only after all top-level checks,
    // including native Windows identity, have accepted the same root.
    let (common, git_dir) = if let Some((common, admin)) = observed {
        if folder.as_os_str() != path.as_os_str() {
            return Err(invalid("The checkout root spelling changed.").into());
        }
        (canonical_git_dir(common)?, canonical_git_dir(admin)?)
    } else {
        let common = canonical_git_dir(git.run_path_in(
            &path,
            [
                "--no-lazy-fetch",
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
            ],
        )?)?;
        let git_dir = canonical_git_dir(git.run_path_in(
            &path,
            ["--no-lazy-fetch", "rev-parse", "--absolute-git-dir"],
        )?)?;
        (common, git_dir)
    };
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
    #[cfg(windows)]
    let worktrees = worktrees
        .into_iter()
        .map(|mut tree| {
            if let Ok((canonical, _)) = windows_identity::directory(&tree.path) {
                tree.path = canonical;
            }
            tree
        })
        .collect::<Vec<_>>();
    #[cfg(windows)]
    {
        let _post = metrics::start(Kind::NativePost);
        if trusted_layout != catalog::windows_preflight(&path)?
            || trusted_layout.0 != common
            || trusted_layout.1 != git_dir
        {
            return Err(invalid("Checkout metadata changed during inspection.").into());
        }
    }
    #[cfg(windows)]
    if worktrees
        .iter()
        .filter(|tree| !tree.bare && tree.path == path)
        .count()
        != 1
    {
        return Err(invalid("Ambiguous checkout in Git's list.").into());
    }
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
    if !request.metadata_only {
        // Worktree labels are decoded for display. A lossy or indirect
        // branch label must never become the identity of a history walk.
        if let Some(branch) = &current.branch {
            let direct = bounded_read(git, &path, &["symbolic-ref", "--no-recurse", "HEAD"])?;
            if direct != format!("refs/heads/{branch}\n").as_bytes() {
                return Err(
                    invalid("Cannot verify the checked-out branch. Reload the log.").into(),
                );
            }
        } else if !current.detached {
            return Err(invalid("Cannot verify detached HEAD. Reload the log.").into());
        }
    }
    let page = LogPage {
        family,
        instance: repository_instance(&common)?,
        #[cfg(any(unix, windows))]
        member_id: read_member_generation(&path, &git_dir)?,
        #[cfg(not(any(unix, windows)))]
        member_id: String::new(),
        name,
        path,
        git_dir,
        branch: current.branch.clone(),
        head,
        worktrees,
        commits: Vec::new(),
        snapshot: None,
        shallow: None,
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
    let (mut page, common) = checkout(&git, &request, expected_root)?;
    if let Some(cursor) = &request.cursor {
        if page.head.as_ref() != Some(&cursor.tip) {
            return Err(invalid("HEAD changed while browsing. Reload the log.").into());
        }
        if request.metadata_only
            || cursor.offset == 0
            || !cursor.offset.is_multiple_of(PAGE_SIZE)
            || cursor.offset > i32::MAX as usize
            || cursor.member_id != page.member_id
        {
            return Err(invalid("Invalid checkout or page boundary. Reload the log.").into());
        }
    }
    if !request.metadata_only {
        let (snapshot, shallow) = refs::head_snapshot(&page, &common)?;
        page.snapshot = Some(snapshot);
        page.shallow = Some(shallow);
        if let Some(cursor) = &request.cursor {
            if Some(&cursor.snapshot) != page.snapshot.as_ref() {
                return Err(invalid("Checkout or history changed. Reload the log.").into());
            }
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
    let Some(snapshot) = &page.snapshot else {
        return Ok(page);
    };
    if let Some(tip) = &page.head {
        let offset = request.cursor.as_ref().map_or(0, |cursor| cursor.offset);
        page.commits = read_head_commits(&git, &page.path, tip, offset)?;
        let first = page
            .commits
            .first()
            .ok_or_else(|| invalid("Missing history page. Reload the log."))?;
        // The extra row witnessed by the previous walk must still begin
        // this page, including the actual graph edges across the seam.
        let matches = match &request.cursor {
            Some(cursor) => first.sha == cursor.next_sha && first.parents == cursor.next_parents,
            None => &first.sha == tip,
        };
        if !matches {
            return Err(invalid("History order changed. Reload the log.").into());
        }
        if page.commits.len() > PAGE_SIZE {
            let witness = page.commits.remove(PAGE_SIZE);
            page.next = Some(Cursor {
                tip: tip.clone(),
                offset: offset + PAGE_SIZE,
                snapshot: snapshot.clone(),
                member_id: page.member_id.clone(),
                next_sha: witness.sha,
                next_parents: witness.parents,
            });
        }
        if let Some(sha) = &request.selection {
            // Avoid walking every page for a saved commit lost to a rewrite.
            page.selection_available = page.commits.iter().any(|row| row.sha == *sha)
                || (page.next.is_some()
                    && full_id(sha)
                    && sha.len() == tip.len()
                    && git
                        .try_run_in(
                            &page.path,
                            [
                                "--no-lazy-fetch",
                                "--no-replace-objects",
                                "merge-base",
                                "--is-ancestor",
                                sha,
                                tip,
                            ],
                        )?
                        .success);
        }
    }
    // Never publish rows for a checkout replaced during this walk, even
    // if the new folder or branch points to exactly the same object.
    let (after, common) = checkout(&git, &request, expected_root)?;
    if after.member_id != page.member_id || refs::head_snapshot(&after, &common)?.0 != *snapshot {
        return Err(invalid("Checkout or history changed while reading. Reload the log.").into());
    }
    Ok(page)
}

fn read_head_commits(git: &Git, path: &Path, tip: &str, offset: usize) -> Result<Vec<LogCommit>> {
    if !full_id(tip) {
        return Err(invalid("Invalid HEAD in worktree list.").into());
    }
    // One extra row distinguishes an exact page boundary from a continuation.
    // NUL framing keeps tabs, quotes and graph-like text out of the parser.
    let output = bounded_read(
        git,
        path,
        &[
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--no-decorate",
            "--no-patch",
            "--no-ext-diff",
            "--no-textconv",
            "--encoding=UTF-8",
            "-z",
            LOG_FORMAT,
            &format!("--skip={offset}"),
            &format!("--max-count={}", PAGE_SIZE + 1),
            tip,
            "--",
        ],
    )?;
    let commits = parse_log(&output)?;
    let mut seen = std::collections::HashSet::new();
    if commits.len() > PAGE_SIZE + 1
        || commits
            .iter()
            .any(|row| row.sha.len() != tip.len() || !seen.insert(&row.sha))
    {
        return Err(invalid("Inconsistent history page. Reload the log.").into());
    }
    Ok(commits)
}

fn parse_log(output: &[u8]) -> io::Result<Vec<LogCommit>> {
    let _phase = metrics::start(Kind::Parsing);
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
