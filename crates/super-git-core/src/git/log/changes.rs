use std::io;
use std::path::Path;

use serde::Serialize;

use super::invalid;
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

pub(super) fn read(git: &Git, path: &Path) -> Result<Vec<FileChange>> {
    let status = git.run_bytes_in(
        path,
        [
            "--no-lazy-fetch",
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--renames",
            "-z",
        ],
    )?;
    Ok(parse(&status.stdout)?)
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
