//! Register one selected family without scanning its parent or opening sibling logs.
use std::collections::HashSet;
#[cfg(not(windows))]
use std::fs;
#[cfg(not(windows))]
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{checkout, full_id, invalid, repository_instance, LogRequest};
use crate::git::command::Git;
use crate::model::WorktreeInfo;
use crate::Result;

#[cfg(any(unix, windows))]
mod discovery;
#[cfg(all(test, target_os = "macos", feature = "primary-logs"))]
pub(crate) use discovery::audit_paths;
#[cfg(unix)]
pub use discovery::{
    assess, discover, inspect_family, register, Assessment, FamilyQuery, FamilyResult,
};
#[cfg(all(
    target_os = "macos",
    feature = "primary-logs",
    any(test, feature = "partial-practice")
))]
pub(crate) use discovery::{inspect_partial, Partial};
#[cfg(all(target_os = "macos", feature = "primary-logs"))]
pub use discovery::{inspect_primary, Primary, QuarantinedSlot, TagTip};

#[cfg(windows)]
pub use discovery::{
    register, scan_direct_candidates, standalone_assess, standalone_scan, with_direct_candidate,
    Assessment, DirectCandidate, FinderBatch, StandaloneBatch, StandaloneCursor,
};
#[cfg(windows)]
pub(super) fn windows_preflight(path: &Path) -> Result<(PathBuf, PathBuf, String)> {
    discovery::windows_preflight(path).map_err(|reason| invalid(reason).into())
}

#[cfg(not(unix))]
pub fn discover(_root: &Path, _path: &Path) -> std::result::Result<Catalog, &'static str> {
    Err("Discovery requires local checkout identity support.")
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogRequest {
    pub path: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct Catalog {
    pub selected: PathBuf,
    pub entries: Vec<Entry>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub member_id: String,
    pub family: String,
    pub instance: String,
    pub name: String,
    pub branch: String,
    pub main: bool,
    pub available: bool,
}

pub fn read(input: CatalogRequest) -> Result<Catalog> {
    let (page, common) = checkout(
        &Git::default(),
        &LogRequest {
            path: input.path,
            family: None,
            git_dir: None,
            cursor: None,
            selection: None,
            metadata_only: true,
            include_changes: false,
        },
        None,
    )?;
    let mut entries = Vec::new();
    let mut paths = HashSet::new();
    // Git lists the primary entry first even when invoked from a linked tree.
    // A bare primary has no checkout. Its first child is still a linked tree.
    for (index, tree) in page.worktrees.into_iter().enumerate() {
        if tree.bare {
            continue;
        }
        if !tree.path.is_absolute() || !paths.insert(tree.path.clone()) {
            return Err(invalid("Ambiguous checkout in the worktree list.").into());
        }
        let main = index == 0;
        let admin = verify_root(&tree, main, &common);
        if tree.path == page.path && admin.as_ref() != Some(&page.git_dir) {
            return Err(invalid("The selected checkout could not be verified.").into());
        }
        let branch = tree.branch.unwrap_or_else(|| match tree.head {
            Some(id) if full_id(&id) && tree.detached => format!("Detached HEAD  {}", &id[..10]),
            _ => "Unavailable".to_string(),
        });
        #[cfg(any(unix, windows))]
        let member_id = admin
            .as_ref()
            .map(|dir| super::read_member_generation(&tree.path, dir))
            .transpose()?
            .unwrap_or_default();
        #[cfg(not(any(unix, windows)))]
        let member_id = String::new();
        entries.push(Entry {
            member_id,
            path: tree.path,
            available: admin.is_some(),
            git_dir: admin.unwrap_or_default(),
            family: page.family.clone(),
            instance: page.instance.clone(),
            name: page.name.clone(),
            branch,
            main,
        });
    }
    if repository_instance(&common)? != page.instance {
        return Err(invalid("Repository identity changed during registration.").into());
    }
    Ok(Catalog {
        selected: page.path,
        entries,
    })
}

// A stale Git entry can point at a newly created, unrelated checkout. Check
// reciprocal pointers before calling it available, without running Git there.
pub(in crate::git) fn verify_root(
    tree: &WorktreeInfo,
    main: bool,
    common: &Path,
) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if tree.prunable {
            return None;
        }
        let (actual_common, admin, _) = windows_preflight(&tree.path).ok()?;
        (actual_common == common && main == (admin == actual_common)).then_some(admin)
    }
    #[cfg(not(windows))]
    {
        if tree.prunable || fs::canonicalize(&tree.path).ok()? != tree.path {
            return None;
        }
        let dot_git = tree.path.join(".git");
        if main {
            return (dot_git == common && dot_git.is_dir()).then_some(dot_git);
        }
        let admin = pointer(&dot_git, "gitdir: ")?;
        if admin.parent()? != common.join("worktrees")
            || pointer(&admin.join("commondir"), "")? != common
            || pointer(&admin.join("gitdir"), "")? != dot_git
        {
            return None;
        }
        Some(admin)
    }
}

#[cfg(not(windows))]
fn pointer(file: &Path, prefix: &str) -> Option<PathBuf> {
    // Git supports relative worktree pointers. Their base is the directory
    // containing each individual file, never the process working directory.
    const LIMIT: u64 = 64 * 1024;
    let info = fs::symlink_metadata(file).ok()?;
    if !info.is_file() || info.len() > LIMIT {
        return None;
    }
    let mut text = String::new();
    fs::File::open(file)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 != info.len() {
        return None;
    }
    let path = text.strip_prefix(prefix)?.trim_end_matches(['\r', '\n']);
    fs::canonicalize(file.parent()?.join(path)).ok()
}
