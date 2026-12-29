//! The live file list needs the same commit and first parent as Details.
//! No file contents or patch need to be requested to establish this list.
use std::collections::HashSet;
use std::path::Path;

use serde::Serialize;

use super::{
    command, invalid, metadata, oid, utf8, ChangedFile, CommitDetails, FIRST_PARENT, MAX_BYTES,
};
use crate::git::log::bounded_output;
use crate::Result;

const MAX_PATHS: usize = 4096;
const MAX_PATH_BYTES: usize = 4096;
const INVALID: &str = "Cannot verify the complete list of changed Git paths.";
const LIMIT: &str = "The changed paths exceed 4,096 entries or 1 MiB.";

#[derive(Debug, Serialize)]
pub struct ChangedPaths {
    pub sha: String,
    pub parents: Vec<String>,
    pub files: Vec<ChangedFile>,
}

impl ChangedPaths {
    pub(super) fn project(details: CommitDetails) -> Result<Self> {
        let result = Self {
            sha: details.sha,
            parents: details.parents,
            files: details.files,
        };
        // Escaped paths can cost considerably more than raw NUL records.
        if serde_json::to_vec(&result)?.len() as u64 > MAX_BYTES {
            return Err(invalid(LIMIT).into());
        }
        Ok(result)
    }
}

fn read(path: &Path, args: &[&str]) -> Result<Vec<u8>> {
    // A warning about an incomplete tree must never look like no changes.
    bounded_output(command(path, args), None, MAX_BYTES)
}

pub(super) fn read_commit(path: &Path, sha: &str) -> Result<CommitDetails> {
    let mut details = metadata(path, sha, read)?;
    read_changes(path, &mut details, MAX_BYTES)?;
    Ok(details)
}

// Only call between two complete page checks. The validated object must
// agree with every displayed parent, even though the comparison uses just
// the first. Do not walk from HEAD again for each row in the same page.
pub(in crate::git) fn selected_paths(
    path: &Path,
    sha: &str,
    parents: &[String],
    remaining: u64,
    check: impl Fn() -> Result<()>,
) -> Result<(ChangedPaths, u64)> {
    if !matches!(sha.len(), 40 | 64) || !oid(sha, sha.len()) || remaining == 0 {
        return Err(invalid(INVALID).into());
    }
    let mut details = metadata(path, sha, read)?;
    if details.parents != parents {
        return Err(invalid(INVALID).into());
    }
    check()?;
    let used = read_changes(path, &mut details, remaining.min(MAX_BYTES))?;
    Ok((ChangedPaths::project(details)?, used))
}

fn read_changes(path: &Path, details: &mut CommitDetails, limit: u64) -> Result<u64> {
    let base = details.parents.first().map_or("--root", String::as_str);
    let mut args = FIRST_PARENT.to_vec();
    args.extend([base, &details.sha, "--"]);
    let raw = bounded_output(command(path, &args), None, limit)?;
    details.files = parse(&raw, details.sha.len())?;
    Ok(raw.len() as u64)
}

fn status(header: &str, width: usize) -> Result<&str> {
    let mut fields = header
        .strip_prefix(':')
        .ok_or_else(|| invalid(INVALID))?
        .split(' ');
    let (Some(old_mode), Some(new_mode), Some(old), Some(new), Some(code), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(invalid(INVALID).into());
    };
    let valid = |mode: &str, id: &str| {
        matches!(mode, "000000" | "100644" | "100755" | "120000" | "160000")
            && oid(id, width)
            && (mode == "000000") == id.bytes().all(|b| b == b'0')
    };
    if !valid(old_mode, old) || !valid(new_mode, new) {
        return Err(invalid(INVALID).into());
    }
    match code {
        "A" if old_mode == "000000" && new_mode != "000000" => Ok(code),
        "D" if new_mode == "000000" && old_mode != "000000" => Ok(code),
        "M" | "T" if old_mode != "000000" && new_mode != "000000" => Ok(code),
        _ => Err(invalid(INVALID).into()),
    }
}

fn parse(raw: &[u8], width: usize) -> Result<Vec<ChangedFile>> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let records = utf8(raw)?
        .strip_suffix('\0')
        .ok_or_else(|| invalid(INVALID))?;
    let mut fields = records.split('\0');
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    while let Some(header) = fields.next() {
        if files.len() == MAX_PATHS {
            return Err(invalid(LIMIT).into());
        }
        let code = status(header, width)?;
        let path = fields.next().ok_or_else(|| invalid(INVALID))?;
        // These are display-only Git names. Do not use the host OS path
        // parser, case folding or Unicode normalization as identity.
        if path.len() > MAX_PATH_BYTES
            || path
                .split('/')
                .any(|part| matches!(part, "" | "." | "..") || part.eq_ignore_ascii_case(".git"))
            || !seen.insert(path)
        {
            return Err(invalid(INVALID).into());
        }
        files.push(ChangedFile {
            path: path.into(),
            status: code.into(),
        });
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_nul_records_with_valid_names_and_modes_are_displayed() {
        for width in [40, 64] {
            let zero = "0".repeat(width);
            let id = "a".repeat(width);
            let prefix = format!(":000000 100644 {zero} {id} A\0");
            let record = format!("{prefix}별빛/guide\0");
            assert_eq!(parse(record.as_bytes(), width).unwrap().len(), 1);
            for name in [
                "",
                ".",
                "..",
                "a/../b",
                "/outside",
                ".git/config",
                "a//b",
                "a/",
            ] {
                assert!(parse(format!("{prefix}{name}\0").as_bytes(), width).is_err());
            }
            for invalid in [
                record.trim_end_matches('\0').to_owned(),
                record.repeat(2),
                record.replace(" A\0", " R100\0"),
                record.replace("100644", "999999"),
                record.replace(&id, &zero),
                format!("{prefix}{}\0", "a".repeat(MAX_PATH_BYTES + 1)),
            ] {
                assert!(parse(invalid.as_bytes(), width).is_err());
            }
            let mut invalid = prefix.as_bytes().to_vec();
            invalid.extend([0xff, 0]);
            assert!(parse(&invalid, width).is_err());
        }
    }
}
