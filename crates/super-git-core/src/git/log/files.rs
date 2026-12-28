//! Only a row in the current log page can anchor Files. The UI never supplies
//! a blob ID, a revision expression or a filesystem path to read.
use crate::git::command::metrics::{self, Kind};
use std::collections::HashSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::refs::{self, RefRequest};
use super::{bounded_output, full_id, invalid, offline, read_member_generation};
use crate::git::command::{os_path_from_bytes, Git};
use crate::Result;

pub mod blame;
pub mod selected;

mod history;
#[cfg(all(test, unix))]
mod tests;

const MAX_PATH: usize = 4096;
const MAX_BLOB: u64 = 256 * 1024;
const MAX_LIST: u64 = 2 * 1024 * 1024;
const INVALID_PATH: &str = "Choose a file or folder in this snapshot.";
const INVALID_TREE: &str = "Cannot verify the local Git tree.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    query: RefRequest,
    member_id: String,
    action: Action,
    token: String,
    revision: Option<String>,
    parent: Option<String>,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Tree,
    Blob,
    History,
    Diff,
}

#[derive(Default, Serialize)]
pub struct Files {
    selection: String,
    token: String,
    label: String,
    entries: Vec<Entry>,
    history: Vec<history::Row>,
    text: Option<String>,
    size: Option<u64>,
    notice: Option<String>,
    partial: bool,
}

#[derive(Serialize)]
struct Entry {
    token: String,
    name: String,
    mode: String,
    kind: &'static str,
    oid: String,
}

pub fn inspect(input: Request) -> Result<Files> {
    let query = &input.query;
    let selection = query
        .selection
        .as_deref()
        .filter(|id| full_id(id))
        .ok_or_else(|| invalid("Select one commit in the displayed log."))?;
    if query.offset >= 200_000 {
        return Err(invalid("Files supports the first 200,000 commits of a log.").into());
    }
    if query.scope.snapshot.as_ref().is_none_or(String::is_empty)
        || (input.action != Action::Diff && (input.revision.is_some() || input.parent.is_some()))
        || (input.action == Action::Diff && input.revision.is_none())
    {
        return Err(invalid("Use a current log snapshot and a valid Files operation.").into());
    }
    let path = decode(&input.token)?;
    let shallow = verify_row(&input, selection)?;
    let repo = &query.path;
    let mut result = Files {
        selection: selection.to_owned(),
        token: input.token.clone(),
        label: display(&path),
        ..Files::default()
    };
    let entry = if path.is_empty() {
        None
    } else {
        Some(lookup(repo, selection, &path)?)
    };
    let directory = entry.as_ref().is_none_or(|entry| entry.kind == "tree");
    match input.action {
        Action::Tree if directory => {
            let tree = entry.as_ref().map_or(selection, |e| &e.oid);
            list(repo, tree, &path, &mut result)?;
        }
        Action::Blob if !directory => blob(repo, entry.as_ref().unwrap(), &mut result)?,
        Action::History | Action::Diff => {
            history::read(&input, &path, directory, shallow, &mut result)?
        }
        _ => return Err(invalid(INVALID_PATH).into()),
    }
    verify_row(&input, selection)?;
    Ok(result)
}

fn verify_row(input: &Request, selection: &str) -> Result<bool> {
    let _phase = metrics::start(Kind::RowProof);
    let mut query = input.query.clone();
    let generation = || read_member_generation(&input.query.path, &input.query.git_dir);
    if generation()? != input.member_id {
        return Err(invalid("Checkout changed. Reopen the log.").into());
    }
    // Membership, not general reachability, authorizes this read. Never ask
    // Git to look up an unverified selection outside the displayed page.
    query.selection = None;
    let page = refs::read(query)?;
    if generation()? != input.member_id || !page.commits.iter().any(|row| row.sha == selection) {
        return Err(invalid("The selected row changed. Refresh the log.").into());
    }
    Ok(page.shallow)
}

fn command(repo: &Path) -> Command {
    let mut git = offline(&Git::default(), repo);
    git.args([
        "--literal-pathspecs",
        "-c",
        "core.precomposeUnicode=false",
        "-c",
        "core.ignoreCase=false",
        "-c",
        "core.quotePath=true",
    ]);
    git
}

fn encode(path: &[u8]) -> String {
    let mut token = String::with_capacity(path.len() * 2);
    for byte in path {
        write!(token, "{byte:02x}").unwrap();
    }
    token
}

fn decode(token: &str) -> Result<Vec<u8>> {
    if token.len() > MAX_PATH * 2
        || !token.len().is_multiple_of(2)
        || !token
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(invalid(INVALID_PATH).into());
    }
    let bytes = (0..token.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&token[i..i + 2], 16).unwrap())
        .collect::<Vec<_>>();
    if !bytes.is_empty() {
        check_path(&bytes)?;
    }
    Ok(bytes)
}

fn check_path(path: &[u8]) -> Result<()> {
    if path.len() > MAX_PATH
        || path.contains(&0)
        || path
            .split(|b| *b == b'/')
            .any(|part| matches!(part, b"" | b"." | b".."))
    {
        return Err(invalid(INVALID_PATH).into());
    }
    Ok(())
}

fn argument(name: &[u8]) -> Result<PathBuf> {
    check_path(name)?;
    let path = os_path_from_bytes(name);
    if path.as_os_str().as_encoded_bytes() != name {
        return Err(invalid("Cannot represent this Git path on this platform.").into());
    }
    Ok(path)
}

// A literal backslash must remain distinct from an escaped byte. Keep valid
// characters readable even in a path containing non-UTF-8 components.
fn display(path: &[u8]) -> String {
    let mut name = String::new();
    for part in path.utf8_chunks() {
        name.extend(part.valid().escape_debug());
        for byte in part.invalid() {
            write!(name, "\\x{byte:02x}").unwrap();
        }
    }
    name
}

fn lookup(repo: &Path, selection: &str, path: &[u8]) -> Result<Entry> {
    let mut git = command(repo);
    git.args(["ls-tree", "-z", "--full-tree", selection, "--"])
        .arg(argument(path)?);
    let data = bounded_output(git, None, MAX_LIST)?;
    let row = data
        .strip_suffix(&[0])
        .ok_or_else(|| invalid(INVALID_PATH))?;
    let (header, name) = tree_record(row)?;
    if name != path {
        return Err(invalid(INVALID_PATH).into());
    }
    entry(header, name, name, selection.len())
}

fn list(repo: &Path, tree: &str, prefix: &[u8], result: &mut Files) -> Result<()> {
    let mut git = command(repo);
    git.args(["ls-tree", "-z", "--full-tree", tree, "--"]);
    let data = bounded_output(git, None, MAX_LIST)?;
    if data.is_empty() {
        return Ok(());
    }
    let records = data
        .strip_suffix(&[0])
        .ok_or_else(|| invalid(INVALID_TREE))?;
    let mut names = HashSet::new();
    let mut budget = MAX_LIST as usize;
    for row in records.split(|b| *b == 0) {
        let (header, name) = tree_record(row)?;
        if name.contains(&b'/') || !names.insert(name) {
            return Err(invalid(INVALID_TREE).into());
        }
        let mut path = prefix.to_vec();
        if !path.is_empty() {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        let item = entry(header, name, &path, tree.len())?;
        let cost = item.token.len() + item.name.len() + 160;
        if result.entries.len() >= 2000 || cost > budget {
            result.partial = true;
            result.notice = Some("Folder preview limited to 2,000 entries or 2 MiB.".into());
            break;
        }
        budget -= cost;
        result.entries.push(item);
    }
    Ok(())
}

fn tree_record(row: &[u8]) -> Result<(&str, &[u8])> {
    let split = row
        .iter()
        .position(|b| *b == b'\t')
        .ok_or_else(|| invalid(INVALID_TREE))?;
    let header = std::str::from_utf8(&row[..split]).map_err(|_| invalid(INVALID_TREE))?;
    Ok((header, &row[split + 1..]))
}

fn entry(header: &str, name: &[u8], path: &[u8], width: usize) -> Result<Entry> {
    check_path(path)?;
    let mut fields = header.split(' ');
    let (Some(mode), Some(object), Some(oid), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(invalid(INVALID_TREE).into());
    };
    let kind = match (mode, object) {
        ("040000", "tree") => "tree",
        ("100644" | "100755", "blob") => "blob",
        ("120000", "blob") => "symlink",
        ("160000", "commit") => "gitlink",
        _ => return Err(invalid(INVALID_TREE).into()),
    };
    if !full_id(oid) || oid.len() != width {
        return Err(invalid(INVALID_TREE).into());
    }
    Ok(Entry {
        token: encode(path),
        name: display(name),
        kind,
        mode: mode.into(),
        oid: oid.into(),
    })
}

fn blob(repo: &Path, entry: &Entry, result: &mut Files) -> Result<()> {
    if entry.kind == "gitlink" {
        result.notice = Some(format!(
            "Submodule commit {}. No submodule opened.",
            entry.oid
        ));
        return Ok(());
    }
    let mut info = command(repo);
    info.args(["cat-file", "--batch-check"]);
    let data = bounded_output(info, Some(format!("{}\n", entry.oid).into_bytes()), 256)?;
    let size = std::str::from_utf8(&data)
        .ok()
        .and_then(|line| line.strip_prefix(&format!("{} blob ", entry.oid)))
        .and_then(|line| line.strip_suffix('\n'))
        .and_then(|n| n.parse::<u64>().ok())
        .ok_or_else(|| invalid("Cannot verify the local blob."))?;
    result.size = Some(size);
    if size > MAX_BLOB {
        result.notice = Some("Preview unavailable for blobs over 256 KiB.".into());
        return Ok(());
    }
    let mut git = command(repo);
    git.args(["cat-file", "blob", &entry.oid]);
    let bytes = bounded_output(git, None, size)?;
    if bytes.len() as u64 != size {
        return Err(invalid("Incomplete snapshot content.").into());
    }
    result.text = String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'));
    result.notice = if result.text.is_none() {
        Some("Binary or non-UTF-8 blob. No text preview.".into())
    } else if entry.kind == "symlink" {
        Some("Stored symbolic link target. The link was not followed.".into())
    } else {
        None
    };
    Ok(())
}
