//! Read path matches only for commits already in a validated history window.
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::overview::{inspect_history, OverviewRequest};
use super::refs::{self, RefRequest, Scope};
use super::{full_id, invalid, read_log, LogRequest, PAGE_SIZE};
use crate::git::command::{trace::TraceCommand, Git};
use crate::Result;

#[cfg(all(test, unix))]
mod tests;

const MAX_BATCH: u64 = 16 * 1024 * 1024;
const MAX_ROW: usize = 1024 * 1024;
const INVALID_BATCH: &str = "Incomplete Git path records. Matches unknown.";
const UNAVAILABLE: &str = "Cannot read all local commit paths. Matches unknown.";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CuesRequest {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: Option<String>,
    pub head: String,
    pub branch: Option<String>,
    #[serde(default, deserialize_with = "explicit_scope")]
    pub scope: Option<Scope>,
    pub upstream: Option<String>,
    pub upstream_tip: Option<String>,
    pub offset: usize,
    pub shas: Vec<String>,
    pub prefixes: Vec<String>,
}

// Only omission means a legacy HEAD or incoming query. A malformed ref
// selection, including null, must not become a HEAD lookup.
fn explicit_scope<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Scope>, D::Error> {
    Scope::deserialize(d).map(Some)
}

#[derive(Debug, Serialize)]
pub struct Cues {
    pub rows: Vec<CueRow>,
}

#[derive(Debug, Serialize)]
pub struct CueRow {
    pub sha: String,
    pub matches: Vec<String>,
    pub matched_count: usize,
    pub error: Option<&'static str>,
}

impl CueRow {
    fn new(sha: &str, error: Option<&'static str>) -> Self {
        Self {
            sha: sha.to_owned(),
            matches: Vec::new(),
            matched_count: 0,
            error,
        }
    }
}

pub fn inspect(input: CuesRequest) -> Result<Cues> {
    let prefixes = validate(&input)?;
    let before = window(&input)?;
    let data = if before.is_some() {
        diff_tree(&input)
    } else {
        Err("Local history boundary unavailable. Matches unknown.")
    };
    let rows = match data.and_then(|data| parse(&data, &input.shas, &prefixes)) {
        Ok(rows) => rows,
        Err(reason) => input
            .shas
            .iter()
            .map(|sha| CueRow::new(sha, Some(reason)))
            .collect(),
    };
    // A branch switch may retain the same tip. Never attach earlier
    // observations to a new checkout, comparison or history window.
    if before != window(&input)? {
        return Err(invalid("History changed during the lookup. Refresh the log.").into());
    }
    Ok(Cues { rows })
}

fn validate(input: &CuesRequest) -> Result<Vec<&str>> {
    if let Some(scope) = &input.scope {
        if !matches!(scope.kind.as_str(), "ref" | "all")
            || scope.snapshot.as_deref().is_none_or(str::is_empty)
            || input.upstream.is_some()
            || input.upstream_tip.is_some()
        {
            return Err(invalid("Use one current ref snapshot without incoming filters.").into());
        }
    } else if input.branch.is_some() {
        return Err(invalid("A branch expectation requires a ref snapshot.").into());
    }
    let limit = match (&input.upstream, &input.upstream_tip) {
        (Some(reference), Some(tip))
            if input.offset == 0
                && full_id(tip)
                && tip.len() == input.head.len()
                && (reference.starts_with("refs/remotes/")
                    || reference.starts_with("refs/heads/")) =>
        {
            50
        }
        (None, None)
            if input.offset.is_multiple_of(PAGE_SIZE) && input.offset <= i32::MAX as usize =>
        {
            PAGE_SIZE
        }
        _ => {
            return Err(
                invalid("Expected an aligned log page or a complete incoming range.").into(),
            )
        }
    };
    // A checkout can be unborn while another local branch or tag has
    // history. Use the requested row length until Git confirms membership.
    let unborn = input.scope.is_some() && input.head.is_empty();
    let length = if unborn {
        input.shas.first().map_or(0, String::len)
    } else {
        input.head.len()
    };
    let mut seen = HashSet::new();
    if !input.path.is_absolute()
        || !input.git_dir.is_absolute()
        || input.family.is_empty()
        || input.instance.is_empty()
        || (!unborn && !full_id(&input.head))
        || !(1..=limit).contains(&input.shas.len())
        || !input
            .shas
            .iter()
            .all(|sha| full_id(sha) && sha.len() == length && seen.insert(sha))
    {
        return Err(
            invalid("Supply one checkout and distinct full IDs from the visible page.").into(),
        );
    }
    if !(1..=16).contains(&input.prefixes.len()) {
        return Err(invalid("Choose one to sixteen repository-relative paths.").into());
    }
    input
        .prefixes
        .iter()
        .map(|raw| {
            let prefix = raw.strip_suffix('/').unwrap_or(raw);
            if raw.len() > 256
                || prefix
                    .split('/')
                    .any(|part| matches!(part, "" | "." | ".."))
                || prefix
                    .chars()
                    .any(|ch| ch.is_control() || "\\:*?[]{}^$|".contains(ch))
            {
                return Err(invalid("Use literal relative paths up to 256 UTF-8 bytes.").into());
            }
            Ok(prefix)
        })
        .collect()
}

#[derive(PartialEq, Eq)]
struct Window {
    branch: Option<String>,
    commits: Vec<String>,
}

fn window(input: &CuesRequest) -> Result<Option<Window>> {
    if let Some(expected) = &input.member_id {
        if expected != &super::worktree_generation(&input.path, &input.git_dir)? {
            return Err(invalid("Worktree identity changed. Reopen the saved checkout.").into());
        }
    }
    let (branch, commits) = if let Some(scope) = &input.scope {
        let page = refs::read(RefRequest {
            path: input.path.clone(),
            git_dir: input.git_dir.clone(),
            family: input.family.clone(),
            instance: input.instance.clone(),
            head: (!input.head.is_empty()).then(|| input.head.clone()),
            branch: input.branch.clone(),
            scope: scope.clone(),
            offset: input.offset,
            selection: None,
        })?;
        if scope.snapshot.as_ref() != Some(&page.snapshot) {
            return Err(invalid("The selected history changed. Refresh the log.").into());
        }
        (input.branch.clone(), page.commits)
    } else if input.upstream.is_some() {
        // The saved upstream is only an expectation, never a Git argument.
        let page = inspect_history(OverviewRequest {
            path: input.path.clone(),
            family: Some(input.family.clone()),
            git_dir: Some(input.git_dir.clone()),
            instance: Some(input.instance.clone()),
            member_id: input.member_id.clone(),
        })?;
        if page.head.as_ref() != Some(&input.head)
            || page.upstream != input.upstream
            || page.upstream_tip != input.upstream_tip
            || page.comparison_error.is_some()
            || !matches!(page.tracking.as_str(), "local" | "remote")
        {
            return Err(invalid(
                "Incoming history changed or is unavailable. Refresh the overview.",
            )
            .into());
        }
        (page.branch, page.incoming)
    } else {
        let page = read_log(LogRequest {
            path: input.path.clone(),
            family: Some(input.family.clone()),
            git_dir: Some(input.git_dir.clone()),
            cursor: None,
            selection: None,
            metadata_only: true,
            include_changes: false,
        })?;
        if input.instance != page.instance || page.path.as_os_str() != input.path.as_os_str() {
            return Err(invalid("Worktree identity changed. Reopen the saved checkout.").into());
        }
        if page.head.as_ref() != Some(&input.head) {
            return Err(invalid("HEAD changed. Refresh the log.").into());
        }
        // Cues recheck a known window rather than appending to the UI.
        // Never manufacture a continuation or accept its extra witness.
        let git = Git::default();
        if refs::graph_boundary(&git, &page.path).is_err() {
            return Ok(None);
        }
        let mut rows = super::read_head_commits(&git, &page.path, &input.head, input.offset)?;
        rows.truncate(PAGE_SIZE);
        (page.branch, rows)
    };
    let commits: Vec<_> = commits.into_iter().map(|row| row.sha).collect();
    if !input.shas.iter().all(|sha| commits.contains(sha)) {
        return Err(invalid("Requested commit is outside the displayed history window.").into());
    }
    Ok(Some(Window { branch, commits }))
}

type Scan<T> = std::result::Result<T, &'static str>;

fn diff_tree(input: &CuesRequest) -> Scan<Vec<u8>> {
    let git = Git::default();
    // --no-replace-objects does not suppress legacy grafts. A graft can
    // silently turn an ordinary change into a comparison to the empty tree.
    let grafts = git
        .run_path_in(
            &input.path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "info/grafts",
            ],
        )
        .map_err(|_| UNAVAILABLE)?;
    if !matches!(std::fs::symlink_metadata(grafts), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return Err("Local parent overrides. Matches unknown.");
    }
    // A shallow boundary resembles a root. Comparing it to the empty tree
    // would falsely flag every file. Incoming windows already check depth.
    if input.upstream.is_none() {
        let depth = git
            .run_in(
                &input.path,
                [
                    "--no-lazy-fetch",
                    "--no-replace-objects",
                    "rev-parse",
                    "--is-shallow-repository",
                ],
            )
            .map_err(|_| UNAVAILABLE)?;
        if depth.stdout.trim() != "false" || !depth.stderr.is_empty() {
            return Err("Incomplete or shallow history. Matches unknown.");
        }
    }

    // --always gives even a commit with no changes a full ID frame.
    // --no-renames exposes both names of a move as distinct paths.
    let (mut child, execution) = git
        .read_command()
        .arg("-C")
        .arg(&input.path)
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--no-pager",
            "--no-lazy-fetch",
            "--no-replace-objects",
            "diff-tree",
            "--stdin",
            "--always",
            "--root",
            "--diff-merges=first-parent",
            "--first-parent",
            "-r",
            "--raw",
            "-z",
            "--no-abbrev",
            "--no-renames",
            "--no-color",
            "--no-show-signature",
            "--no-notes",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            "--submodule=short",
            "--no-relative",
            "--",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .measured_spawn()
        .map_err(|_| UNAVAILABLE)?;
    let mut stdin = child.stdin.take().ok_or(UNAVAILABLE)?;
    let stdout = child.stdout.take().ok_or(UNAVAILABLE)?;
    let mut stderr = child.stderr.take().ok_or(UNAVAILABLE)?;
    // Pipe backpressure must not stall a large page. Discard diagnostics
    // without copying paths, but treat any warning as an incomplete scan.
    let ids = input.shas.join("\n") + "\n";
    let writer = std::thread::spawn(move || stdin.write_all(ids.as_bytes()));
    let warnings = std::thread::spawn(move || io::copy(&mut stderr, &mut io::sink()));
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(MAX_BATCH + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(3)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Git path scan timed out. Matches unknown.");
            }
        }
    };
    drop(execution);
    let bytes = reader.join().ok().and_then(|r| r.ok()).ok_or(UNAVAILABLE)?;
    if bytes.len() as u64 > MAX_BATCH {
        return Err("Git path records exceed 16 MiB. Matches unknown.");
    }
    if !status.success()
        || !matches!(writer.join(), Ok(Ok(())))
        || !matches!(warnings.join(), Ok(Ok(0)))
    {
        return Err(UNAVAILABLE);
    }
    Ok(bytes)
}

fn parse(raw: &[u8], shas: &[String], prefixes: &[&str]) -> Scan<Vec<CueRow>> {
    let data = raw.strip_suffix(&[0]).ok_or(INVALID_BATCH)?;
    let mut fields = data.split(|byte| *byte == 0).peekable();
    let mut rows = Vec::with_capacity(shas.len());
    for sha in shas {
        if fields.next() != Some(sha.as_bytes()) {
            return Err(INVALID_BATCH);
        }
        let mut row = CueRow::new(sha, None);
        let mut size = 0;
        while fields.peek().is_some_and(|field| field.starts_with(b":")) {
            let header = fields.next().ok_or(INVALID_BATCH)?;
            let path = fields
                .next()
                .filter(|p| !p.is_empty())
                .ok_or(INVALID_BATCH)?;
            if !valid_header(header, sha.len()) {
                return Err(INVALID_BATCH);
            }
            size += header.len() + path.len() + 2;
            if row.error.is_some() {
                continue;
            }
            if size > MAX_ROW || path.len() > 4096 {
                row = CueRow::new(
                    sha,
                    Some("Commit path records exceed the size limit. Matches unknown."),
                );
                continue;
            }
            let Ok(name) = std::str::from_utf8(path) else {
                row = CueRow::new(sha, Some("Non-UTF-8 filename. Matches unknown."));
                continue;
            };
            if prefixes.iter().any(|p| {
                name == *p
                    || name
                        .strip_prefix(p)
                        .is_some_and(|suffix| suffix.starts_with('/'))
            }) {
                row.matched_count += 1;
                if row.matches.len() < 4 {
                    row.matches.push(name.to_owned());
                }
            }
        }
        rows.push(row);
    }
    if fields.next().is_some() {
        return Err(INVALID_BATCH);
    }
    Ok(rows)
}

fn valid_header(header: &[u8], length: usize) -> bool {
    let Some(fields) = header
        .strip_prefix(b":")
        .and_then(|h| std::str::from_utf8(h).ok())
    else {
        return false;
    };
    let mut fields = fields.split(' ');
    for _ in 0..2 {
        if !fields
            .next()
            .is_some_and(|mode| mode.len() == 6 && mode.bytes().all(|b| matches!(b, b'0'..=b'7')))
        {
            return false;
        }
    }
    for _ in 0..2 {
        if !fields
            .next()
            .is_some_and(|oid| oid.len() == length && full_id(oid))
        {
            return false;
        }
    }
    matches!(fields.next(), Some("A" | "M" | "D" | "T")) && fields.next().is_none()
}
