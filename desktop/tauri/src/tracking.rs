//! A family observation is not a checkout grant. The native host holds the
//! proposed parents and proof across review, never a renderer-supplied path.
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::reader::Checkout;

#[cfg(target_os = "macos")]
mod macos;

const INVALID: &str = "Choose a registered main worktree and its direct family members.";
const STALE: &str = "The main worktree or approved folders changed. Review the family again.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Request {
    Preview { registered: Vec<Checkout> },
    Confirm { parents: ParentSet, proof: String },
    Refresh { parents: ParentSet },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Parent {
    path: PathBuf,
    identity: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registered {
    path: PathBuf,
    git_dir: PathBuf,
    member_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParentSet {
    family: String,
    instance: String,
    registered: Vec<Registered>,
    parents: Vec<Parent>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub parents: ParentSet,
    pub proof: String,
    pub entries: Vec<Row>,
    pub excluded: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub member_id: String,
    pub branch: String,
    pub main: bool,
    pub available: bool,
    pub status: String,
    pub locked: bool,
    pub detached: bool,
    pub prunable: bool,
}

fn digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

fn exact(path: &Path) -> bool {
    path.is_absolute()
        && path.file_name().is_some()
        && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str()
        && path
            .to_str()
            .is_some_and(|s| s.len() < 1024 && !s.chars().any(char::is_control))
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
}

impl ParentSet {
    // A saved parent list cannot grant access on behalf of a checkout
    // that is no longer registered under that exact direct identity.
    pub fn has_registrations(&self, members: &[Checkout]) -> bool {
        self.registered.iter().all(|saved| {
            members.iter().any(|member| {
                member.scope.is_none()
                    && member.family == self.family
                    && member.instance == self.instance
                    && member.path.as_os_str() == saved.path.as_os_str()
                    && member.git_dir.as_os_str() == saved.git_dir.as_os_str()
                    && member.member_id == saved.member_id
            })
        })
    }

    // A freshly approved registration can change which rows count as new,
    // but cannot add a parent to an old permission.
    pub fn observations(&self, members: &[Checkout]) -> Result<Self, String> {
        if !self.has_registrations(members) {
            return Err(STALE.into());
        }
        let mut result = self.clone();
        for member in members {
            if member.scope.is_some()
                || member.family != self.family
                || member.instance != self.instance
                || !self
                    .parents
                    .iter()
                    .any(|p| member.path.parent().map(Path::as_os_str) == Some(p.path.as_os_str()))
                || result
                    .registered
                    .iter()
                    .any(|r| r.path.as_os_str() == member.path.as_os_str())
            {
                continue;
            }
            if result.registered.len() >= 100 {
                return Err(INVALID.into());
            }
            result.registered.push(Registered {
                path: member.path.clone(),
                git_dir: member.git_dir.clone(),
                member_id: member.member_id.clone(),
            });
        }
        Ok(result)
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.parents.iter().map(|p| p.path.clone()).collect()
    }

    // Validate saved state without touching the filesystem or permitting a
    // wider parent merely because a current worktree points there.
    pub fn validate(&self, anchor: &Checkout, practice: Option<&Path>) -> Result<(), String> {
        let expected = self.derived(anchor, practice)?;
        if self.paths() != expected || self.parents.iter().any(|p| !digest(&p.identity)) {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn derived(&self, anchor: &Checkout, practice: Option<&Path>) -> Result<Vec<PathBuf>, String> {
        if !anchor.main
            || anchor.scope.is_some()
            || self.family != anchor.family
            || !digest(&self.family)
            || self.instance != anchor.instance
            || !digest(&self.instance)
            || !exact(&anchor.path)
            || anchor.git_dir.as_os_str() != anchor.path.join(".git").as_os_str()
            || !(1..=100).contains(&self.registered.len())
            || practice.is_some_and(|root| !exact(root))
        {
            return Err(INVALID.into());
        }
        let mut parents = BTreeSet::new();
        let mut paths = BTreeSet::new();
        let mut admins = BTreeSet::new();
        let slots = anchor.git_dir.join("worktrees");
        for row in &self.registered {
            let parent = row.path.parent().ok_or(INVALID)?;
            let valid_admin = if row.path == anchor.path {
                row.git_dir == anchor.git_dir && row.member_id == anchor.member_id
            } else {
                row.git_dir.parent() == Some(&slots)
            };
            if !exact(&row.path)
                || !exact(&row.git_dir)
                || !exact(parent)
                || row
                    .path
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(".git"))
                || !digest(&row.member_id)
                || !valid_admin
                || !paths.insert(&row.path)
                || !admins.insert(&row.git_dir)
                || practice.is_some_and(|root| !parent.starts_with(root))
            {
                return Err(INVALID.into());
            }
            parents.insert(parent.to_owned());
        }
        if !paths.contains(&anchor.path) || parents.len() > 32 {
            return Err(INVALID.into());
        }
        Ok(parents.into_iter().collect())
    }
}

#[cfg(target_os = "macos")]
pub use macos::inspect;

#[cfg(not(target_os = "macos"))]
pub fn inspect(_: &Checkout, _: Request, _: Option<&Path>) -> Result<Report, String> {
    Err("Family tracking is unavailable on this platform.".into())
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
