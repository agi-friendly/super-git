//! One observed change in the pinned checkout. A diff is never approval to
//! stage or commit, even when the draft has the same path selected.
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    bounded_output, changes, checkout, filters::WorktreeGit, full_id, invalid, offline,
    worktree_generation, FileChange, Git, LogPage, LogRequest, Result,
};

#[cfg(test)]
mod staged_blob_tests;
mod working_set;
pub use working_set::{inspect_working_set, WorkingEdit};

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

#[derive(Clone, Debug, Deserialize)]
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

    fn staged_edit(&self) -> bool {
        self.side == Side::Staged
            && self.change.index == 'M'
            && matches!(self.change.worktree, ' ' | 'M')
            && !self.change.conflict
            && self.change.original.is_none()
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

/// Both sides of a selected modification read from the same private index.
/// Only the staged side describes proposed content. This is not a plan.
pub struct StagedContent {
    pub blob: String,
    pub patch: String,
    pub excluded_patch: String,
}

pub fn inspect_staged_content(request: Request, index: &[u8; 32]) -> Result<StagedContent> {
    if !request.staged_edit() {
        return Err(invalid("Review requires one staged modification.").into());
    }
    let git = Git::default();
    let page = request.target(&git)?;
    let view = changes::verified_view(&page, true)?;
    if !view.matches_index(index) {
        return Err(invalid(STALE).into());
    }
    let status = changes::status_in(&git, &page, &view)?;
    request.verify_row(&status)?;
    let read_working = || {
        (request.change.worktree == 'M')
            .then(|| working_file(&page.path, &request.change.path))
            .transpose()
    };
    let working = read_working()?;
    let (patch, id) = tracked(&git, &request, &view)?;
    let blob = id
        .filter(|_| complete_text(&patch))
        .ok_or_else(|| invalid("Review requires a complete regular-file text change."))?;
    let excluded_patch = if working.is_some() {
        let (excluded, from) = tracked(
            &git,
            &Request {
                side: Side::Unstaged,
                ..request.clone()
            },
            &view,
        )?;
        if from.as_ref() != Some(&blob) || !complete_text(&excluded) {
            return Err(invalid(STALE).into());
        }
        excluded
    } else {
        String::new()
    };
    if changes::status_in(&git, &page, &view)? != status || read_working()? != working {
        return Err(invalid(STALE).into());
    }
    view.recheck()?;
    request.target(&git)?;
    Ok(StagedContent {
        blob,
        patch,
        excluded_patch,
    })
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
        _ => tracked(&git, &request, &view)?.0,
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

fn tracked(
    git: &Git,
    request: &Request,
    view: &WorktreeGit<'_>,
) -> Result<(String, Option<String>)> {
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
    let blobs = verified_blobs(request, &raw)?;
    for id in [blobs.from, blobs.to] {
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
    let patch = String::from_utf8(body.to_vec())
        .map_err(|_| invalid("Only UTF-8 text patches can be displayed."))?;
    let blob = match request.side {
        Side::Staged => blobs.staged_id(request, &patch),
        Side::Unstaged => blobs.working_base(&patch),
    };
    Ok((patch, blob))
}

struct Blobs<'a> {
    from: &'a str,
    to: &'a str,
    edit_mode: Option<&'a str>,
}

impl Blobs<'_> {
    // A raw working diff reports a zero destination. The patch header
    // supplies the computed working ID and must share the same base.
    fn working_base(&self, patch: &str) -> Option<String> {
        let mode = self.edit_mode?;
        let ids = patch
            .split('\n')
            .nth(1)?
            .strip_prefix("index ")?
            .strip_suffix(&format!(" {mode}"))?;
        let (base, working) = ids.split_once("..")?;
        (base == self.from
            && full_id(working)
            && base.len() == working.len()
            && base != working
            && self.to.len() == base.len()
            && self.to.bytes().all(|b| b == b'0'))
        .then(|| base.to_owned())
    }

    fn staged_id(&self, request: &Request, patch: &str) -> Option<String> {
        // Only the raw record repeated by --patch can identify the index
        // version. The displayed patch is content, never an object selector.
        let head = request.head.as_deref()?;
        let mode = self.edit_mode?;
        if !request.staged_edit()
            || self.from == self.to
            || ![head, self.from, self.to].iter().all(|id| {
                id.len() == head.len()
                    && full_id(id)
                    && !id.bytes().any(|b| b.is_ascii_uppercase())
                    && !id.bytes().all(|b| b == b'0')
            })
        {
            return None;
        }
        let expected = format!("index {}..{} {mode}", self.from, self.to);
        if patch.split('\n').nth(1)? != expected {
            return None;
        }
        Some(self.to.to_owned())
    }
}

// Literal Git pathspecs can still match an entire directory. Require one
// exact NUL-delimited record, including the source of a staged rename.
fn verified_blobs<'a>(request: &Request, raw: &'a [u8]) -> io::Result<Blobs<'a>> {
    let text = std::str::from_utf8(raw).map_err(|_| invalid(STALE))?;
    let mut fields = text.split_terminator('\0');
    let header = fields.next().ok_or_else(|| invalid(STALE))?;
    let words = header.split(' ').collect::<Vec<_>>();
    let [old_mode, new_mode, from, to, code] = words.as_slice() else {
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
    let regular_edit = *code == "M"
        && matches!(*new_mode, "100644" | "100755")
        && old_mode.strip_prefix(':') == Some(*new_mode);
    Ok(Blobs {
        from,
        to,
        edit_mode: regular_edit.then_some(*new_mode),
    })
}

// Review needs the complete text, including every hunk. Ordinary inspection
// may still show Git's binary or mode-only summary.
fn complete_text(patch: &str) -> bool {
    let mut hunks = patch.split("\n@@ -");
    let mut lines = hunks.next().unwrap_or_default().split('\n');
    if !patch.ends_with('\n')
        || !lines.next().is_some_and(|s| s.starts_with("diff --git "))
        || !lines.next().is_some_and(|s| s.starts_with("index "))
        || !lines.next().is_some_and(|s| s.starts_with("--- "))
        || !lines.next().is_some_and(|s| s.starts_with("+++ "))
        || lines.next().is_some()
    {
        return false;
    }
    let mut found = false;
    for hunk in hunks {
        let mut lines = hunk.split_terminator('\n');
        let Some(expected) = lines.next().and_then(hunk_counts) else {
            return false;
        };
        let (mut removed, mut added, mut context) = (0, 0, 0);
        let mut allow_marker = false;
        for line in lines {
            match line.as_bytes().first() {
                Some(b' ') => context += 1,
                Some(b'-') => removed += 1,
                Some(b'+') => added += 1,
                _ if allow_marker && line == "\\ No newline at end of file" => {
                    allow_marker = false;
                    continue;
                }
                _ => return false,
            }
            allow_marker = true;
        }
        if removed + added == 0 || expected != (removed + context, added + context) {
            return false;
        }
        found = true;
    }
    found
}

fn hunk_counts(header: &str) -> Option<(usize, usize)> {
    fn count(range: &str) -> Option<usize> {
        let (start, size) = range.split_once(',').unwrap_or((range, "1"));
        if !start
            .bytes()
            .chain(size.bytes())
            .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let start = start.parse::<usize>().ok()?;
        let size = size.parse::<usize>().ok()?;
        (start > 0 || size == 0).then_some(size)
    }
    let (ranges, context) = header.split_once(" @@")?;
    if !context.is_empty() && !context.starts_with(' ') {
        return None;
    }
    let (before, after) = ranges.split_once(" +")?;
    Some((count(before)?, count(after)?))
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
