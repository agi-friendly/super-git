//! A selected commit changes the parent tree. The real index stays intact,
//! so paths left out of this commit keep exactly their original staged bytes.
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use super::execute::{command, object_id};
use super::review::{diff_command, read_diff};
use super::{hash, invalid, CommitInput, CommitScope, Review};
use crate::git::command::trace::TraceCommand;
use crate::git::command::Git;
use crate::git::log::filters::WorktreeGit;
use crate::Result;

/// Convert the cached raw delta to NUL-delimited update-index records.
/// Validate *all* entries, including the ones that stay staged. A path-limited
/// diff alone can turn one side of a rename into an ordinary add or delete.
pub(super) fn index_updates(
    input: &CommitInput,
    included: &BTreeSet<String>,
    staged: &BTreeSet<String>,
    reviewed_hash: &str,
    view: &WorktreeGit<'_>,
) -> Result<Vec<u8>> {
    if input.scope != CommitScope::Selected || included.is_empty() || !included.is_subset(staged) {
        return Err(invalid("Choose staged files for this commit.").into());
    }
    let mut diff = diff_command(&Git::default(), &input.path);
    view.cached_index(&mut diff);
    diff.args(["--cached", "--raw", "-z", &input.head, "--"]);
    let raw = read_diff(diff)?;
    let records =
        std::str::from_utf8(&raw).map_err(|_| invalid("Only UTF-8 paths can be committed."))?;
    let mut fields = records.split_terminator('\0');
    let mut paths = BTreeSet::new();
    let mut selected_raw = Vec::new();
    let mut updates = Vec::new();
    while let Some(header) = fields.next() {
        let columns: Vec<_> = header
            .trim_start_matches(':')
            .split_ascii_whitespace()
            .collect();
        let [old, new, _, oid, status] = columns.as_slice() else {
            return Err(invalid("Invalid staged file metadata.").into());
        };
        let regular = |mode: &str| matches!(mode, "100644" | "100755");
        let supported = match *status {
            "A" => *old == "000000" && regular(new),
            "D" => regular(old) && *new == "000000",
            "M" => regular(old) && regular(new),
            _ => false,
        };
        if !supported {
            return Err(invalid("Only regular file additions, edits and deletions support partial commits. Review renames and type changes together.").into());
        }
        let path = fields
            .next()
            .ok_or_else(|| invalid("Missing staged path."))?;
        if !paths.insert(path.to_owned()) {
            return Err(invalid("Duplicate staged path.").into());
        }
        if Path::new(path).ancestors().skip(1).any(|ancestor| {
            ancestor
                .to_str()
                .is_some_and(|prefix| staged.contains(prefix))
        }) {
            return Err(invalid("A file and directory exchange requires a full commit.").into());
        }
        if included.contains(path) {
            let id = object_id(oid.as_bytes(), input.head.len())?;
            // A deletion has mode zero and the null object ID. No working
            // filename is passed as an option or expanded as a path pattern.
            write!(updates, "{new} {id}\t{path}\0")?;
            write!(selected_raw, "{header}\0{path}\0")?;
        }
    }
    // The raw/patch separator in the preview excludes the final NUL.
    if paths != *staged || selected_raw.pop() != Some(0) || hash(&selected_raw) != reviewed_hash {
        return Err(invalid("Staged entries changed. Review the selection again.").into());
    }
    Ok(updates)
}

pub(super) fn selected_tree(input: &CommitInput, review: &Review) -> Result<String> {
    let included = review.staged_paths.iter().cloned().collect();
    let staged = review
        .staged_paths
        .iter()
        .chain(&review.remaining_staged)
        .cloned()
        .collect();
    let view = WorktreeGit::new(&input.path, &input.git_dir, Some(&input.head))?;
    let updates = index_updates(
        input,
        &included,
        &staged,
        &review.staged_entries_hash,
        &view,
    )?;
    view.recheck()?;
    let scratch = tempfile::tempdir()?;
    let index = scratch.path().join("index");
    let temporary = || {
        let mut cmd = command(input);
        cmd.env("GIT_INDEX_FILE", &index)
            .args(["-c", "core.splitIndex=false"]);
        cmd
    };
    if !temporary()
        .args(["read-tree", &input.head])
        .traced_output()?
        .status
        .success()
    {
        return Err(invalid("Cannot load the reviewed parent tree.").into());
    }
    let (mut updater, timer) = temporary()
        .args(["update-index", "-z", "--index-info"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .traced_spawn()?;
    let result = updater
        .stdin
        .take()
        .expect("piped input")
        .write_all(&updates);
    let status = updater.wait()?;
    timer.finish(status);
    result?;
    if !status.success() {
        return Err(invalid("Cannot apply the selected staged entries to the parent.").into());
    }
    let written = temporary().arg("write-tree").traced_output()?;
    if !written.status.success() {
        return Err(invalid("Cannot create the selected commit tree.").into());
    }
    let tree = object_id(&written.stdout, input.head.len())?;
    // Compare the entire candidate against its parent with no path filter.
    // Unexpected paths, modes and object IDs all invalidate the candidate.
    let mut verify = command(input);
    verify.args([
        "diff-tree",
        "-r",
        "--no-commit-id",
        "--raw",
        "-z",
        "--no-abbrev",
        "--no-renames",
        "--ignore-submodules=none",
        "--no-ext-diff",
        "--no-textconv",
        &input.head,
        &tree,
        "--",
    ]);
    let delta = read_diff(verify)?;
    if !delta
        .strip_suffix(b"\0")
        .is_some_and(|bytes| hash(bytes) == review.staged_entries_hash)
    {
        return Err(invalid("Candidate tree differs from the reviewed staged entries.").into());
    }
    Ok(tree)
}
