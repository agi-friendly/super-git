use std::fs;
use std::io;

use serde::{Deserialize, Serialize};

use super::{bounded_output, filters::WorktreeGit, invalid, offline, LogPage};
use crate::git::command::Git;
use crate::git::status::is_conflict;
use crate::Result;

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileChange {
    pub path: String,
    pub original: Option<String>,
    pub index: char,
    pub worktree: char,
    pub conflict: bool,
}

pub(super) fn read(git: &Git, page: &LogPage, read_only: bool) -> Result<Vec<FileChange>> {
    Ok(parse(&status(git, page, read_only)?)?)
}

pub(super) fn status(git: &Git, page: &LogPage, read_only: bool) -> Result<Vec<u8>> {
    let view = verified_view(page, read_only)?;
    let bytes = status_in(git, page, &view)?;
    view.recheck()?;
    Ok(bytes)
}

pub(super) fn verified_view(page: &LogPage, read_only: bool) -> Result<WorktreeGit<'_>> {
    if read_only {
        let dir = &page.git_dir;
        // Even rev-parse --shared-index-path updates the shared file's
        // timestamp, so do not open an index with a possible shared base.
        for entry in fs::read_dir(dir)? {
            if entry?
                .file_name()
                .as_encoded_bytes()
                .starts_with(b"sharedindex.")
            {
                return Err(invalid("Status unavailable: shared index metadata present.").into());
            }
        }
    }
    WorktreeGit::new(&page.path, &page.git_dir, page.head.as_deref())
}

pub(super) fn status_in(git: &Git, page: &LogPage, view: &WorktreeGit<'_>) -> Result<Vec<u8>> {
    let mut command = offline(git, &page.path);
    view.isolate(&mut command);
    command.args([
        "-c",
        "status.submoduleSummary=false",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--renames",
        "--ignore-submodules=dirty",
    ]);
    bounded_output(command, None, 8 * 1024 * 1024)
}

pub(super) fn parse(bytes: &[u8]) -> io::Result<Vec<FileChange>> {
    // Draft selections persist by path. Lossy decoding could associate a
    // selection with a different file, so reject the whole snapshot instead.
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("A changed path is not UTF-8."))?;
    if !text.is_empty() && !text.ends_with('\0') {
        return Err(invalid("Truncated status record."));
    }

    let mut records = text.split_terminator('\0');
    let mut files = Vec::new();
    while let Some(record) = records.next() {
        let [x, y, b' ', ..] = *record.as_bytes() else {
            return Err(invalid("Malformed status record."));
        };
        let valid = matches!(
            (x, y),
            (b'?', b'?')
                | (b'U', b'U' | b'A' | b'D')
                | (b'A' | b'D', b'U')
                | (b'D', b'D' | b' ')
                | (b'A', b'A')
                | (b' ', b'M' | b'T' | b'A' | b'D' | b'R' | b'C')
                | (b'M' | b'T' | b'A' | b'R' | b'C', b' ' | b'M' | b'T' | b'D')
        );
        if !valid || record.len() < 4 {
            return Err(invalid("Invalid status code or path."));
        }

        // In porcelain v1 with -z the destination comes before the source.
        let original = if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            let source = records
                .next()
                .filter(|path| !path.is_empty())
                .ok_or_else(|| invalid("Missing rename or copy source."))?;
            Some(source.to_owned())
        } else {
            None
        };
        files.push(FileChange {
            path: record[3..].to_owned(),
            original,
            index: x as char,
            worktree: y as char,
            conflict: is_conflict(x as char, y as char),
        });
    }
    Ok(files)
}
