//! Native, profile-local navigation. A registered checkout is an exact
//! location to recheck, never a Git mutation or a cached verification.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::reader::Checkout;

mod columns;
#[cfg(target_os = "macos")]
mod direct;
#[cfg(target_os = "macos")]
pub(crate) use direct::{main_profile, valid_main_path, MainRecord};
mod drafts;
pub use columns::ColumnLayout;
pub use drafts::{DraftRequest, DraftView};

mod model;
#[cfg(target_os = "macos")]
pub(crate) use model::handoff;
mod store;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;
#[cfg(all(windows, feature = "organizer-changes"))]
pub(crate) use windows::acl;

use model::State;
use store::Store;

const INVALID: &str = "Invalid workspace state. The saved profile was preserved.";
const STALE: &str = "Workspace changed. Refresh and try again.";
const MISSING: &str = "This checkout is no longer registered.";
const LIMIT: usize = 32;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    pub scope: String,
    pub sha: String,
    pub offset: usize,
    pub first: usize,
    pub pixel: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub members: Vec<usize>,
    pub last_viewed: Option<usize>,
}

// A point-in-time observation, never part of a saved checkout or a read grant.
#[derive(Debug, Clone, Serialize)]
pub struct CheckedHead {
    pub sha: Option<String>,
    pub branch: Option<String>,
}

// Only display fields cross IPC. The renderer cannot supply a checkout,
// directory, family identity, discovery approval or verification result.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub tracking: Option<&'static str>,
    pub id: usize,
    pub family: usize,
    pub name: String,
    pub branch: String,
    #[serde(rename = "checkedHead", skip_serializing_if = "Option::is_none")]
    pub checked_head: Option<CheckedHead>,
    pub main: bool,
    pub alias: Option<String>,
    pub starred: bool,
    pub path: Option<String>,
    pub reading: Option<Reading>,
    pub other_scopes: Vec<Reading>,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedRoot {
    pub id: usize,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub columns: Option<ColumnLayout>,
    pub revision: u64,
    pub entries: Vec<Entry>,
    pub tabs: Vec<usize>,
    pub viewing: Option<usize>,
    pub target: Option<usize>,
    pub recent: Vec<usize>,
    pub spaces: Vec<Space>,
    pub active: Option<String>,
    pub reopen: Option<usize>,
    pub path_order: bool,
    pub roots: Vec<SavedRoot>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Open {
        repo: usize,
    },
    Select {
        repo: usize,
    },
    Close {
        repo: usize,
    },
    Pin {
        repo: usize,
    },
    Star {
        repo: usize,
    },
    Reopen {},
    Alias {
        repo: usize,
        name: String,
    },
    MoveTab {
        repo: usize,
        index: usize,
    },
    MoveFamily {
        repo: usize,
        index: usize,
    },
    Sort {
        path_order: bool,
    },
    Forget {
        members: Vec<usize>,
    },
    CreateSpace {
        name: String,
        members: Vec<usize>,
    },
    SaveTabs {
        name: String,
    },
    EditSpace {
        id: String,
        name: String,
        members: Vec<usize>,
    },
    OpenSpace {
        id: String,
    },
    DeleteSpace {
        id: String,
    },
    UpdateSpace {
        id: String,
    },
    MoveSpace {
        id: String,
        index: usize,
    },
}

pub struct Workspace {
    bookmark_clock: Option<crate::bookmarks::Clock>,
    store: Store,
    state: State,
}

impl Workspace {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let store = Store::open(dir)?;
        let state = match store.bytes() {
            Some(bytes) => serde_json::from_slice::<State>(bytes).map_err(|_| INVALID)?,
            None => State::new(),
        };
        #[cfg(target_os = "macos")]
        if store.bytes().is_some() {
            store.verify_copy(&state)?;
        }
        state.validate()?;
        #[cfg(target_os = "macos")]
        if state.main_record.is_some() && !main_profile(store.verified_directory()?) {
            return Err(INVALID.into());
        }
        Ok(Self {
            store,
            state,
            bookmark_clock: Some(Default::default()),
        })
    }

    #[cfg(any(
        feature = "fetch-practice",
        feature = "workspace-write-lab",
        feature = "manager-branches",
        feature = "organizer-changes"
    ))]
    pub(crate) fn verify_current(&self) -> Result<(), String> {
        self.store.verified_generation().map(|_| ())
    }

    pub(crate) fn verified_generation(&self) -> Result<&str, String> {
        self.store.verified_generation()
    }

    // Seed both tabs and the saved space in one atomic local update. Do
    // not re-register a replacement checkout or overwrite a saved draft.
    #[cfg(feature = "organizer-changes")]
    pub(crate) fn sealed(dir: &Path, entries: [Checkout; 2]) -> Result<(Self, bool), String> {
        let mut model = Self::open(dir)?;
        let restart = model.store.bytes().is_some();
        if !restart {
            model.change(0, |next| {
                let ids = next.register(entries.to_vec(), None)?;
                for repo in ids {
                    next.apply(Action::Open { repo })?;
                }
                next.apply(Action::Pin { repo: 0 })?;
                next.apply(Action::SaveTabs {
                    name: "Review".into(),
                })
            })?;
        }
        model.verify_current()?;
        let snapshot = model.snapshot();
        if snapshot.entries.len() != 2
            || !snapshot.roots.is_empty()
            || entries.iter().enumerate().any(|(id, entry)| {
                model.entry(id) != Some(entry) || model.tracked_parents(id).is_some()
            })
        {
            return Err(STALE.into());
        }
        Ok((model, restart))
    }

    #[cfg(feature = "primary-logs")]
    pub(crate) fn primary_logs(
        &self,
    ) -> Result<&[super_git_core::git::log::catalog::Primary], String> {
        self.store.verified_generation()?;
        if !self.state.only_primary() {
            return Err(INVALID.into());
        }
        Ok(&self.state.primary_logs)
    }

    #[cfg(feature = "primary-logs")]
    pub(crate) fn register_primary(
        &mut self,
        grant: super_git_core::git::log::catalog::Primary,
    ) -> Result<(), String> {
        if !self.primary_logs()?.is_empty() {
            return Err(STALE.into());
        }
        self.change(0, |state| {
            state.primary_logs.push(grant);
            Ok(())
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.state.snapshot()
    }

    #[cfg(target_os = "macos")]
    pub fn patch_exclusions(&self) -> Result<crate::patch_export::Forbidden, String> {
        let mut paths = vec![self.store.verified_directory()?.to_path_buf()];
        for row in self.snapshot().entries {
            let checkout = self.entry(row.id).ok_or(MISSING)?;
            paths.extend([checkout.path.clone(), checkout.git_dir.clone()]);
        }
        crate::patch_export::Forbidden::new(paths)
    }

    pub fn checkpoints(&self) -> crate::signals::State {
        self.state.checkpoints.clone().unwrap_or_default()
    }
    pub fn set_checkpoints(&mut self, checkpoints: crate::signals::State) -> Result<(), String> {
        let mut next = self.state.clone();
        next.checkpoints = Some(checkpoints);
        self.persist(next)
    }

    pub(crate) fn bookmark_time(&mut self, floor: u64) -> Result<crate::bookmarks::Sample, String> {
        self.bookmark_clock.as_mut().ok_or(STALE)?.observe(floor)
    }

    pub(crate) fn bookmarks(&self) -> Result<crate::bookmarks::Bookmarks, String> {
        self.store.verified_generation()?;
        crate::bookmarks::Bookmarks::load(self.state.bookmarks.as_ref())
    }

    pub(crate) fn set_bookmarks(
        &mut self,
        bookmarks: crate::bookmarks::Bookmarks,
    ) -> Result<(), String> {
        let mut next = self.state.clone();
        next.bookmarks = Some(bookmarks.encode()?);
        self.persist_bookmarks(next)
    }

    pub(crate) fn draft_owner(&self, target: usize) -> Option<&str> {
        self.state.drafts.reference_id(target)
    }

    pub(crate) fn check_pin_token(&self, target: usize, token: &str) -> Result<(), String> {
        self.state
            .drafts
            .check_reference_token(target, self.entry(target).ok_or(STALE)?, token)
    }

    // Identity allocation and the first reference must either both reach
    // disk or both remain unpublished. The text and edit counter stay put.
    pub(crate) fn attach_reference(
        &mut self,
        target: usize,
        attach: impl FnOnce(String) -> Result<crate::bookmarks::Bookmarks, String>,
    ) -> Result<(), String> {
        let mut next = self.state.clone();
        let owner = next.drafts.ensure_reference_id(target)?;
        next.bookmarks = Some(attach(owner)?.encode()?);
        self.persist_bookmarks(next)
    }

    fn persist_bookmarks(&mut self, next: State) -> Result<(), String> {
        // A failed clock-floor write can leave the durable result uncertain.
        // Refuse further bookmark responses until a fresh open verifies it.
        self.persist(next).inspect_err(|_| {
            self.bookmark_clock = None;
        })
    }

    pub fn links(&self) -> Result<crate::links::State, String> {
        let Some(data) = &self.state.linked else {
            return Ok(crate::links::State::default());
        };
        let state: crate::links::State = serde_json::from_value(data.clone())
            .map_err(|_| "Cannot load Linked Work. The original data was preserved.")?;
        state.validate()?;
        Ok(state)
    }
    pub fn set_links(&mut self, links: crate::links::State) -> Result<(), String> {
        links.validate()?;
        let mut next = self.state.clone();
        next.linked = Some(serde_json::to_value(links).map_err(|_| INVALID)?);
        self.persist(next)
    }
    pub fn tracked_parents(&self, id: usize) -> Option<&crate::tracking::ParentSet> {
        self.state.tracking(id)
    }
    pub fn direct_members(&self, id: usize) -> Result<Vec<Checkout>, String> {
        self.state.registered(id)
    }
    pub fn track(
        &mut self,
        expected: u64,
        id: usize,
        parents: Option<crate::tracking::ParentSet>,
    ) -> Result<(), String> {
        self.change(expected, |s| s.track(id, parents))
    }

    pub fn jump(&mut self, jump: crate::links::Jump) -> Result<(), String> {
        // Save the destination and exact reading row together. A failed save
        // must not silently move the user's pin, prior tabs or selection.
        let pin = self.snapshot().target.ok_or(STALE)?;
        self.change(self.state.revision, |next| {
            next.apply(Action::Open { repo: jump.repo })?;
            if next.snapshot().target != Some(pin) {
                return Err(STALE.into());
            }
            next.remember(jump.repo, jump.reading)
        })
    }

    pub fn columns(
        &mut self,
        layout: Option<ColumnLayout>,
    ) -> Result<Option<ColumnLayout>, String> {
        let mut next = self.state.clone();
        next.columns = layout;
        self.persist(next)?;
        Ok(self.state.columns.clone())
    }

    pub fn draft(
        &mut self,
        observed: Option<&crate::reader::Repository>,
        request: DraftRequest,
    ) -> Result<DraftView, String> {
        let edit = !matches!(request, DraftRequest::Open {});
        let mut next = self.state.clone();
        let view = next.draft(observed, request)?;
        if edit {
            self.persist(next)?;
        }
        Ok(view)
    }

    pub fn entry(&self, id: usize) -> Option<&Checkout> {
        self.state.entry(id)
    }

    pub fn root(&self, id: usize) -> Option<(&Path, &str)> {
        self.state.root(id)
    }

    // Resolve the proposed destination for a fresh native check. No disk
    // writes or changes to the live cursor occur until apply succeeds.
    pub fn preview(&self, action: &Action) -> Result<Snapshot, String> {
        let mut next = self.state.clone();
        next.apply(action.clone())?;
        next.validate()?;
        Ok(next.snapshot())
    }

    pub fn apply(&mut self, expected_revision: u64, action: Action) -> Result<(), String> {
        self.change(expected_revision, |next| next.apply(action))
    }

    // An eligibility hint for the review dialog, never an approval. The
    // worker must still verify the exact selected proposal before register.
    pub fn can_refresh(
        &self,
        id: usize,
        candidate: &Checkout,
        root: Option<(&Path, &str)>,
    ) -> bool {
        self.state.can_refresh(id, candidate, root)
    }

    pub fn register(
        &mut self,
        expected_revision: u64,
        entries: Vec<Checkout>,
    ) -> Result<Vec<usize>, String> {
        self.change(expected_revision, |next| next.register(entries, None))
    }

    pub fn register_scoped(
        &mut self,
        expected_revision: u64,
        entries: Vec<Checkout>,
        root: PathBuf,
        root_id: String,
    ) -> Result<Vec<usize>, String> {
        self.change(expected_revision, |next| {
            next.register(entries, Some((root, root_id)))
        })
    }

    // The host binds this hint to a row in the primary window. Recording a
    // scroll must not invalidate a simultaneous tab or space edit.
    pub fn remember(&mut self, id: usize, reading: Reading) -> Result<(), String> {
        let mut next = self.state.clone();
        next.remember(id, reading)?;
        self.persist(next)
    }

    fn change<T>(
        &mut self,
        expected: u64,
        edit: impl FnOnce(&mut State) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.state.revision != expected {
            return Err(STALE.into());
        }
        let mut next = self.state.clone();
        let result = edit(&mut next)?;
        next.revision += 1;
        self.persist(next)?;
        Ok(result)
    }

    fn persist(&mut self, next: State) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        self.store.verify_copy(&next)?;
        next.validate()?;
        self.store
            .save(serde_json::to_vec(&next).map_err(|_| INVALID)?)?;
        self.state = next;
        Ok(())
    }
}
