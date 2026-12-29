#[cfg(target_os = "macos")]
pub(crate) mod handoff;

use super::drafts::Drafts;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Action, Checkout, Entry, Reading, SavedRoot, Snapshot, Space, INVALID, LIMIT, MISSING, STALE,
};

const TAB_LIMIT: &str = "Choose between 1 and 32 different checkouts.";
const APPROVAL: &str =
    "The saved checkout or search scope differs. Review the original registration.";
const IN_USE: &str = "Close the selected tabs, change the target and remove any stars or saved space references before forgetting these checkouts.";
const NAME: &str = "Choose a unique space name of up to 64 characters on one line.";
const MAX_SLOTS: usize = 8192;
const MAX_SPACES: usize = 256;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tracking: Option<crate::tracking::ParentSet>,
    checkout: Checkout,
    family: usize,
    reading: Option<Reading>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    other_scopes: Vec<Reading>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Family {
    id: usize,
    family: String,
    instance: String,
    starred: bool,
    alias: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    path: PathBuf,
    identity: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    // Ordinary re-selection must never promote a receipt into a catalog
    // member. Omit the new field for untouched and pre-existing profiles.
    #[cfg(target_os = "macos")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) main_record: Option<super::MainRecord>,
    // A primary log is not a Member. Its slot can never become a tab,
    // working target, discovery scope or ordinary checkout grant.
    #[cfg(feature = "primary-logs")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) primary_logs: Vec<super_git_core::git::log::catalog::Primary>,
    // Never expose copy identity as a mutable layout action or renderer field.
    #[cfg(target_os = "macos")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) copy_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) columns: Option<super::ColumnLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) checkpoints: Option<crate::signals::State>,
    // A corrupt optional link index must not prevent access to a draft.
    // Validate this opaque section only when explicitly entering Linked Work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) linked: Option<serde_json::Value>,
    // A damaged bookmark section must not prevent recovery of a draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) bookmarks: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Drafts::is_initial")]
    pub(super) drafts: Drafts,
    version: u8,
    pub revision: u64,
    // IDs are insertion slots, never positions in a sorted list. A forgotten
    // slot stays empty so a delayed request cannot name a new registration.
    members: Vec<Option<Member>>,
    families: Vec<Family>,
    roots: Vec<Root>,
    tabs: Vec<usize>,
    viewing: Option<usize>,
    target: Option<usize>,
    recent: Vec<usize>,
    spaces: Vec<Space>,
    active: Option<String>,
    path_order: bool,
    #[serde(skip)]
    closed: Vec<(usize, usize)>,
}

// A user can review changed settings, but a different directory or a
// different scan boundary must not inherit this member's tabs or target.
fn same_binding(old: &Checkout, new: &Checkout) -> bool {
    old.path.as_os_str() == new.path.as_os_str()
        && old.git_dir.as_os_str() == new.git_dir.as_os_str()
        && old.family == new.family
        && old.instance == new.instance
        && old.member_id == new.member_id
        && old.main == new.main
        && old.scope.as_ref().map(|s| s.root.as_os_str())
            == new.scope.as_ref().map(|s| s.root.as_os_str())
}

impl State {
    pub fn new() -> Self {
        Self {
            version: 1,
            ..Self::default()
        }
    }

    fn member(&self, id: usize) -> Option<&Member> {
        self.members.get(id)?.as_ref()
    }

    pub fn entry(&self, id: usize) -> Option<&Checkout> {
        self.member(id).map(|row| &row.checkout)
    }

    pub fn tracking(&self, id: usize) -> Option<&crate::tracking::ParentSet> {
        self.member(id)?.tracking.as_ref()
    }
    pub fn track(
        &mut self,
        id: usize,
        parents: Option<crate::tracking::ParentSet>,
    ) -> Result<(), String> {
        let member = self
            .members
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or(MISSING)?;
        if !member.checkout.main || member.checkout.scope.is_some() {
            return Err(APPROVAL.into());
        }
        member.tracking = parents;
        Ok(())
    }
    pub fn registered(&self, id: usize) -> Result<Vec<Checkout>, String> {
        let anchor = self.member(id).ok_or(MISSING)?;
        if !anchor.checkout.main || anchor.checkout.scope.is_some() {
            return Err(APPROVAL.into());
        }
        Ok(self
            .members
            .iter()
            .flatten()
            .filter(|m| m.family == anchor.family && m.checkout.scope.is_none())
            .map(|m| m.checkout.clone())
            .collect())
    }

    pub fn root(&self, id: usize) -> Option<(&Path, &str)> {
        self.roots
            .get(id)
            .map(|r| (r.path.as_path(), r.identity.as_str()))
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut rows = HashMap::<usize, Vec<Entry>>::new();
        for (id, member) in self.members.iter().enumerate() {
            let Some(member) = member else { continue };
            let row = &member.checkout;
            rows.entry(member.family).or_default().push(Entry {
                id,
                family: member.family,
                name: row.name.clone(),
                branch: row.branch.clone(),
                checked_head: None,
                main: row.main,
                path: row.path.to_str().map(str::to_owned),
                tracking: if cfg!(target_os = "macos") && row.main && row.scope.is_none() {
                    Some(if member.tracking.is_some() {
                        "on"
                    } else {
                        "off"
                    })
                } else {
                    None
                },
                reading: member.reading.clone(),
                other_scopes: member.other_scopes.clone(),
                alias: None,
                starred: false,
                available: false,
                reason: Some("Unchecked".into()),
            });
        }
        let mut groups = Vec::new();
        for family in &self.families {
            let Some(mut entries) = rows.remove(&family.id) else {
                continue;
            };
            for entry in &mut entries {
                entry.alias.clone_from(&family.alias);
                entry.starred = family.starred;
            }
            if self.path_order {
                entries.sort_by(|a, b| a.path.cmp(&b.path));
            }
            entries.sort_by_key(|entry| !entry.main);
            groups.push(entries);
        }
        if self.path_order {
            groups.sort_by(|a, b| a[0].path.cmp(&b[0].path));
        }
        Snapshot {
            columns: self.columns.clone(),
            revision: self.revision,
            entries: groups.into_iter().flatten().collect(),
            tabs: self.tabs.clone(),
            viewing: self.viewing,
            target: self.target,
            recent: self.recent.clone(),
            spaces: self.spaces.clone(),
            active: self.active.clone(),
            reopen: self.closed.last().map(|&(id, _)| id),
            path_order: self.path_order,
            roots: self
                .roots
                .iter()
                .enumerate()
                .map(|(id, root)| SavedRoot {
                    id,
                    path: root.path.to_string_lossy().into_owned(),
                })
                .collect(),
        }
    }

    pub fn can_refresh(
        &self,
        id: usize,
        candidate: &Checkout,
        root: Option<(&Path, &str)>,
    ) -> bool {
        let Some(old) = self.entry(id) else {
            return false;
        };
        if !same_binding(old, candidate)
            || !digest(&candidate.identity)
            || (old.identity == candidate.identity && old.scope == candidate.scope)
        {
            return false;
        }
        match (&candidate.scope, root) {
            (None, None) => true,
            (Some(scope), Some((path, identity))) => {
                path.as_os_str() == scope.root.as_os_str()
                    && scope.proof.strip_prefix("v1:").is_some_and(digest)
                    && self.roots.iter().any(|saved| {
                        saved.path.as_os_str() == path.as_os_str() && saved.identity == identity
                    })
            }
            _ => false,
        }
    }

    pub fn register(
        &mut self,
        entries: Vec<Checkout>,
        root: Option<(PathBuf, String)>,
    ) -> Result<Vec<usize>, String> {
        if entries.is_empty() || entries.len() > 100 {
            return Err("Confirm between 1 and 100 verified checkouts at a time.".into());
        }
        let scope = root.as_ref().map(|(path, _)| path.as_os_str());
        let mut chosen = HashSet::new();
        for entry in &entries {
            if entry.scope.as_ref().map(|s| s.root.as_os_str()) != scope
                || !chosen.insert(entry.path.as_os_str())
            {
                return Err(APPROVAL.into());
            }
        }
        if let Some((path, identity)) = root {
            match self
                .roots
                .iter()
                .find(|r| r.path.as_os_str() == path.as_os_str())
            {
                Some(saved) if saved.identity != identity => return Err(APPROVAL.into()),
                Some(_) => {}
                None if self.roots.len() >= LIMIT => {
                    return Err("Up to 32 discovery roots can be saved.".into())
                }
                None => self.roots.push(Root { path, identity }),
            }
        }
        entries
            .into_iter()
            .map(|checkout| self.add(checkout))
            .collect()
    }

    fn add(&mut self, checkout: Checkout) -> Result<usize, String> {
        for (id, row) in self.members.iter_mut().enumerate() {
            let Some(member) = row else { continue };
            let old = &mut member.checkout;
            if old.path.as_os_str() == checkout.path.as_os_str() {
                if !same_binding(old, &checkout) {
                    return Err(APPROVAL.into());
                }
                // Only explicit registration reaches this point. Replace all
                // grant evidence together and keep the non-authoritative cursor.
                member.checkout = checkout;
                return Ok(id);
            }
        }
        if self.members.len() >= MAX_SLOTS {
            return Err("This profile has reached its registration limit.".into());
        }
        let id = self.members.len();
        let family = match self
            .families
            .iter()
            .find(|f| f.family == checkout.family && f.instance == checkout.instance)
        {
            Some(f) => f.id,
            None => {
                self.families.push(Family {
                    id,
                    family: checkout.family.clone(),
                    instance: checkout.instance.clone(),
                    starred: false,
                    alias: None,
                });
                id
            }
        };
        self.members.push(Some(Member {
            checkout,
            family,
            reading: None,
            tracking: None,
            other_scopes: Vec::new(),
        }));
        Ok(id)
    }

    fn family(&self, repo: usize) -> Result<usize, String> {
        let member = self.member(repo).ok_or(MISSING)?;
        self.families
            .iter()
            .position(|f| f.id == member.family)
            .ok_or(INVALID.into())
    }

    pub fn draft(
        &mut self,
        observed: Option<&crate::reader::Repository>,
        request: super::DraftRequest,
    ) -> Result<super::DraftView, String> {
        let id = self.target.ok_or(MISSING)?;
        let checkout = self.entry(id).ok_or(MISSING)?.clone();
        self.drafts.apply(id, &checkout, observed, request)
    }

    fn forget(&mut self, ids: &[usize]) -> Result<(), String> {
        if ids.iter().any(|&id| self.drafts.contains(id)) {
            return Err("Discard the saved draft before forgetting its checkout.".into());
        }
        if ids.is_empty() || ids.len() > self.members.len() {
            return Err(MISSING.into());
        }
        for &id in ids {
            if self.target == Some(id)
                || self.tabs.contains(&id)
                || self.families[self.family(id)?].starred
                || self.spaces.iter().any(|space| space.members.contains(&id))
            {
                return Err(IN_USE.into());
            }
        }
        // Forgetting an individual checkout also removes any ongoing
        // permission to inspect its parent through that family.
        let affected = ids
            .iter()
            .filter_map(|&id| self.member(id).map(|m| m.family))
            .collect::<HashSet<_>>();
        for member in self.members.iter_mut().flatten() {
            if affected.contains(&member.family) {
                member.tracking = None;
            }
        }
        for &id in ids {
            self.members[id] = None;
        }
        self.recent.retain(|id| !ids.contains(id));
        self.closed.retain(|(id, _)| !ids.contains(id));
        // Keep the display preference for an explicitly re-added family.
        let live: HashSet<_> = self.members.iter().flatten().map(|m| m.family).collect();
        self.families
            .retain(|f| f.alias.is_some() || live.contains(&f.id));
        Ok(())
    }

    pub fn remember(&mut self, id: usize, reading: Reading) -> Result<(), String> {
        if self.viewing != Some(id) || !valid_reading(&reading) {
            return Err(STALE.into());
        }
        // Keep one latest hint per exact local ref. Neither a branch label
        // nor an equal tip makes two scopes interchangeable.
        let row = self
            .members
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or(MISSING)?;
        row.other_scopes.retain(|r| r.scope != reading.scope);
        if let Some(prior) = row.reading.replace(reading.clone()) {
            if prior.scope != reading.scope {
                row.other_scopes.insert(0, prior);
                row.other_scopes.truncate(31);
            }
        }
        Ok(())
    }

    fn view(&mut self, repo: usize) -> Result<(), String> {
        if !self.tabs.contains(&repo) || self.member(repo).is_none() {
            return Err(MISSING.into());
        }
        self.viewing = Some(repo);
        self.target.get_or_insert(repo);
        self.recent.retain(|&id| id != repo);
        self.recent.insert(0, repo);
        self.recent.truncate(LIMIT);
        if let Some(space) = self
            .spaces
            .iter_mut()
            .find(|s| Some(&s.id) == self.active.as_ref())
        {
            if space.members.contains(&repo) {
                space.last_viewed = Some(repo);
            }
        }
        Ok(())
    }

    fn open(&mut self, repo: usize, index: usize) -> Result<(), String> {
        if !self.tabs.contains(&repo) {
            if self.tabs.len() >= LIMIT {
                return Err(TAB_LIMIT.into());
            }
            self.tabs.insert(index.min(self.tabs.len()), repo);
        }
        self.closed.retain(|&(id, _)| id != repo);
        self.view(repo)
    }

    fn close(&mut self, repo: usize) -> Result<(), String> {
        let index = self
            .tabs
            .iter()
            .position(|&tab| tab == repo)
            .ok_or(MISSING)?;
        self.tabs.remove(index);
        self.closed.push((repo, index));
        if self.closed.len() > LIMIT {
            self.closed.remove(0);
        }
        if self.viewing == Some(repo) {
            self.viewing = None;
            if let Some(&next) = self.tabs.get(index).or_else(|| self.tabs.last()) {
                self.view(next)?;
            }
        }
        Ok(())
    }

    fn space(&self, id: &str) -> Result<usize, String> {
        self.spaces
            .iter()
            .position(|s| s.id == id)
            .ok_or(STALE.into())
    }

    fn create(&mut self, name: String, members: Vec<usize>, save_tabs: bool) -> Result<(), String> {
        if self.spaces.len() >= MAX_SPACES {
            return Err("Up to 256 spaces can be saved.".into());
        }
        let mut space = Space {
            id: Uuid::new_v4().to_string(),
            name: space_name(&name)?,
            members,
            last_viewed: None,
        };
        if save_tabs {
            self.closed.clear();
            self.active = Some(space.id.clone());
            space.last_viewed = self.viewing;
        }
        self.spaces.push(space);
        Ok(())
    }

    pub fn apply(&mut self, action: Action) -> Result<(), String> {
        match action {
            Action::Open { repo } => self.open(repo, self.tabs.len())?,
            Action::Select { repo } => self.view(repo)?,
            Action::Close { repo } => self.close(repo)?,
            Action::Reopen {} => {
                let (repo, index) = self.closed.pop().ok_or("No closed tabs in this layout.")?;
                self.open(repo, index)?;
            }
            Action::MoveTab { repo, index } => {
                let from = self.tabs.iter().position(|&id| id == repo).ok_or(MISSING)?;
                reorder(&mut self.tabs, from, index)?;
            }
            Action::Pin { repo } => {
                if !self.tabs.contains(&repo) {
                    return Err(MISSING.into());
                }
                self.target = Some(repo);
            }
            Action::Star { repo } => {
                let index = self.family(repo)?;
                let group = &mut self.families[index];
                group.starred = !group.starred;
            }
            Action::Alias { repo, name } => {
                let index = self.family(repo)?;
                if !label(&name) {
                    return Err("Use up to 64 characters on one line.".into());
                }
                self.families[index].alias = nonempty(name.trim());
            }
            Action::Sort { path_order } => self.path_order = path_order,
            Action::MoveFamily { repo, index } => {
                if self.path_order {
                    return Err("Switch to Manual order first.".into());
                }
                let from = self.family(repo)?;
                let live: HashSet<_> = self.members.iter().flatten().map(|m| m.family).collect();
                let to = self
                    .families
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| live.contains(&f.id))
                    .nth(index)
                    .map(|(i, _)| i)
                    .ok_or(STALE)?;
                reorder(&mut self.families, from, to)?;
            }
            Action::Forget { members } => self.forget(&members)?,
            Action::CreateSpace { name, members } => self.create(name, members, false)?,
            Action::SaveTabs { name } => self.create(name, self.tabs.clone(), true)?,
            Action::EditSpace { id, name, members } => {
                let index = self.space(&id)?;
                let space = &mut self.spaces[index];
                space.name = space_name(&name)?;
                space.last_viewed = space.last_viewed.filter(|id| members.contains(id));
                space.members = members;
            }
            Action::OpenSpace { id } => {
                let space = &self.spaces[self.space(&id)?];
                let repo = space.last_viewed.unwrap_or(space.members[0]);
                self.tabs.clone_from(&space.members);
                self.active = Some(id);
                self.closed.clear();
                self.view(repo)?;
            }
            Action::UpdateSpace { id } => {
                if self.active.as_ref() != Some(&id) {
                    return Err(STALE.into());
                }
                let index = self.space(&id)?;
                self.spaces[index].members.clone_from(&self.tabs);
                self.spaces[index].last_viewed = self.viewing;
            }
            Action::DeleteSpace { id } => {
                self.spaces.remove(self.space(&id)?);
                if self.active.as_ref() == Some(&id) {
                    self.active = None;
                }
            }
            Action::MoveSpace { id, index } => {
                let from = self.space(&id)?;
                reorder(&mut self.spaces, from, index)?;
            }
        }
        Ok(())
    }
}

fn reorder<T>(items: &mut Vec<T>, from: usize, to: usize) -> Result<(), String> {
    if to >= items.len() {
        return Err(STALE.into());
    }
    let item = items.remove(from);
    items.insert(to, item);
    Ok(())
}

fn label(s: &str) -> bool {
    s.len() <= 256
        && s.chars().count() <= 64
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

fn nonempty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

fn space_name(s: &str) -> Result<String, String> {
    if !label(s) {
        return Err(NAME.into());
    }
    nonempty(s.trim()).ok_or(NAME.into())
}

// Parse only the profile's shape here. The worker must still resolve each
// saved location and reverify every grant before it can read any repository.
impl State {
    #[cfg(feature = "primary-logs")]
    pub(super) fn only_primary(&self) -> bool {
        self.main_record.is_none()
            && self.primary_logs.len() <= 1
            && self.members.is_empty()
            && self.roots.is_empty()
            && self.spaces.is_empty()
            && self.columns.is_none()
            && self.checkpoints.is_none()
            && self.linked.is_none()
            && self.bookmarks.is_none()
            && self.drafts.is_initial()
            && self.copy_id.is_none()
            && self.revision == self.primary_logs.len() as u64
    }

    pub fn validate(&self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        if let Some(record) = &self.main_record {
            record.validate()?;
        }
        #[cfg(feature = "primary-logs")]
        if !self.primary_logs.is_empty() && !self.only_primary() {
            return Err(INVALID.into());
        }
        if self.version != 1
            || self.revision > 9_007_199_254_740_991
            || self.members.len() > MAX_SLOTS
            || self.families.len() > self.members.len()
            || self.roots.len() > LIMIT
            || self.spaces.len() > MAX_SPACES
        {
            return Err(INVALID.into());
        }
        if let Some(state) = &self.checkpoints {
            state.validate()?;
        }
        self.drafts.validate(|id| self.entry(id))?;
        if let Some(layout) = &self.columns {
            layout.validate()?;
        }
        let mut roots = HashSet::new();
        for root in &self.roots {
            if !exact(&root.path) || !digest(&root.identity) || !roots.insert(root.path.as_os_str())
            {
                return Err(INVALID.into());
            }
        }
        let mut groups = HashMap::new();
        let mut identities = HashSet::new();
        for group in &self.families {
            if group.id >= self.members.len()
                || !id_hash(&group.family)
                || !id_hash(&group.instance)
                || !identities.insert((&group.family, &group.instance))
                || groups.insert(group.id, group).is_some()
                || group
                    .alias
                    .as_deref()
                    .is_some_and(|s| !label(s) || s.is_empty() || s != s.trim())
            {
                return Err(INVALID.into());
            }
        }
        let mut paths = HashSet::new();
        let mut admin = HashSet::new();
        let mut mains = HashSet::new();
        for member in self.members.iter().flatten() {
            let c = &member.checkout;
            if let Some(parents) = &member.tracking {
                if !c.main || c.scope.is_some() {
                    return Err(INVALID.into());
                }
                parents.validate(c, None)?;
            }
            let group = groups.get(&member.family).ok_or(INVALID)?;
            if c.family != group.family
                || c.instance != group.instance
                || !id_hash(&c.member_id)
                || !digest(&c.identity)
                || !paths.insert(c.path.as_os_str())
                || !admin.insert(c.git_dir.as_os_str())
                || !exact(&c.path)
                || !exact(&c.git_dir)
                || (c.main
                    && (!mains.insert(group.id)
                        || c.git_dir.as_os_str() != c.path.join(".git").as_os_str()))
                || !simple(&c.name, 1024)
                || !simple(&c.branch, 4096)
                || member.reading.as_ref().is_some_and(|r| !valid_reading(r))
                || member.other_scopes.len() > 31
                || member.other_scopes.iter().any(|r| !valid_reading(r))
                || member
                    .other_scopes
                    .iter()
                    .chain(member.reading.iter())
                    .map(|r| &r.scope)
                    .collect::<HashSet<_>>()
                    .len()
                    != member.other_scopes.len() + usize::from(member.reading.is_some())
            {
                return Err(INVALID.into());
            }
            if let Some(scope) = &c.scope {
                if !roots.contains(scope.root.as_os_str())
                    || !c.path.starts_with(&scope.root)
                    || !c.git_dir.starts_with(&scope.root)
                    || !scope.proof.strip_prefix("v1:").is_some_and(digest)
                {
                    return Err(INVALID.into());
                }
            }
        }
        if !self.valid_ids(&self.tabs)
            || !self.valid_ids(&self.recent)
            || self.viewing.is_none() != self.tabs.is_empty()
            || self.viewing.is_some_and(|id| !self.tabs.contains(&id))
            || self.target.is_none() && !self.tabs.is_empty()
            || self.target.is_some_and(|id| self.entry(id).is_none())
            || self
                .active
                .as_ref()
                .is_some_and(|id| self.space(id).is_err())
        {
            return Err(INVALID.into());
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for space in &self.spaces {
            if space_name(&space.name)? != space.name || !names.insert(space.name.to_lowercase()) {
                return Err(NAME.into());
            }
            if space.members.is_empty() || !self.valid_ids(&space.members) {
                return Err(TAB_LIMIT.into());
            }
            if Uuid::try_parse(&space.id).is_err()
                || !ids.insert(&space.id)
                || space
                    .last_viewed
                    .is_some_and(|id| !space.members.contains(&id))
            {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }

    fn valid_ids(&self, ids: &[usize]) -> bool {
        let mut seen = HashSet::new();
        ids.len() <= LIMIT
            && ids
                .iter()
                .all(|&id| seen.insert(id) && self.member(id).is_some())
    }
}

pub(super) fn exact(path: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(),
        Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(_)))
    {
        return false;
    }
    path.is_absolute()
        && path.file_name().is_some()
        && path.to_str().is_some_and(|p| simple(p, 32768))
        && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str()
        && !path.components().any(|c| {
            matches!(
                c,
                std::path::Component::CurDir | std::path::Component::ParentDir
            )
        })
}

fn simple(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

pub(super) fn digest(text: &str) -> bool {
    text.len() == 64 && hexadecimal(text)
}

fn id_hash(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(digest)
}

pub(super) fn hexadecimal(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn valid_reading(reading: &Reading) -> bool {
    matches!(reading.sha.len(), 40 | 64)
        && hexadecimal(&reading.sha)
        && reading.offset < 200_000
        && reading.first < 200_000
        && (0.0..4096.0).contains(&reading.pixel)
        && (matches!(reading.scope.as_str(), "HEAD" | "ALL")
            || (simple(&reading.scope, 1024)
                && ["refs/heads/", "refs/remotes/", "refs/tags/"]
                    .iter()
                    .any(|prefix| {
                        reading
                            .scope
                            .strip_prefix(prefix)
                            .is_some_and(|name| !name.is_empty())
                    })))
}
