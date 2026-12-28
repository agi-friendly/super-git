//! Read-only local branch snapshots for sealed Practice roles.
mod tips;

use super::{catalog, invalid, read_desktop_log_at, refs, LogPage, LogRequest};
use crate::{model::WorktreeInfo, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const CHANGED: &str = "The practice checkout, branch or its history could not be verified.";
const MAX_WORKTREES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub base: String,
    pub base_sha: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub branch: String,
    pub upstream: Option<String>,
    pub sha: String,
    pub subject: String,
    pub authored_at: String,
    pub committed_at: String,
    pub merged: Option<bool>,
    pub path: Option<PathBuf>,
    pub main: bool,
    pub locked: bool,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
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
    catalog::FamilyResult::under(root, primary, None).map_err(|e| invalid(e).into())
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
        || page.git_dir.as_os_str() != entry.git_dir.as_os_str()
        || page.family != entry.family
        || page.path.as_os_str() != entry.path.as_os_str()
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
    let result = snapshot(&before.1, None, || Ok(()))?;
    if family(root)? != before {
        return Err(invalid(CHANGED).into());
    }
    Ok(result)
}

fn primary(members: &[catalog::Entry]) -> Result<(&Path, &catalog::Entry)> {
    if !(1..=MAX_WORKTREES).contains(&members.len()) {
        return Err(invalid(CHANGED).into());
    }
    let mut mains = members.iter().filter(|entry| entry.main);
    let main = mains.next().ok_or_else(|| invalid(CHANGED))?;
    let root = main.path.parent().ok_or_else(|| invalid(CHANGED))?;
    if mains.next().is_some()
        || main.git_dir.as_os_str() != main.path.join(".git").as_os_str()
        || members.iter().any(|entry| {
            !entry.available
                || entry.member_id.is_empty()
                || entry.family != main.family
                || entry.instance != main.instance
                || entry.path.parent() != Some(root)
        })
    {
        return Err(invalid(CHANGED).into());
    }
    Ok((root, main))
}

/// Verify the complete, previously approved family without starting Git.
/// The caller must also validate each saved discovery scope and native grant.
pub fn verify_registered(members: &[catalog::Entry]) -> Result<()> {
    let (root, main) = primary(members)?;
    catalog::FamilyResult::registered_proof(root, main, members).map_err(invalid)?;
    Ok(())
}

/// The base is a local short name and full tip from the last displayed
/// snapshot. A first visit uses the primary checkout's current branch.
pub fn inspect_registered(
    members: &[catalog::Entry],
    base: Option<(&str, &str)>,
) -> Result<Snapshot> {
    let (root, main) = primary(members)?;
    let (proof, entries) =
        catalog::FamilyResult::under(root, main, Some(members)).map_err(invalid)?;
    snapshot(&entries, base, || {
        // Each desktop checkout/catalog read can run worktree list again.
        // Reject new slots and settings changes before the next read.
        if catalog::FamilyResult::registered_proof(root, main, members).map_err(invalid)? != proof {
            return Err(invalid(CHANGED).into());
        }
        Ok(())
    })
}

fn snapshot(
    members: &[catalog::Entry],
    base: Option<(&str, &str)>,
    verify: impl Fn() -> Result<()>,
) -> Result<Snapshot> {
    let main = members
        .first()
        .filter(|m| m.main && m.available)
        .ok_or_else(|| invalid(CHANGED))?;
    verify()?;
    let page = checkout(main)?;
    let head = page.head.as_deref().ok_or_else(|| invalid(CHANGED))?;
    if members.len() != page.worktrees.len() || members.len() > MAX_WORKTREES {
        return Err(invalid(CHANGED).into());
    }
    let (base, base_sha) = match base {
        Some(pair) => pair,
        None => (
            page.branch.as_deref().ok_or_else(|| invalid(CHANGED))?,
            head,
        ),
    };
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
    verify()?;
    let (refs, boundary) = refs::catalog(&request)?;
    if boundary.is_some() || refs.len() > 512 {
        return Err(invalid(CHANGED).into());
    }
    let mut branches: BTreeMap<_, Row> = tips::read(&page.path, &refs, base, base_sha)?
        .into_iter()
        .map(|tip| (tip.name.clone(), tip.into()))
        .collect();
    let mut detached = Vec::new();
    for (entry, tree) in members.iter().zip(&page.worktrees) {
        let local;
        let checked = if entry.main {
            Some(&page)
        } else if entry.available {
            verify()?;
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
    verify()?;
    if refs::catalog(&request)? != (refs, boundary) {
        return Err(invalid(CHANGED).into());
    }
    verify()?;
    Ok(Snapshot {
        base: base.to_owned(),
        base_sha: base_sha.to_owned(),
        rows: branches.into_values().chain(detached).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn git(path: &Path, args: &[&str]) {
        let output = Command::new(crate::git::space_fetch::git_program())
            .current_dir(path)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    }

    fn setup() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let main = temp.path().canonicalize().unwrap().join("Garden");
        fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q", "--template=", "-b", "stable"]);
        fs::write(main.join("file"), "base\n").unwrap();
        git(&main, &["add", "file"]);
        git(&main, &["commit", "-qm", "Initial"]);
        git(
            &main,
            &["worktree", "add", "-q", "-b", "topic", "../Second"],
        );
        (temp, main)
    }

    fn registered(main: &Path) -> Vec<catalog::Entry> {
        catalog::register(catalog::CatalogRequest { path: main.into() })
            .unwrap()
            .entries
    }

    #[test]
    fn registered_snapshot_uses_the_primary_branch_or_the_reviewed_local_tip() {
        let (_temp, main) = setup();
        git(&main, &["worktree", "add", "-q", "--detach", "../Detached"]);
        let linked = main.parent().unwrap().join("Second");
        git(&linked, &["commit", "--allow-empty", "-qm", "Another tip"]);
        fs::write(linked.join("file"), "updated\n").unwrap();
        let mut entries = registered(&main);
        entries.reverse();
        let first = inspect_registered(&entries, None).unwrap();
        assert_eq!(first.base, "stable");
        let topic = first.rows.iter().find(|r| r.branch == "topic").unwrap();
        assert_eq!(topic.path.as_deref(), Some(linked.as_path()));
        assert_eq!(topic.status, Status::Dirty);
        assert_eq!(topic.merged, Some(false));
        assert!(first
            .rows
            .iter()
            .any(|r| r.branch.is_empty() && r.merged.is_none()));
        let other = inspect_registered(&entries, Some(("topic", &topic.sha))).unwrap();
        assert_eq!(other.base_sha, topic.sha);
        assert!(other.rows.iter().any(|r| r.main && r.merged == Some(true)));
        assert!(inspect_registered(&entries, Some(("topic", &first.base_sha))).is_err());
        assert_eq!(
            serde_json::from_slice::<Snapshot>(&serde_json::to_vec(&other).unwrap()).unwrap(),
            other
        );
    }

    #[test]
    fn a_parent_does_not_authorize_missing_extra_or_replaced_members() {
        let (_temp, main) = setup();
        let mut entries = registered(&main);
        verify_registered(&entries).unwrap();
        assert!(inspect_registered(&entries[..1], None).is_err());
        entries[1].available = false;
        assert!(verify_registered(&entries).is_err());
        entries[1].available = true;
        entries[1].branch.push_str("-stale");
        assert!(verify_registered(&entries).is_err());
        let entries = registered(&main);
        let path = &entries[1].path;
        let moved = path.with_file_name("Previous");
        fs::rename(path, &moved).unwrap();
        assert!(verify_registered(&entries).is_err());
        // An identical reciprocal marker is not the original directory.
        fs::create_dir(path).unwrap();
        fs::copy(moved.join(".git"), path.join(".git")).unwrap();
        assert!(verify_registered(&entries).is_err());
    }

    #[test]
    fn review_only_settings_cannot_become_family_authority() {
        let (_temp, main) = setup();
        let entries = registered(&main);
        git(&main, &["config", "--local", "project.label", "other"]);
        assert!(verify_registered(&entries).is_err());
        assert!(inspect_registered(&entries, None).is_err());
    }
}
