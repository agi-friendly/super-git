//! Explicit local groups. Membership follows a repository instance and full
//! object ID; navigation always requires the original registered checkout.
use crate::reader::{Checkout, ReadRequest};
use crate::revision::Anchor;
use crate::workspace::Reading;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use uuid::Uuid;

mod inspect;
pub use inspect::{inspect, Check, Output};
#[cfg(test)]
mod tests;

const INVALID: &str = "Linked Work is unavailable. The saved data was preserved.";
const STALE: &str = "The selection or saved links changed. Reopen Linked Work.";
const CHANGED: &str = "The original checkout or its approval changed. No substitute was opened.";
const NAME: &str = "Choose a unique work name on one line (1–100 characters).";
const DISTINCT: &str = "Select a different commit. Sibling worktrees share the same commits.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    ticket: String,
    row: usize,
}

// Edits use a revision plus stable opaque IDs. A reordering or deletion must
// not let an old button change the member now occupying the same position.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    List {
        row: Option<Row>,
    },
    Mark {
        revision: u64,
        row: Row,
    },
    Clear {
        revision: u64,
    },
    Link {
        revision: u64,
        row: Row,
        name: String,
    },
    Add {
        revision: u64,
        row: Row,
        group: String,
    },
    Repoint {
        revision: u64,
        row: Row,
        group: String,
    },
    Rename {
        revision: u64,
        group: String,
        name: String,
    },
    Remove {
        revision: u64,
        group: String,
        member: String,
    },
    Open {
        revision: u64,
        group: String,
        member: String,
    },
}

impl Request {
    pub fn row(&self) -> Option<(&str, usize)> {
        match self {
            Self::List { row: Some(row) }
            | Self::Mark { row, .. }
            | Self::Link { row, .. }
            | Self::Add { row, .. }
            | Self::Repoint { row, .. } => Some((&row.ticket, row.row)),
            _ => None,
        }
    }

    fn revision(&self) -> Option<u64> {
        match self {
            Self::List { .. } => None,
            Self::Mark { revision, .. }
            | Self::Clear { revision }
            | Self::Link { revision, .. }
            | Self::Add { revision, .. }
            | Self::Repoint { revision, .. }
            | Self::Rename { revision, .. }
            | Self::Remove { revision, .. }
            | Self::Open { revision, .. } => Some(*revision),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct State {
    version: u8,
    revision: u64,
    pending: Option<Endpoint>,
    groups: Vec<Group>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 1,
            revision: 0,
            pending: None,
            groups: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    name: String,
    members: Vec<Endpoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    id: String,
    repo: usize,
    source: String,
    family: String,
    binding: String,
    scope: String,
    sha: String,
}

#[derive(Debug, Serialize)]
pub struct Reply {
    revision: u64,
    pending: Option<Member>,
    groups: Vec<GroupView>,
}

#[derive(Debug, Serialize)]
struct GroupView {
    id: String,
    name: String,
    members: Vec<Member>,
}

#[derive(Debug, Serialize)]
struct Member {
    id: String,
    repo: usize,
    source: String,
    scope: String,
    sha: String,
    current: bool,
    here: bool,
}

pub struct Plan {
    pub checks: Vec<Check>,
    previous: String,
    next: Option<State>,
    current: Option<Endpoint>,
    opening: bool,
}

pub struct Jump {
    pub repo: usize,
    pub reading: Reading,
}

fn digest(value: impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(&value).map_err(|_| INVALID)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn hex(value: &str) -> bool {
    value
        .bytes()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| !uuid.is_nil() && uuid.to_string() == id)
}

fn family(c: &Checkout) -> Result<String, String> {
    if c.family.is_empty() || c.instance.is_empty() {
        return Err(CHANGED.into());
    }
    digest((&c.family, &c.instance))
}

fn binding(c: &Checkout) -> Result<String, String> {
    if c.identity.is_empty() || c.member_id.is_empty() {
        return Err(CHANGED.into());
    }
    // Do not persist path authority. Even with the same catalog slot, an
    // altered grant must be explicitly repointed from a freshly verified row.
    digest((&c.path, &c.git_dir, &c.member_id, &c.identity, &c.scope))
}

// Bookmarks need the same exact local binding, not the family-wide
// equivalence used to group Linked Work. Never persist a link endpoint.
pub(crate) fn bookmark_binding(checkout: &Checkout) -> Result<String, String> {
    digest((family(checkout)?, binding(checkout)?))
}

impl Check {
    pub(crate) fn loaded_row(
        anchor: &Anchor,
        checkout: &Checkout,
        row: usize,
    ) -> Result<Self, String> {
        Ok(Self::row(
            Endpoint::from_row(anchor, checkout)?,
            anchor.clone(),
            row,
        ))
    }

    pub(crate) fn verified_row(&self, output: Output) -> Result<(), String> {
        if self.finish(output)?.is_some() {
            return Err(STALE.into());
        }
        Ok(())
    }
}

impl Endpoint {
    fn from_row(row: &Anchor, checkout: &Checkout) -> Result<Self, String> {
        if checkout.identity != row.identity {
            return Err(CHANGED.into());
        }
        let endpoint = Self {
            id: Uuid::new_v4().to_string(),
            repo: row.repo,
            source: checkout.name.clone(),
            family: family(checkout)?,
            binding: binding(checkout)?,
            scope: row.scope.clone(),
            sha: row.selection.clone(),
        };
        endpoint.validate()?;
        Ok(endpoint)
    }

    fn request(&self) -> ReadRequest {
        ReadRequest {
            repo: self.repo,
            scope: self.scope.clone(),
            snapshot: None,
            offset: 0,
            mode: "page".into(),
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id)
            || self.repo >= 8192
            || self.source.is_empty()
            || self.source.len() > 1024
            || self.source.chars().any(char::is_control)
            || !matches!(self.sha.len(), 40 | 64)
            || !hex(&self.sha)
            || [&self.family, &self.binding]
                .iter()
                .any(|s| s.len() != 64 || !hex(s))
            || self.request().checked_scope().is_err()
            || self.scope.ends_with('/')
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    fn matches(&self, other: &Self) -> bool {
        self.family == other.family && self.sha == other.sha
    }

    fn display(&self, selected: Option<&Self>) -> Member {
        let current = selected.is_some_and(|e| self.matches(e));
        Member {
            id: self.id.clone(),
            source: self.source.clone(),
            repo: self.repo,
            scope: self.scope.clone(),
            sha: self.sha.clone(),
            current,
            here: current
                && selected.is_some_and(|e| {
                    self.repo == e.repo && self.binding == e.binding && self.scope == e.scope
                }),
        }
    }
}

impl State {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.revision > 9_007_199_254_740_991
            || self.groups.len() > 256
            || self.groups.iter().map(|g| g.members.len()).sum::<usize>() > 1024
        {
            return Err(INVALID.into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        if let Some(mark) = &self.pending {
            mark.validate()?;
            ids.insert(&mark.id);
        }
        for group in &self.groups {
            if !valid_id(&group.id) || !ids.insert(&group.id) || group.members.len() < 2 {
                return Err(INVALID.into());
            }
            if group.name.trim() != group.name
                || group.name.is_empty()
                || group.name.chars().count() > 100
                || group.name.chars().any(char::is_control)
                || !names.insert(group.name.to_lowercase())
            {
                return Err(NAME.into());
            }
            let mut commits = HashSet::new();
            for member in &group.members {
                member.validate()?;
                if !ids.insert(&member.id) || !commits.insert((&member.family, &member.sha)) {
                    return Err(DISTINCT.into());
                }
            }
        }
        Ok(())
    }

    fn group(&mut self, id: &str) -> Result<&mut Group, String> {
        self.groups
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or_else(|| STALE.into())
    }

    pub fn plan(
        &self,
        request: Request,
        selected: Option<(Anchor, &Checkout)>,
    ) -> Result<Plan, String> {
        self.validate()?;
        if request.revision().is_some_and(|rev| rev != self.revision) {
            return Err(STALE.into());
        }
        let current = match (request.row(), &selected) {
            (Some((ticket, row)), Some((anchor, checkout))) if !ticket.is_empty() && row < 100 => {
                Some(Endpoint::from_row(anchor, checkout)?)
            }
            (None, None) => None,
            _ => return Err(STALE.into()),
        };
        let mut plan = Plan {
            previous: digest(self)?,
            current: current.clone(),
            checks: Vec::new(),
            next: None,
            opening: false,
        };
        if matches!(request, Request::List { .. }) {
            return Ok(plan);
        }
        let mut next = self.clone();
        if let Some(endpoint) = &current {
            let row = request.row().ok_or(STALE)?.1;
            let anchor = selected.ok_or(STALE)?.0;
            plan.checks.push(Check::row(endpoint.clone(), anchor, row));
        }
        match request {
            Request::List { .. } => return Err(STALE.into()),
            Request::Mark { .. } if next.pending.is_none() => next.pending = current,
            Request::Clear { .. } if next.pending.is_some() => next.pending = None,
            Request::Mark { .. } | Request::Clear { .. } => return Err(STALE.into()),
            Request::Link { name, .. } => {
                let first = next.pending.take().ok_or(STALE)?;
                plan.checks.insert(0, Check::saved(first.clone(), false));
                next.groups.insert(
                    0,
                    Group {
                        id: Uuid::new_v4().to_string(),
                        name: name.trim().to_owned(),
                        members: vec![first, current.ok_or(STALE)?],
                    },
                );
            }
            Request::Add { group, .. } => next.group(&group)?.members.push(current.ok_or(STALE)?),
            Request::Repoint { group, .. } => {
                let mut endpoint = current.ok_or(STALE)?;
                let original = next
                    .group(&group)?
                    .members
                    .iter_mut()
                    .find(|m| m.matches(&endpoint))
                    .ok_or(STALE)?;
                endpoint.id = original.id.clone();
                *original = endpoint;
            }
            Request::Rename { group, name, .. } => {
                next.group(&group)?.name = name.trim().to_owned()
            }
            Request::Remove { group, member, .. } => {
                let members = &mut next.group(&group)?.members;
                let index = members.iter().position(|m| m.id == member).ok_or(STALE)?;
                members.remove(index);
                if members.len() < 2 {
                    next.groups.retain(|g| g.id != group);
                }
            }
            Request::Open { group, member, .. } => {
                let endpoint = next
                    .group(&group)?
                    .members
                    .iter()
                    .find(|m| m.id == member)
                    .ok_or(STALE)?;
                plan.checks.push(Check::saved(endpoint.clone(), true));
                plan.opening = true;
                return Ok(plan);
            }
        }
        next.revision += 1;
        next.validate()?;
        plan.next = Some(next);
        Ok(plan)
    }

    /// The host must still recheck session, cursor and grants before publish.
    /// It saves the candidate atomically before acknowledging an edit.
    pub fn publish(
        &self,
        plan: Plan,
        outputs: Vec<Output>,
    ) -> Result<(Reply, Option<State>, Option<Jump>), String> {
        if plan.previous != digest(self)? || plan.checks.len() != outputs.len() {
            return Err(STALE.into());
        }
        let mut jump = None;
        for (check, output) in plan.checks.iter().zip(outputs) {
            jump = check.finish(output)?;
        }
        if plan.opening != jump.is_some() {
            return Err(STALE.into());
        }
        let view = plan.next.as_ref().unwrap_or(self);
        Ok((view.reply(plan.current.as_ref()), plan.next, jump))
    }

    fn reply(&self, current: Option<&Endpoint>) -> Reply {
        let member = |endpoint: &Endpoint| endpoint.display(current);
        Reply {
            revision: self.revision,
            pending: self.pending.as_ref().map(member),
            groups: self
                .groups
                .iter()
                .map(|group| GroupView {
                    id: group.id.clone(),
                    name: group.name.clone(),
                    members: group.members.iter().map(member).collect(),
                })
                .collect(),
        }
    }
}
