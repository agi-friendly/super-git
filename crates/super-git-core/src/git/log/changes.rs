use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;

use super::{bounded_read, invalid};
use crate::git::command::Git;
use crate::git::status::is_conflict;
use crate::Result;

#[derive(Debug, Serialize)]
pub struct FileChange {
    pub path: String,
    pub original: Option<String>,
    pub index: char,
    pub worktree: char,
    pub conflict: bool,
}

pub(super) fn read(
    git: &Git,
    path: &Path,
    read_only_dir: Option<&Path>,
) -> Result<Vec<FileChange>> {
    Ok(parse(&status(git, path, read_only_dir)?)?)
}

pub(super) fn status(git: &Git, path: &Path, read_only_dir: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(dir) = read_only_dir {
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
    // A status command can run arbitrary clean/process filters. Ignoring a
    // filter would also produce untrustworthy comparisons to staged blobs.
    let filters = git.try_run_in(
        path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "config",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(clean|process|smudge)$",
        ],
    )?;
    if filters.success {
        return Err(invalid("Status skipped because external Git filters are configured.").into());
    }
    if filters.status != Some(1) || !filters.stderr.is_empty() {
        return Err(invalid("Cannot verify Git filters.").into());
    }
    // A submodule has independent filters. Do not descend into it or
    // advertise a clean parent after ignoring its unverified dirty state.
    let modes = bounded_read(git, path, &["ls-files", "-z", "--format=%(objectmode)"])?;
    if modes.split(|b| *b == 0).any(|mode| mode == b"160000") {
        return Err(invalid("Submodule status requires separate inspection.").into());
    }
    bounded_read(
        git,
        path,
        &[
            "-c",
            "status.submoduleSummary=false",
            "-c",
            "core.untrackedCache=false",
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--renames",
            "--ignore-submodules=dirty",
        ],
    )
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
        if record.len() < 4 || !b" MTADRCU?".contains(&x) || !b" MTADRCU?".contains(&y) {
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
