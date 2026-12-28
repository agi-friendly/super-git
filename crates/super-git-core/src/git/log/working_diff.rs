//! One observed change in the pinned checkout. A diff is never approval to
//! stage or commit, even when the draft has the same path selected.
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    bounded_output, changes, checkout, filters::WorktreeGit, full_id, invalid, offline,
    worktree_generation, FileChange, Git, LogPage, LogRequest, Result,
};

const STALE: &str = "The checkout or file changed. Reload the work target.";
const LARGE: &str = "The complete patch is unavailable or exceeds 1 MiB.";
const INPUT_LIMIT: u64 = 8 * 1024 * 1024;
const PATCH_LIMIT: u64 = 1024 * 1024;

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Staged,
    Unstaged,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub change: FileChange,
    pub side: Side,
}

#[derive(Debug, Serialize)]
pub struct Patch {
    pub side: Side,
    pub path: String,
    pub patch: String,
}

impl Request {
    fn target(&self, git: &Git) -> Result<LogPage> {
        if worktree_generation(&self.path, &self.git_dir)? != self.member_id {
            return Err(invalid(STALE).into());
        }
        let query = LogRequest {
            path: self.path.clone(),
            family: Some(self.family.clone()),
            git_dir: Some(self.git_dir.clone()),
            cursor: None,
            selection: None,
            metadata_only: false,
            include_changes: false,
        };
        let (page, _) = checkout(git, &query, Some(&self.path))?;
        if page.path.as_os_str() != self.path.as_os_str()
            || page.git_dir.as_os_str() != self.git_dir.as_os_str()
            || page.member_id != self.member_id
            || page.instance != self.instance
            || page.head != self.head
            || page.branch != self.branch
        {
            return Err(invalid(STALE).into());
        }
        Ok(page)
    }

    fn code(&self) -> char {
        match self.side {
            Side::Staged => self.change.index,
            Side::Unstaged => self.change.worktree,
        }
    }

    fn verify_row(&self, status: &[u8]) -> io::Result<()> {
        let rows = changes::parse(status)?;
        let mut matches = rows.iter().filter(|row| row.path == self.change.path);
        if matches.next() != Some(&self.change) || matches.next().is_some() {
            return Err(invalid(STALE));
        }
        if self.change.conflict {
            return Err(invalid("Resolve the conflict before comparing this file."));
        }
        if self.code() == ' ' || (self.side == Side::Staged && self.code() == '?') {
            return Err(invalid("No change on this side. Reload the work target."));
        }
        Ok(())
    }
}

pub fn inspect(request: Request) -> Result<Patch> {
    let git = Git::default();
    let page = request.target(&git)?;
    let view = changes::verified_view(&page, true)?;
    let status = changes::status_in(&git, &page, &view)?;
    request.verify_row(&status)?;

    // The porcelain codes alone cannot distinguish two consecutive edits.
    // Only the working side depends on the current file contents.
    let read_working = || {
        if request.side == Side::Unstaged && request.code() != 'D' {
            working_file(&page.path, &request.change.path).map(Some)
        } else {
            Ok(None)
        }
    };
    let working = read_working()?;
    let patch = match &working {
        Some((_, bytes)) if request.code() == '?' => untracked(bytes)?,
        _ => tracked(&git, &request, &view)?,
    };
    if changes::status_in(&git, &page, &view)? != status || read_working()? != working {
        return Err(invalid(STALE).into());
    }
    view.recheck()?;
    request.target(&git)?;
    Ok(Patch {
        side: request.side,
        path: request.change.path,
        patch,
    })
}

fn tracked(git: &Git, request: &Request, view: &WorktreeGit<'_>) -> Result<String> {
    // Git may reuse a matching-stat work file for an indexed blob. Bind
    // --cached to an empty working directory even for a partially staged file.
    let empty = (request.side == Side::Staged)
        .then(tempfile::tempdir)
        .transpose()?;
    let root = empty.as_ref().map_or(request.path.as_path(), |d| d.path());
    let diff = |patch: bool| {
        let mut cmd = offline(git, root);
        view.isolate(&mut cmd);
        cmd.env("LC_ALL", "C").args([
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
            "--raw",
            "-z",
        ]);
        if patch {
            cmd.arg("--patch");
        }
        if empty.is_some() {
            cmd.env("GIT_WORK_TREE", root).arg("--cached");
        }
        cmd.arg("--");
        if request.code() == 'R' {
            cmd.args(&request.change.original);
        }
        cmd.arg(&request.change.path);
        cmd
    };
    let raw = bounded_output(diff(false), None, 64 * 1024)?;
    for id in verified_blobs(request, &raw)? {
        if !id.bytes().all(|b| b == b'0') {
            let mut size = offline(git, root);
            view.isolate(&mut size);
            size.args(["cat-file", "-s", id]);
            let bytes = bounded_output(size, None, 32)?;
            let len = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok());
            if !len.is_some_and(|n| n <= INPUT_LIMIT) {
                return Err(invalid("Cannot compare blobs larger than 8 MiB.").into());
            }
        }
    }
    let output = bounded_output(diff(true), None, PATCH_LIMIT + raw.len() as u64 + 1)
        .map_err(|_| invalid(LARGE))?;
    let body = output
        .strip_prefix(raw.as_slice())
        .and_then(|body| body.strip_prefix(b"\0"))
        .filter(|body| body.starts_with(b"diff --git ") && !body.contains(&0))
        .ok_or_else(|| invalid(STALE))?;
    String::from_utf8(body.to_vec())
        .map_err(|_| invalid("Only UTF-8 text patches can be displayed.").into())
}

// Literal Git pathspecs can still match an entire directory. Require one
// exact NUL-delimited record, including the source of a staged rename.
fn verified_blobs<'a>(request: &Request, raw: &'a [u8]) -> io::Result<[&'a str; 2]> {
    let text = std::str::from_utf8(raw).map_err(|_| invalid(STALE))?;
    let mut fields = text.split_terminator('\0');
    let header = fields.next().ok_or_else(|| invalid(STALE))?;
    let words = header.split(' ').collect::<Vec<_>>();
    let [_, _, from, to, code] = words.as_slice() else {
        return Err(invalid(STALE));
    };
    if !header.starts_with(':')
        || !full_id(from)
        || !full_id(to)
        || !code.starts_with(request.code())
        || (request.code() == 'R' && fields.next() != request.change.original.as_deref())
        || fields.next() != Some(request.change.path.as_str())
        || fields.next().is_some()
        || !text.ends_with('\0')
    {
        return Err(invalid(STALE));
    }
    Ok([from, to])
}

#[cfg(unix)]
fn working_file(root: &Path, path: &str) -> io::Result<(u32, Vec<u8>)> {
    use rustix::fs::{open, openat, Mode, OFlags};
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    // Never follow a link or block on a named pipe supplied in place of
    // an untracked file. Open each directory relative to its verified parent.
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut parent = open(root, flags | OFlags::DIRECTORY, Mode::empty())?;
    let mut parts = path.split('/').peekable();
    while let Some(name) = parts.next() {
        if matches!(name, "" | "." | "..") {
            return Err(invalid(STALE));
        }
        if parts.peek().is_some() {
            parent = openat(parent, name, flags | OFlags::DIRECTORY, Mode::empty())?;
            continue;
        }
        let file = std::fs::File::from(openat(parent, name, flags, Mode::empty())?);
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(invalid(
                "Only regular working files without links can be compared.",
            ));
        }
        let mut bytes = Vec::new();
        file.take(INPUT_LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > INPUT_LIMIT {
            return Err(invalid("Cannot compare working files larger than 8 MiB."));
        }
        return Ok((metadata.mode(), bytes));
    }
    Err(invalid(STALE))
}

#[cfg(not(unix))]
fn working_file(_: &Path, _: &str) -> io::Result<(u32, Vec<u8>)> {
    Err(invalid("Cannot verify working files on this platform."))
}

fn untracked(bytes: &[u8]) -> io::Result<String> {
    if bytes.len() as u64 > PATCH_LIMIT {
        return Err(invalid(LARGE));
    }
    if bytes.contains(&0) {
        return Ok("Binary file • untracked. No text preview.".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("Cannot display non-UTF-8 text."))?;
    // An untracked path has no index entry. Show the bytes as stored,
    // without implying that Git add has already normalized or staged them.
    let mut patch = String::from("Untracked file • raw working copy\n");
    for line in text.split_inclusive('\n') {
        patch.push('+');
        patch.push_str(line);
    }
    if !text.is_empty() && !text.ends_with('\n') {
        patch.push_str("\n\\ No newline at end of file\n");
    }
    if patch.len() as u64 > PATCH_LIMIT {
        return Err(invalid(LARGE));
    }
    Ok(patch)
}
