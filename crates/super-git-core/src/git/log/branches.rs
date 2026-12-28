//! One immutable local snapshot for the separate branch practice binary.
//! The native launcher seals all generated files before and after this read.
mod tips;

use super::{catalog, invalid, read_desktop_log_at, refs, LogPage, LogRequest};
use crate::{model::WorktreeInfo, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const CHANGED: &str = "The practice checkout, branch or its history could not be verified.";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    base: String,
    base_sha: String,
    rows: Vec<Row>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    branch: String,
    upstream: Option<String>,
    sha: String,
    subject: String,
    authored_at: String,
    committed_at: String,
    merged: Option<bool>,
    path: Option<PathBuf>,
    main: bool,
    locked: bool,
    status: Status,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    None,
    Unavailable,
    Unknown,
    Clean,
    Dirty,
}

impl From<tips::Tip> for Row {
    fn from(t: tips::Tip) -> Self {
        Self {
            branch: t.name,
            upstream: t.upstream,
            sha: t.sha,
            subject: t.subject,
            authored_at: t.authored_at,
            committed_at: t.committed_at,
            merged: t.merged,
            path: None,
            main: false,
            locked: false,
            status: Status::None,
        }
    }
}

fn family(root: &Path) -> Result<(String, Vec<catalog::Entry>)> {
    let path = root.join("Harbor");
    let assessment = catalog::assess(root, &path, None).map_err(invalid)?;
    let [primary] = assessment.catalog.entries.as_slice() else {
        return Err(invalid(CHANGED).into());
    };
    if assessment.needs_review || !primary.main || !primary.available || primary.branch != "main" {
        return Err(invalid(CHANGED).into());
    }
    catalog::FamilyResult::under(root, primary).map_err(|e| invalid(e).into())
}

fn checkout(entry: &catalog::Entry) -> Result<LogPage> {
    let page = read_desktop_log_at(
        LogRequest {
            path: entry.path.clone(),
            family: Some(entry.family.clone()),
            git_dir: Some(entry.git_dir.clone()),
            metadata_only: true,
            include_changes: true,
            cursor: None,
            selection: None,
        },
        &entry.path,
    )?;
    if entry.member_id.is_empty()
        || page.member_id != entry.member_id
        || page.instance != entry.instance
        || page.git_dir != entry.git_dir
        || page.family != entry.family
        || page.path != entry.path
    {
        return Err(invalid(CHANGED).into());
    }
    Ok(page)
}

fn status(page: &LogPage) -> Status {
    match (&page.changes, &page.changes_error) {
        (Some(files), None) if files.is_empty() => Status::Clean,
        (Some(_), None) => Status::Dirty,
        _ => Status::Unknown,
    }
}

fn attach(
    row: &mut Row,
    tree: &WorktreeInfo,
    entry: &catalog::Entry,
    page: Option<&LogPage>,
) -> Result<()> {
    if row.path.is_some()
        || tree.head.as_deref() != Some(&row.sha)
        || tree.path.as_os_str() != entry.path.as_os_str()
        || tree.bare
        || tree.detached != row.branch.is_empty()
        || tree
            .branch
            .as_ref()
            .is_some_and(|b| *b != row.branch || *b != entry.branch)
    {
        return Err(invalid(CHANGED).into());
    }
    row.status = match page {
        Some(value)
            if entry.available
                && !tree.prunable
                && value.branch == tree.branch
                && value.head == tree.head =>
        {
            status(value)
        }
        None if !entry.available => Status::Unavailable,
        _ => return Err(invalid(CHANGED).into()),
    };
    row.path = Some(entry.path.clone());
    row.main = entry.main;
    row.locked = tree.locked;
    Ok(())
}

/// Requires an isolated, already sealed synthetic family. The fixed base is
/// the exact local main commit, independent of dates and remote freshness.
pub fn inspect(root: &Path) -> Result<Snapshot> {
    let before = family(root)?;
    let members = &before.1;
    let main = members
        .first()
        .filter(|m| m.main && m.available)
        .ok_or_else(|| invalid(CHANGED))?;
    let page = checkout(main)?;
    let head = page.head.as_deref().ok_or_else(|| invalid(CHANGED))?;
    if members.len() != page.worktrees.len() || page.branch.as_deref() != Some("main") {
        return Err(invalid(CHANGED).into());
    }
    let request = refs::RefRequest {
        path: main.path.clone(),
        git_dir: main.git_dir.clone(),
        family: main.family.clone(),
        instance: main.instance.clone(),
        head: page.head.clone(),
        branch: page.branch.clone(),
        scope: refs::Scope {
            kind: "head".into(),
            name: None,
            snapshot: None,
        },
        offset: 0,
        selection: None,
    };
    let (refs, boundary) = refs::catalog(&request)?;
    if boundary.is_some() || refs.len() > 512 || members.len() > 32 {
        return Err(invalid(CHANGED).into());
    }
    let mut branches: BTreeMap<_, Row> = tips::read(&page.path, &refs, head)?
        .into_iter()
        .map(|tip| (tip.name.clone(), tip.into()))
        .collect();
    let mut detached = Vec::new();
    for (entry, tree) in members.iter().zip(&page.worktrees) {
        let local;
        let checked = if entry.main {
            Some(&page)
        } else if entry.available {
            local = checkout(entry)?;
            if local.worktrees != page.worktrees {
                return Err(invalid(CHANGED).into());
            }
            Some(&local)
        } else {
            // A missing path belongs to the original admin record. Never
            // run Git there, follow a moved folder, or infer a clean tree.
            None
        };
        if let Some(branch) = &tree.branch {
            let row = branches.get_mut(branch).ok_or_else(|| invalid(CHANGED))?;
            attach(row, tree, entry, checked)?;
        } else {
            // A detached checkout can share its SHA with a branch.
            let id = tree.head.as_deref().ok_or_else(|| invalid(CHANGED))?;
            let mut row = Row::from(tips::detached(&page.path, id)?);
            attach(&mut row, tree, entry, checked)?;
            detached.push(row);
        }
    }
    if refs::catalog(&request)? != (refs, boundary) || family(root)? != before {
        return Err(invalid(CHANGED).into());
    }
    Ok(Snapshot {
        base: "main".to_owned(),
        base_sha: head.to_owned(),
        rows: branches.into_values().chain(detached).collect(),
    })
}
