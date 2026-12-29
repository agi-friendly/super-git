//! Browsing a named ref never changes the checked-out branch or work target.
use std::collections::HashSet;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    bounded_read, full_id, invalid, parse_log, LogCommit, LogRequest, LOG_FORMAT, PAGE_SIZE,
};
use crate::git::command::{trace::TraceCommand, Git};
use crate::Result;

#[cfg(all(test, unix))]
mod tests;
mod window;
pub use window::{read_window, Window, WindowRequest};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RefRequest {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub scope: Scope,
    pub offset: usize,
    pub selection: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub kind: String,
    pub name: Option<String>,
    pub snapshot: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RefPage {
    pub refs: Vec<Reference>,
    pub snapshot: String,
    pub shallow: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
    pub commits: Vec<LogCommit>,
    pub next: Option<usize>,
    pub next_sha: Option<String>,
    pub next_parents: Option<Vec<String>>,
    pub selection_available: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Reference {
    pub name: String,
    pub kind: String,
    pub object: String,
    pub tip: Option<String>,
    pub subject: String,
    pub timestamp: Option<i64>,
    pub symbolic: Option<String>,
}

pub fn read(input: RefRequest) -> Result<RefPage> {
    read_page(input, false, PAGE_SIZE)
}

/// HEAD rows already come from the checkout reader. A label refresh needs
/// both catalog checks but must not walk the same history a second time.
pub fn read_catalog(input: RefRequest) -> Result<RefPage> {
    if input.scope.kind != "head"
        || input.scope.name.is_some()
        || input.scope.snapshot.is_some()
        || input.offset != 0
        || input.selection.is_some()
    {
        return Err(invalid("A catalog needs a fresh HEAD scope without a selection.").into());
    }
    read_page(input, true, PAGE_SIZE)
}

// Only the selection inspector can combine two adjacent, requested
// pages in a single observation. No larger cursor or grant escapes.
pub(super) fn selected_pair(input: RefRequest, second: usize) -> Result<Vec<LogCommit>> {
    if input.selection.is_some()
        || input.scope.snapshot.is_none()
        || input.offset.checked_add(PAGE_SIZE) != Some(second)
        || second >= 200_000
    {
        return Err(invalid("Expected two adjacent snapshot pages.").into());
    }
    let page = read_page(input, false, 2 * PAGE_SIZE)?;
    if page.shallow || page.commits.len() <= PAGE_SIZE {
        return Err(invalid("Both complete page observations are required.").into());
    }
    Ok(page.commits)
}

fn read_page(input: RefRequest, catalog_only: bool, limit: usize) -> Result<RefPage> {
    if !input.offset.is_multiple_of(PAGE_SIZE)
        || input.offset > i32::MAX as usize
        || (input.offset != 0 && input.scope.snapshot.is_none())
    {
        return Err(
            invalid("A continuation requires its original snapshot and page boundary.").into(),
        );
    }
    let (refs, boundary) = catalog(&input)?;
    let (snapshot, tips) = resolve(&input, &refs, boundary)?;
    if input
        .scope
        .snapshot
        .as_ref()
        .is_some_and(|old| old != &snapshot)
    {
        return Err(invalid("The selected history changed. Refresh the log.").into());
    }
    let mut commits = if catalog_only || tips.is_empty() {
        Vec::new()
    } else {
        let ids = tips.join("\n") + "\n";
        let data = walk(
            &input.path,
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
                &format!("--skip={}", input.offset),
                &format!("--max-count={}", limit + 1),
            ],
            ids,
        )?;
        parse_log(&data)?
    };
    let mut seen = HashSet::new();
    if commits.len() > limit + 1
        || commits.iter().any(|row| {
            tips.first().is_none_or(|tip| row.sha.len() != tip.len()) || !seen.insert(&row.sha)
        })
    {
        return Err(invalid("Inconsistent reference page. Reload the log.").into());
    }
    // The next read must start with the same object and parent edges.
    // An empty parent list is still a valid witness for a root commit.
    let (next, next_sha, next_parents) = if commits.len() > limit {
        let witness = commits.remove(limit);
        (
            Some(input.offset + limit),
            Some(witness.sha),
            Some(witness.parents),
        )
    } else {
        (None, None, None)
    };
    if input.offset != 0 && commits.is_empty() {
        return Err(invalid("This page is outside the selected history.").into());
    }
    let selection_available = match input.selection.as_deref() {
        None => true,
        Some(id) if !oid(id) || tips.first().is_some_and(|tip| tip.len() != id.len()) => {
            return Err(invalid("A full commit ID is required.").into());
        }
        Some(id) => commits.iter().any(|row| row.sha == id) || reachable(&input.path, id, &tips)?,
    };

    // Keep even the displayed catalog consistent with this page. Continuations
    // bind only the refs governing the walk, so unrelated updates are harmless.
    let (after, current_boundary) = catalog(&input)?;
    #[cfg(windows)]
    if resolve(&input, &after, current_boundary)?.0 != snapshot {
        return Err(invalid("Checkout generation changed while reading. Refresh the log.").into());
    }
    if current_boundary != boundary || after != refs {
        return Err(invalid("References changed while reading. Refresh the log.").into());
    }
    Ok(RefPage {
        refs,
        snapshot,
        shallow: boundary.is_some(),
        window: None,
        commits,
        next,
        next_sha,
        next_parents,
        selection_available,
    })
}

fn oid(value: &str) -> bool {
    full_id(value) && !value.bytes().any(|b| b.is_ascii_uppercase())
}

fn kind(name: &str) -> Option<&'static str> {
    if name.starts_with("refs/heads/") {
        Some("local")
    } else if name.starts_with("refs/remotes/") {
        Some("remote")
    } else if name.starts_with("refs/tags/") {
        Some("tag")
    } else {
        None
    }
}

// Legacy grafts still affect parent walks with replacement refs disabled.
// A shallow checkout can deepen without any branch or tag moving.
pub(crate) fn graph_boundary(git: &Git, path: &Path) -> Result<Option<[u8; 32]>> {
    let common = git.run_path_in(
        path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ],
    )?;
    boundary_at(&common)
}

fn boundary_at(common: &Path) -> Result<Option<[u8; 32]>> {
    if !matches!(fs::symlink_metadata(common.join("info/grafts")),
        Err(err) if err.kind() == io::ErrorKind::NotFound)
    {
        return Err(invalid("Cannot verify history with local parent overrides.").into());
    }
    let shallow = common.join("shallow");
    match fs::symlink_metadata(&shallow) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => {
            let mut bytes = Vec::new();
            fs::File::open(shallow)?
                .take(meta.len() + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 != meta.len() {
                return Err(
                    invalid("The local history boundary changed during inspection.").into(),
                );
            }
            Ok(Some(Sha256::digest(bytes).into()))
        }
        _ => Err(invalid("Cannot verify the current shallow history boundary.").into()),
    }
}

// The HEAD reader and checkpoints must describe the very same scope.
// Resolving HEAD has no dependency on unrelated branches or tags.
pub(super) fn head_snapshot(page: &super::LogPage, common: &Path) -> Result<(String, bool)> {
    let input = RefRequest {
        path: page.path.clone(),
        git_dir: page.git_dir.clone(),
        family: page.family.clone(),
        instance: page.instance.clone(),
        head: page.head.clone(),
        branch: page.branch.clone(),
        scope: Scope {
            kind: "head".into(),
            name: None,
            snapshot: None,
        },
        offset: 0,
        selection: None,
    };
    let boundary = boundary_at(common)?;
    let (snapshot, _) = resolve(&input, &[], boundary)?;
    Ok((snapshot, boundary.is_some()))
}

pub(super) fn catalog(input: &RefRequest) -> Result<(Vec<Reference>, Option<[u8; 32]>)> {
    // Verify direct symbolic HEAD too. Worktree porcelain alone can label
    // a switched tag like the previous branch at the same object ID.
    let git = Git::default();
    let (page, common) = super::checkout(
        &git,
        &LogRequest {
            path: input.path.clone(),
            family: Some(input.family.clone()),
            git_dir: Some(input.git_dir.clone()),
            cursor: None,
            selection: None,
            metadata_only: false,
            include_changes: false,
        },
        Some(&input.path),
    )?;
    if input.instance.is_empty()
        || input.instance != page.instance
        || input.path.as_os_str() != page.path.as_os_str()
        || input.git_dir.as_os_str() != page.git_dir.as_os_str()
        || input.branch != page.branch
        || input.head != page.head
    {
        return Err(invalid("Checkout, branch or HEAD changed. Reopen the worktree.").into());
    }
    let boundary = boundary_at(&common)?;
    let raw = bounded_read(&git, &page.path, &[
        "for-each-ref", "--sort=refname",
        "--format=%(refname)%00%(symref)%00%(objectname)%00%(objecttype)%00%(committerdate:unix)%00%(subject)%00%(*objectname)%00%(*objecttype)%00%(*committerdate:unix)%00%(*subject)",
        "--", "refs/heads/", "refs/remotes/", "refs/tags/",
    ])?;
    let _parse = crate::git::command::metrics::start(crate::git::command::metrics::Kind::Parsing);
    let text = std::str::from_utf8(&raw).map_err(|_| invalid("Non-UTF-8 reference metadata."))?;
    let mut refs = Vec::new();
    for record in text.split_terminator('\n') {
        let fields: Vec<_> = record.split('\0').collect();
        let [name, symbolic, object, object_type, date, subject, peeled, peeled_type, peeled_date, peeled_subject] =
            fields.as_slice()
        else {
            return Err(invalid("Incomplete reference metadata.").into());
        };
        let category = kind(name).ok_or_else(|| invalid("Unexpected reference namespace."))?;
        if !symbolic.is_empty() && kind(symbolic).is_none() {
            // A visible alias does not authorize reading a stash or private ref.
            continue;
        }
        if !oid(object) {
            return Err(invalid("Incomplete reference ID.").into());
        }
        let (tip, stamp, title) = match (*object_type, *peeled_type) {
            ("commit", _) => (Some((*object).to_owned()), Some(*date), *subject),
            ("tag", "commit") if oid(peeled) && peeled.len() == object.len() => (
                Some((*peeled).to_owned()),
                Some(*peeled_date),
                *peeled_subject,
            ),
            ("blob" | "tree", _) | ("tag", "blob" | "tree") if category == "tag" => {
                (None, None, "")
            }
            _ => return Err(invalid("Unsupported branch or tag target.").into()),
        };
        let timestamp = stamp
            .map(str::parse)
            .transpose()
            .map_err(|_| invalid("Invalid commit timestamp."))?;
        refs.push(Reference {
            name: (*name).to_owned(),
            kind: category.to_owned(),
            object: (*object).to_owned(),
            tip,
            subject: title.to_owned(),
            timestamp,
            symbolic: (!symbolic.is_empty()).then(|| (*symbolic).to_owned()),
        });
    }
    if let (Some(branch), Some(head)) = (&page.branch, &page.head) {
        let checked_out = format!("refs/heads/{branch}");
        if !refs
            .iter()
            .any(|entry| entry.name == checked_out && entry.tip.as_ref() == Some(head))
        {
            return Err(invalid("The checked-out branch is not available in the catalog.").into());
        }
    }
    Ok((refs, boundary))
}

pub(super) fn resolve<'a>(
    input: &'a RefRequest,
    refs: &'a [Reference],
    boundary: Option<[u8; 32]>,
) -> Result<(String, Vec<&'a str>)> {
    let mut tips = Vec::new();
    let dependencies: &[Reference] = match (input.scope.kind.as_str(), input.scope.name.as_deref())
    {
        ("ref", Some(name)) => {
            // Compare full names byte-for-byte. Never ask Git to resolve a
            // short name, a user revision expression or an arbitrary object.
            let entry = refs
                .iter()
                .find(|entry| entry.name == name)
                .ok_or_else(|| invalid("The selected reference is missing. Refresh the log."))?;
            tips.push(
                entry
                    .tip
                    .as_deref()
                    .ok_or_else(|| invalid("The tag does not point to a commit."))?,
            );
            std::slice::from_ref(entry)
        }
        ("head" | "all", None) => {
            if let Some(head) = &input.head {
                tips.push(head.as_str());
            }
            if input.scope.kind == "all" {
                tips.extend(refs.iter().filter_map(|entry| entry.tip.as_deref()));
                refs
            } else {
                &[]
            }
        }
        _ => {
            return Err(invalid(
                "Choose HEAD, all branch and tag histories, or one full reference.",
            )
            .into())
        }
    };
    let mut unique = HashSet::new();
    tips.retain(|tip| unique.insert(*tip));
    let encoded = serde_json::to_vec(&(
        "super-git.ref-scope.v1",
        &input.path,
        &input.git_dir,
        &input.family,
        &input.instance,
        &input.head,
        &input.branch,
        &input.scope.kind,
        boundary,
        dependencies,
    ))?;
    #[cfg(windows)]
    let encoded = serde_json::to_vec(&(
        encoded,
        super::read_member_generation(&input.path, &input.git_dir)?,
    ))?;
    Ok((format!("{:x}", Sha256::digest(encoded)), tips))
}

fn reachable(path: &Path, selection: &str, tips: &[&str]) -> Result<bool> {
    if tips.is_empty() {
        return Ok(false);
    }
    let kind = Git::default().try_run_in(
        path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "cat-file",
            "-t",
            selection,
        ],
    )?;
    if !kind.success || kind.stdout.trim() != "commit" {
        return Ok(false);
    }
    // Do not use "selection ^tip1 ^tip2 ... --max-count=1". Git can
    // produce the selection before a backdated descendant excludes it.
    // A positive walk tests membership directly in constant client memory.
    let mut found = false;
    visit_commits(path, tips, |id| found |= id == selection)?;
    Ok(found)
}

pub(super) fn visit_commits(path: &Path, tips: &[&str], mut visit: impl FnMut(&str)) -> Result<()> {
    walk_output(
        path,
        &["-c", "core.commitGraph=false", "rev-list"],
        tips.join("\n") + "\n",
        |pipe| {
            let mut reader = BufReader::new(pipe);
            let mut line = String::new();
            while reader.read_line(&mut line)? > 0 {
                let name = line.trim_end();
                if !oid(name) {
                    return Err(invalid("Invalid local commit ID."));
                }
                visit(name);
                line.clear();
            }
            Ok(())
        },
    )
}

pub(super) fn walk(path: &Path, args: &[&str], ids: String) -> Result<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    walk_output(path, args, ids, |pipe| {
        let mut data = Vec::new();
        pipe.take(LIMIT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT {
            return Err(invalid("History page exceeds 8 MiB."));
        }
        Ok(data)
    })
}

// Send Git only validated full IDs over stdin. Large catalogs can exceed
// the OS argument limit. Drain output and diagnostics without blocking.
fn walk_output<T>(
    path: &Path,
    args: &[&str],
    ids: String,
    read: impl FnOnce(std::process::ChildStdout) -> io::Result<T>,
) -> Result<T> {
    let (mut child, execution) = Git::default()
        .read_command()
        .arg("-C")
        .arg(path)
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args(["--no-pager", "--no-lazy-fetch", "--no-replace-objects"])
        .args(args)
        .args(["--stdin", "--"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .measured_spawn()?;
    let mut stdin = child.stdin.take().expect("piped input");
    let mut stderr = child.stderr.take().expect("piped diagnostics");
    let writer = std::thread::spawn(move || stdin.write_all(ids.as_bytes()));
    let warnings = std::thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
    let result = read(child.stdout.take().expect("piped output"));
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    drop(execution);
    let written = writer.join();
    let warned = warnings.join();
    // Preserve an explicit reader limit even when stopping Git early
    // also interrupts a writer or produces a nonzero process status.
    let value = result?;
    if !status.success() || !matches!(written, Ok(Ok(()))) || !matches!(warned, Ok(Ok(0))) {
        return Err(invalid("Could not read a complete local history.").into());
    }
    Ok(value)
}
