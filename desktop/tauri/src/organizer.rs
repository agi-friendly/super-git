//! The primary window arranges a local catalog. A saved row authorizes
//! neither a different checkout at the same path nor any Git mutation.
#[cfg(windows)]
pub(crate) mod direct_review;
#[cfg(windows)]
mod finder;
#[cfg(target_os = "macos")]
mod main_only;
#[cfg(feature = "primary-logs")]
pub(crate) mod primary;
#[cfg(target_os = "macos")]
mod primary_common;
mod proposal;
use crate::{
    reader::{Checkout, Repository},
    session::View,
    worker::{self, Source},
    workspace::{Action, CheckedHead, Snapshot, Workspace},
};
use proposal::{Proposal, Review};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
};

const STALE: &str = "The workspace or review changed. Try again.";
const BUSY: &str = "Wait for the current review to finish or cancel it.";
const UNAVAILABLE:&str="Cannot verify this saved checkout. Restore its original location and settings or review it again.";
const INVALID: &str = "Cannot open the local workspace profile.";

pub(crate) fn branch_profile(profile: &Path) -> bool {
    profile
        .ancestors()
        .nth(2)
        .is_some_and(|base| base.ends_with("branch-manager/organizer/v1"))
}

pub struct Organizer {
    state: Mutex<State>,
    // Native stdin is a private single picker conversation. Do not leave an
    // unread reply for a subsequent user choice after cancellation.
    picker: Mutex<()>,
    examples: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    main_mode: Option<main_only::Mode>,
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    pub(crate) writer_profile: Option<PathBuf>,
}

struct State {
    model: Workspace,
    pending: Option<Proposal>,
    #[cfg(feature = "primary-logs")]
    primary: Option<primary::Pending>,
    #[cfg(target_os = "macos")]
    direct: Option<Box<main_only::Session>>,
    #[cfg(windows)]
    finder: Option<Box<finder::Session>>,
    active: Option<Arc<AtomicBool>>,
    draft: Option<Arc<AtomicBool>>,
    generation: u64,
    checks: HashMap<usize, Result<Check, String>>,
}

struct Check {
    label: String,
    head: Option<CheckedHead>,
}

impl Check {
    // Registration confirms a location and branch label only. A same-slot
    // reapproval must not inherit a tip from the previous grant.
    fn registered(label: String) -> Self {
        Self { label, head: None }
    }

    fn catalog(expected: &Repository, rows: &[Repository]) -> Result<Self, String> {
        let [repo] = rows else {
            return Err(UNAVAILABLE.into());
        };
        if repo.id != expected.id || repo.identity != expected.identity || !repo.available {
            return Err(UNAVAILABLE.into());
        }
        let head = if crate::STANDARD_ORGANIZER {
            // Use only the standard Organizer's existing metadata observation.
            // Neither a detached label nor a reading position proves a HEAD.
            if repo.name != expected.name
                || repo.reason.is_some()
                || (repo.head.is_none() && repo.branch.is_none())
                || repo.head.as_deref().is_some_and(|sha| {
                    !matches!(sha.len(), 40 | 64)
                        || !sha.bytes().any(|b| b != b'0')
                        || !sha
                            .bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                })
                || repo.branch.as_deref().is_some_and(|name| {
                    name.is_empty() || name.len() > 4096 || name.chars().any(char::is_control)
                })
            {
                return Err(UNAVAILABLE.into());
            }
            Some(CheckedHead {
                sha: repo.head.clone(),
                branch: repo.branch.clone(),
            })
        } else {
            None
        };
        let label = repo.branch.clone().unwrap_or_else(|| {
            format!(
                "Detached · {}",
                repo.head
                    .as_deref()
                    .and_then(|s| s.get(..10))
                    .unwrap_or("unknown")
            )
        });
        Ok(Self { label, head })
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    #[cfg(target_os = "macos")]
    MainOnly {
        action: main_only::Action,
    },
    #[cfg(feature = "primary-logs")]
    Primary {
        action: primary::Action,
    },
    Layout {
        action: Action,
    },
    Pick {
        scan: bool,
    },
    Rescan {
        root: usize,
    },
    More {
        token: String,
    },
    Register {
        token: String,
        ids: Vec<usize>,
    },
    Verify {},
    #[cfg(windows)]
    Find {},
    #[cfg(windows)]
    FindMore {
        token: String,
    },
    #[cfg(windows)]
    ReviewDirect {
        token: String,
        id: usize,
    },
}
#[derive(Serialize)]
pub struct Response {
    workspace: Snapshot,
    proposal: Option<Review>,
    #[cfg(feature = "primary-logs")]
    primary: Option<primary::Display>,
    #[cfg(target_os = "macos")]
    #[serde(skip_serializing_if = "Option::is_none")]
    direct: Option<main_only::Display>,
    #[cfg(windows)]
    finder: Option<direct_review::FinderReview>,
}
pub struct ReadGrant {
    pub source: Source,
    pub repo: Repository,
    pub display: String,
}

fn display_id(id: usize) -> String {
    format!("checkout-{id}")
}

impl State {
    fn discard_heads(&mut self) {
        // An unavailable check still fences bookmark use. Expiring the
        // displayed observation must never turn that failure into success.
        for check in self.checks.values_mut().flatten() {
            check.head = None;
        }
    }

    fn snapshot(&self) -> Snapshot {
        let mut snap = self.model.snapshot();
        for entry in &mut snap.entries {
            match self.checks.get(&entry.id) {
                None => {
                    entry.available = true;
                    entry.reason = Some("Saved · verified when opened".into());
                }
                Some(Ok(check)) => {
                    entry.available = true;
                    entry.reason = None;
                    entry.branch.clone_from(&check.label);
                    entry.checked_head.clone_from(&check.head);
                }
                Some(Err(_)) => {
                    entry.available = false;
                    entry.reason = Some("Unavailable · retry verification".into());
                }
            }
        }
        snap
    }

    fn response(&self, #[cfg(windows)] owner: &str) -> Result<Response, String> {
        Ok(Response {
            workspace: self.snapshot(),
            proposal: self.pending.as_ref().map(|p| p.review(&self.model)),
            #[cfg(feature = "primary-logs")]
            primary: None,
            #[cfg(target_os = "macos")]
            direct: None,
            #[cfg(windows)]
            finder: self.finder.as_ref().map(|f| f.review(owner)).transpose()?,
        })
    }
}

impl Organizer {
    #[cfg(any(not(feature = "organizer-changes"), target_os = "macos", test))]
    pub fn open(dir: &Path, practice: bool, check: bool) -> Result<Self, String> {
        let base = dir.parent().ok_or(INVALID)?;
        let name = base.file_name().and_then(|s| s.to_str()).ok_or(INVALID)?;
        // A synthetic catalog is not interchangeable with the ordinary
        // Manager profile even when both use the same layout schema.
        if !crate::PRIMARY_LOGS
            && base.parent().is_some_and(|p| {
                p.ends_with("primary-logs/organizer/v1")
                    || p.ends_with("primary-quarantine/organizer/v1")
                    || p.ends_with("primary-refs/organizer/v1")
                    || p.ends_with("primary-refs-large/organizer/v1")
            })
        {
            return Err(INVALID.into());
        }
        if !crate::BRANCH_TRIAL && branch_profile(dir) {
            return Err(INVALID.into());
        }
        if base
            .parent()
            .is_some_and(|p| p.ends_with("fetch-lab/organizer/v1"))
            && !cfg!(all(target_os = "macos", feature = "fetch-practice"))
        {
            return Err(INVALID.into());
        }
        let is_writer = base
            .parent()
            .is_some_and(|p| p.ends_with("writer-lab/organizer/v1"));
        if is_writer
            && (!cfg!(all(target_os = "macos", feature = "workspace-write-lab")) || practice)
        {
            return Err(INVALID.into());
        }
        #[cfg(target_os = "macos")]
        let main_mode = main_only::Mode::for_profile(dir, practice, check)?;
        let allowed = match (practice, check) {
            #[cfg(target_os = "macos")]
            (false, true) if matches!(main_mode, Some(main_only::Mode::Check(_))) => "main-check",
            (true, true) => "practice-check",
            (true, false) => "practice-v1",
            (false, false) => "local",
            (false, true) if cfg!(target_os = "macos") => "workspace-check",
            _ => return Err(INVALID.into()),
        };
        let profile = dir.file_name() == Some("profile".as_ref());
        // Only a generated Writer pair may have a second profile. Its
        // launch and both directory bindings are checked before opening.
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        let profile = if is_writer {
            crate::writer::paired_profile(dir, check)? || profile
        } else {
            profile
        };
        if !profile
            || !base.parent().is_some_and(|p| p.ends_with("organizer/v1"))
            || !(name == allowed || name.starts_with(&format!("{allowed}-")))
        {
            return Err(INVALID.into());
        }
        #[cfg(target_os = "macos")]
        if !practice && !matches!(main_mode, Some(main_only::Mode::Check(_))) {
            let fixture =
                std::env::var_os("SG_CHANGES_MODE").as_deref() == Some("fixture".as_ref());
            if fixture != check
                || check
                    && (std::env::var_os("SG_CHANGES_HOME").as_deref()
                        != Some(base.join("home").as_os_str())
                        || std::env::var_os("SG_CHANGES_XDG").as_deref()
                            != Some(base.join("xdg").as_os_str())
                        || !matches!(std::fs::symlink_metadata(dir.join("workspace.json")),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound))
            {
                return Err(INVALID.into());
            }
        }
        let model = Workspace::open(dir).map_err(|e| format!("{INVALID} {e}"))?;
        #[cfg(target_os = "macos")]
        if let Some(main_only::Mode::Check(path)) = &main_mode {
            model.verify_main_check(path)?;
        }
        let examples = practice.then(|| base.join("repos"));
        let result = Self::from_model(
            model,
            examples,
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            is_writer.then(|| dir.to_owned()),
        )?;
        #[cfg(target_os = "macos")]
        let result = Self {
            main_mode,
            ..result
        };
        Ok(result)
    }

    #[cfg(feature = "organizer-changes")]
    pub(crate) fn sealed(root: &Path, entries: [Checkout; 2]) -> Result<(Self, bool), String> {
        let dir = root.parent().ok_or(INVALID)?.join("profile");
        let (model, restart) = Workspace::sealed(&dir, entries)?;
        Ok((Self::from_model(model, Some(root.to_owned()))?, restart))
    }

    fn from_model(
        model: Workspace,
        examples: Option<PathBuf>,
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))] writer_profile: Option<
            PathBuf,
        >,
    ) -> Result<Self, String> {
        let result = Self {
            #[cfg(target_os = "macos")]
            main_mode: None,
            picker: Mutex::new(()),
            examples,
            #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
            writer_profile,
            state: Mutex::new(State {
                model,
                pending: None,
                #[cfg(feature = "primary-logs")]
                primary: None,
                #[cfg(target_os = "macos")]
                direct: None,
                #[cfg(windows)]
                finder: None,
                active: None,
                draft: None,
                generation: 0,
                checks: HashMap::new(),
            }),
        };
        {
            let state = result.lock()?;
            let snapshot = state.model.snapshot();
            for row in snapshot.entries {
                result.allow_checkout(state.model.entry(row.id).ok_or(INVALID)?)?;
            }
            for root in snapshot.roots {
                result.allow_path(Path::new(&root.path))?;
            }
        }
        Ok(result)
    }

    #[cfg(all(target_os = "macos", feature = "fetch-practice"))]
    pub(crate) fn fetch_fixture(
        dir: &Path,
        root: &Path,
        entries: Vec<Checkout>,
    ) -> Result<Self, String> {
        let mut manager = Self::open(dir, false, false)?;
        // Constrain every later viewer grant, including a second window.
        manager.examples = Some(root.to_owned());
        let mut state = manager.lock()?;
        if !state.model.snapshot().entries.is_empty() || entries.len() != 4 {
            return Err(INVALID.into());
        }
        for entry in &entries {
            manager.allow_checkout(entry)?;
        }
        let ids = state.model.register(0, entries)?;
        for id in ids {
            let revision = state.model.snapshot().revision;
            state.model.apply(revision, Action::Open { repo: id })?;
        }
        state.model.verify_current()?;
        drop(state);
        Ok(manager)
    }

    pub fn practice(&self) -> bool {
        self.examples.is_some()
    }

    #[cfg(target_os = "macos")]
    pub fn with_patch_picker<T>(
        &self,
        choose: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let _picker = self.picker.try_lock().map_err(|_| BUSY)?;
        choose()
    }
    fn lock(&self) -> Result<MutexGuard<'_, State>, String> {
        self.state.lock().map_err(|_| STALE.into())
    }

    fn family_root(&self) -> Option<PathBuf> {
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        if let Some(dir) = &self.writer_profile {
            return Some(dir.parent()?.join("repos"));
        }
        self.examples.clone()
    }

    fn allow_path(&self, path: &Path) -> Result<(), String> {
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        if self.writer_profile.is_some() && !path.starts_with(self.family_root().ok_or(INVALID)?) {
            return Err(INVALID.into());
        }
        if let Some(root) = &self.examples {
            if !path.starts_with(root) {
                #[cfg(windows)]
                {
                    let mut exact = std::ffi::OsString::from(r"\\?\");
                    exact.push(root);
                    if path.starts_with(PathBuf::from(exact)) {
                        return Ok(());
                    }
                }
                return Err(INVALID.into());
            }
        }
        Ok(())
    }

    fn allow_checkout(&self, c: &Checkout) -> Result<(), String> {
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        if let Some(dir) = &self.writer_profile {
            crate::writer::validate_location(dir, c)?;
        }
        self.allow_path(&c.path)?;
        self.allow_path(&c.git_dir)?;
        if let Some(scope) = &c.scope {
            self.allow_path(&scope.root)?;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        Ok(self.lock()?.snapshot())
    }

    pub fn tabs(s: &Snapshot) -> Vec<Repository> {
        s.tabs
            .iter()
            .filter_map(|id| s.entries.iter().find(|e| e.id == *id))
            .map(|row| Repository {
                id: row.id,
                name: row.alias.as_ref().unwrap_or(&row.name).clone(),
                branch: Some(row.branch.clone()),
                head: None,
                identity: display_id(row.id),
                available: true,
                reason: None,
            })
            .collect()
    }

    pub fn grant(&self, id: usize) -> Result<ReadGrant, String> {
        let state = self.lock()?;
        let entry = state.model.entry(id).ok_or(STALE)?;
        self.allow_checkout(entry)?;
        Ok(ReadGrant {
            source: Source::Member {
                id,
                checkout: Box::new(entry.clone()),
                boundary: self.family_root(),
            },
            repo: Repository {
                id,
                name: entry.name.clone(),
                branch: Some(entry.branch.clone()),
                head: None,
                identity: entry.identity.clone(),
                available: true,
                reason: None,
            },
            display: display_id(id),
        })
    }

    // Recheck the sealed example before using Practice-only operations.
    // Read-only inspection of a real work target uses a different grant.
    pub fn verify_sample(&self) -> Result<(), String> {
        if crate::ISOLATED_LAB {
            return Err(UNAVAILABLE.into());
        }
        if self.examples.is_none() {
            return Err(UNAVAILABLE.into());
        }
        let _broker = self.picker.try_lock().map_err(|_| BUSY)?;
        proposal::verify_sample()
    }

    pub fn sample(&self) -> Result<ReadGrant, String> {
        let root = self.examples.as_ref().ok_or(UNAVAILABLE)?;
        let id = self.snapshot()?.target.ok_or(UNAVAILABLE)?;
        let grant = self.grant(id)?;
        let Source::Member { checkout, .. } = &grant.source else {
            return Err(UNAVAILABLE.into());
        };
        if !checkout.main || checkout.path.as_os_str() != root.join("Map 1k").as_os_str() {
            return Err(UNAVAILABLE.into());
        }
        Ok(grant)
    }

    // A work pin can outlive its tab. The layout revision also catches a
    // round trip through another pin while a slow comparison is in flight.
    pub fn changes_target(&self) -> Result<(u64, ReadGrant), String> {
        let layout = self.snapshot()?;
        let id = layout.target.ok_or(UNAVAILABLE)?;
        let grant = if self.practice() {
            self.sample()?
        } else {
            self.grant(id)?
        };
        if id != grant.repo.id || self.snapshot()?.revision != layout.revision {
            return Err(STALE.into());
        }
        Ok((layout.revision, grant))
    }

    pub fn save_columns(
        &self,
        view: &View,
        key: &str,
        layout: Option<crate::workspace::ColumnLayout>,
    ) -> Result<Option<crate::workspace::ColumnLayout>, String> {
        let mut state = self.lock()?;
        view.authorize(key)?;
        state.model.columns(layout)
    }

    pub fn draft(
        &self,
        view: &View,
        key: &str,
        request: crate::workspace::DraftRequest,
    ) -> Result<crate::workspace::DraftView, String> {
        // A draft is owned by its verified pin even when the tab is closed.
        // Never persist a placeholder HEAD from the display catalog.
        let layout = self.snapshot()?;
        let id = layout.target.ok_or("Pin a work target to edit a draft.")?;
        let grant = self.grant(id)?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut state = self.lock()?;
            view.authorize(key)?;
            if state.draft.is_some() || state.model.snapshot().revision != layout.revision {
                return Err(BUSY.into());
            }
            state.draft = Some(cancel.clone());
        }
        let observation = worker::catalog(&grant.source, &cancel);
        let mut state = self.lock()?;
        if state
            .draft
            .as_ref()
            .is_none_or(|job| !Arc::ptr_eq(job, &cancel))
        {
            return Err(STALE.into());
        }
        state.draft = None;
        view.authorize(key)?;
        let current = state.model.snapshot();
        if current.revision != layout.revision
            || current.target != Some(id)
            || cancel.load(Ordering::Acquire)
            || state
                .model
                .entry(id)
                .is_none_or(|checkout| checkout.identity != grant.repo.identity)
        {
            return Err(STALE.into());
        }
        #[cfg(feature = "organizer-changes")]
        if observation.is_err() {
            return Err(UNAVAILABLE.into());
        }
        let observed = match &observation {
            Ok(rows) => {
                let [repo] = rows.as_slice() else {
                    return Err(STALE.into());
                };
                Some(repo)
            }
            Err(_) => None,
        };
        state.model.draft(observed, request)
    }

    // Critical sections here are restricted to profile reads/publication.
    // In particular, never call a Git worker or picker from inside them.
    // A jump must return the same availability overlay as ordinary
    // navigation. The durable model deliberately contains no verified flags.
    pub fn publish_link<T>(
        &self,
        revision: u64,
        publish: impl FnOnce(&mut Workspace) -> Result<(T, bool), String>,
    ) -> Result<(T, Option<Snapshot>), String> {
        let mut state = self.lock()?;
        if state.model.snapshot().revision != revision {
            return Err(STALE.into());
        }
        let (reply, jumped) = publish(&mut state.model)?;
        if jumped {
            // A repaired destination may be readable again. Do not keep the
            // previous failed check or discard unrelated availability flags.
            if let Some(id) = state.model.snapshot().viewing {
                state.checks.remove(&id);
            }
        }
        Ok((reply, jumped.then(|| state.snapshot())))
    }

    pub fn change_tracking(
        &self,
        revision: u64,
        apply: impl FnOnce(&mut Workspace) -> Result<(), String>,
    ) -> Result<Snapshot, String> {
        let mut state = self.lock()?;
        if state.model.snapshot().revision != revision || state.active.is_some() {
            return Err(STALE.into());
        }
        apply(&mut state.model)?;
        state.discard_heads();
        Ok(state.snapshot())
    }

    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    pub(crate) fn with_write_pin<T>(
        &self,
        f: impl FnOnce(&mut Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.writer_profile.is_none() {
            return Err(BUSY.into());
        }
        self.with_review_pin(f)
    }

    // Reading the same pin and saved message never confers the lab's
    // separate launch, journal or native confirmation authority.
    #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
    pub(crate) fn with_review_pin<T>(
        &self,
        f: impl FnOnce(&mut Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.lock()?;
        if self.examples.is_some()
            || state.draft.is_some()
            || state.pending.is_some()
            || state.active.is_some()
        {
            return Err(BUSY.into());
        }
        state.model.verify_current()?;
        f(&mut state.model)
    }

    // A saved message and a Changes row may outlive both the previous
    // panel and the checkout verification that produced them.
    pub(crate) fn with_content_pin<T>(
        &self,
        revision: u64,
        pin: &ReadGrant,
        inspect: impl FnOnce(&mut Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.lock()?;
        let Source::Member {
            id,
            checkout,
            boundary: None,
        } = &pin.source
        else {
            return Err(STALE.into());
        };
        let layout = state.model.snapshot();
        if !crate::STANDARD_ORGANIZER
            || self.practice()
            || state.draft.is_some()
            || state.active.is_some()
            || state.pending.is_some()
            || layout.revision != revision
            || layout.target != Some(*id)
            || pin.repo.id != *id
            || matches!(state.checks.get(id), Some(Err(_)))
            || state.model.entry(*id) != Some(checkout.as_ref())
            || pin.repo.identity != checkout.identity
        {
            return Err(STALE.into());
        }
        inspect(&mut state.model)
    }

    // A passive verification can mark a slot unavailable without
    // revising the tab layout. Fence both observations at publication.
    pub fn with_bookmark_row<T>(
        &self,
        revision: u64,
        repo: usize,
        draft_target: Option<usize>,
        check: impl FnOnce(&mut Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.lock()?;
        let snapshot = state.model.snapshot();
        if snapshot.revision != revision
            || snapshot.viewing != Some(repo)
            || !snapshot.tabs.contains(&repo)
            || matches!(state.checks.get(&repo), Some(Err(_)))
            || draft_target.is_some_and(|target| {
                state.draft.is_some()
                    || snapshot.target != Some(target)
                    || matches!(state.checks.get(&target), Some(Err(_)))
            })
        {
            return Err(STALE.into());
        }
        check(&mut state.model)
    }

    pub fn with_layout<T>(
        &self,
        revision: u64,
        f: impl FnOnce(&mut Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.lock()?;
        if state.model.snapshot().revision != revision {
            return Err(STALE.into());
        }
        f(&mut state.model)
    }
    pub fn remember(
        &self,
        view: &View,
        key: &str,
        ticket: &str,
        row: usize,
        first: usize,
        pixel: f64,
    ) -> Result<crate::workspace::Reading, String> {
        // Serialize grant resolution with jump publication so that a late
        // scroll event cannot overwrite a newer linked reading position.
        let mut state = self.lock()?;
        let (id, reading) = view.reading(key, ticket, row, first, pixel)?;
        state.model.remember(id, reading.clone())?;
        Ok(reading)
    }

    pub fn reset(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if let Some(job) = state.active.take() {
            job.store(true, Ordering::Release);
        }
        state.pending = None;
        #[cfg(target_os = "macos")]
        {
            state.direct = None;
        }
        #[cfg(feature = "primary-logs")]
        {
            state.primary = None;
        }
        #[cfg(windows)]
        {
            state.finder = None;
        }
        if let Some(job) = state.draft.take() {
            job.store(true, Ordering::Release);
        }
        state.generation = 0;
        state.discard_heads();
        Ok(())
    }

    pub fn cancel(&self, view: &View, key: &str, generation: u64) -> Result<(), String> {
        let mut state = self.lock()?;
        view.authorize(key)?;
        // Dismiss may arrive before open reaches the blocking pool.
        if generation >= state.generation {
            if let Some(job) = state.active.take() {
                job.store(true, Ordering::Release);
            }
            state.pending = None;
            #[cfg(target_os = "macos")]
            {
                state.direct = None;
            }
            #[cfg(feature = "primary-logs")]
            {
                state.primary = None;
            }
            #[cfg(windows)]
            {
                state.finder = None;
            }
            state.generation = generation;
        }
        Ok(())
    }

    pub fn current(&self, id: usize, identity: &str, primary: bool) -> Result<(), String> {
        let state = self.lock()?;
        let s = state.model.snapshot();
        if (primary && s.viewing != Some(id))
            || !s.tabs.contains(&id)
            || state.model.entry(id).is_none_or(|c| c.identity != identity)
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    pub fn handle(
        &self,
        view: &View,
        key: &str,
        revision: u64,
        generation: u64,
        request: Request,
        #[cfg(any(windows, target_os = "macos"))] window: Option<&tauri::WebviewWindow>,
    ) -> Result<Response, String> {
        #[cfg(windows)]
        let finder;
        #[cfg(target_os = "macos")]
        let direct;
        let cancel = Arc::new(AtomicBool::new(false));
        let mut pending = {
            let mut state = self.lock()?;
            view.authorize(key)?;
            // A hidden control is not a permission check. Reject Finder
            // requests before touching an ordinary direct-folder proposal.
            #[cfg(windows)]
            if !self.practice()
                && matches!(
                    request,
                    Request::Find {} | Request::FindMore { .. } | Request::ReviewDirect { .. }
                )
            {
                return Err(finder::PRACTICE_ONLY.into());
            }
            // Reject a hidden-only action before it can cancel a live
            // choice, consume a pending family or move the generation.
            #[cfg(target_os = "macos")]
            if matches!(
                request,
                Request::MainOnly {
                    action: main_only::Action::ReadOnce {}
                }
            ) && (!self.direct_check() || revision != 0 || state.model.snapshot().revision != 0)
            {
                return Err(INVALID.into());
            }
            if generation <= state.generation {
                return Err(STALE.into());
            }
            state.generation = generation;
            // Transfer the ticket exactly once under the generation lock.
            // Any other action, stale profile or conflicting request retires it.
            #[cfg(target_os = "macos")]
            {
                direct = state.direct.take();
            }
            if let Some(previous) = &state.active {
                // A newer request invalidates the job even if the caller
                // must wait for the old native picker or worker to finish.
                previous.store(true, Ordering::Release);
                #[cfg(feature = "primary-logs")]
                {
                    // The superseded request might still be waiting to take
                    // the current index. Never leave its ticket replayable.
                    state.primary = None;
                }
                return Err(BUSY.into());
            }
            #[cfg(windows)]
            {
                finder = state.finder.take();
            }
            if state.model.snapshot().revision != revision {
                #[cfg(feature = "primary-logs")]
                {
                    state.primary = None;
                }
                return Err(STALE.into());
            }
            state.active = Some(cancel.clone());
            state.pending.take()
        };
        // No blocking picker, Git process or filesystem walk holds the catalog lock.
        #[cfg(target_os = "macos")]
        let outcome = match &request {
            Request::MainOnly { action } => {
                self.prepare_direct(action, direct, &cancel, key, revision, window)
            }
            _ if self.direct_check() => Err(INVALID.into()),
            _ => self.prepare(
                &request,
                &mut pending,
                &cancel,
                #[cfg(feature = "primary-logs")]
                key,
            ),
        };
        #[cfg(not(target_os = "macos"))]
        let outcome = self.prepare(
            &request,
            &mut pending,
            &cancel,
            #[cfg(feature = "primary-logs")]
            key,
            #[cfg(windows)]
            finder::Job {
                window,
                view,
                key,
                revision,
                generation,
                prior: finder,
            },
        );
        let mut state = self.lock()?;
        if !state
            .active
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(a, &cancel))
        {
            return Err(STALE.into());
        }
        state.active = None;
        view.authorize(key)?;
        let prepared = outcome?;
        if cancel.load(Ordering::Acquire)
            || state.generation != generation
            || state.model.snapshot().revision != revision
        {
            return Err(STALE.into());
        }
        match prepared {
            #[cfg(target_os = "macos")]
            Prepared::Direct(read) => return main_only::publish(&mut state, key, *read),
            #[cfg(windows)]
            Prepared::Dismissed => (),
            #[cfg(windows)]
            Prepared::Finder(found) => state.finder = Some(found),
            #[cfg(windows)]
            Prepared::Confirmed(proposal, deadline) => {
                if std::time::Instant::now() >= deadline {
                    return Err(STALE.into());
                }
                state.pending = Some(*proposal);
            }
            #[cfg(feature = "primary-logs")]
            Prepared::Primary(read) => return primary::publish(&mut state, key, *read),
            Prepared::Review => state.pending = pending,
            Prepared::FailedCheck(id, reason) => {
                if let Some(Ok(check)) = state.checks.get_mut(&id) {
                    check.head = None;
                }
                return Err(reason);
            }
            Prepared::Layout(action, checked) => {
                let before = state.model.snapshot();
                state.model.apply(revision, action)?;
                if let Some((id, check)) = checked {
                    state.checks.insert(id, Ok(check));
                }
                let after = state.model.snapshot();
                if before.target != after.target {
                    view.unpin();
                }
                if before.viewing != after.viewing {
                    view.invalidate();
                }
            }
            Prepared::Verified(checks) => state.checks = checks,
            Prepared::Register(entries) => {
                let proposal = pending.ok_or(STALE)?;
                let keep = proposal.has_queue(&state.model);
                let branches = entries.iter().map(|e| e.branch.clone()).collect::<Vec<_>>();
                let ids = match &proposal.root {
                    Some((root, root_id)) => state.model.register_scoped(
                        revision,
                        entries,
                        root.clone(),
                        root_id.clone(),
                    )?,
                    None => state.model.register(revision, entries)?,
                };
                if state
                    .model
                    .snapshot()
                    .viewing
                    .is_some_and(|id| ids.contains(&id))
                {
                    view.invalidate();
                }
                for (id, label) in ids.into_iter().zip(branches) {
                    state.checks.insert(id, Ok(Check::registered(label)));
                }
                if keep && proposal.has_remaining(&state.model) {
                    state.pending = Some(proposal);
                }
            }
        }
        state.response(
            #[cfg(windows)]
            key,
        )
    }

    fn check(&self, id: usize, cancel: &AtomicBool) -> Result<Check, String> {
        let grant = self.grant(id)?;
        let found = worker::catalog(&grant.source, cancel)?;
        Check::catalog(&grant.repo, &found)
    }

    fn prepare(
        &self,
        request: &Request,
        pending: &mut Option<Proposal>,
        cancel: &AtomicBool,
        #[cfg(feature = "primary-logs")] owner: &str,
        #[cfg(windows)] finder: finder::Job<'_>,
    ) -> Result<Prepared, String> {
        #[cfg(all(target_os = "macos", feature = "workspace-write-lab"))]
        if self.writer_profile.is_some()
            && matches!(
                request,
                Request::Pick { scan: true } | Request::Rescan { .. } | Request::More { .. }
            )
        {
            return Err(INVALID.into());
        }
        match request {
            #[cfg(target_os = "macos")]
            Request::MainOnly { .. } => return Err(INVALID.into()),
            #[cfg(feature = "primary-logs")]
            Request::Primary { action } => return self.prepare_primary(action, cancel, owner),
            #[cfg(windows)]
            Request::Find {} | Request::FindMore { .. } | Request::ReviewDirect { .. } => {
                return finder.prepare(self, request, cancel);
            }
            Request::Layout { action } => {
                let (before, after) = {
                    let state = self.lock()?;
                    (state.model.snapshot(), state.model.preview(action)?)
                };
                let id = match action {
                    Action::Pin { repo } | Action::Open { repo } | Action::Select { repo } => {
                        Some(*repo)
                    }
                    _ if before.viewing != after.viewing => after.viewing,
                    _ => None,
                };
                let checked = if let Some(id) = id {
                    match self.check(id, cancel) {
                        Ok(check) => Some((id, check)),
                        Err(reason) => return Ok(Prepared::FailedCheck(id, reason)),
                    }
                } else {
                    None
                };
                return Ok(Prepared::Layout(action.clone(), checked));
            }
            Request::Pick { scan } => {
                if *scan && !cfg!(target_os = "macos") {
                    return Err(
                        "Folder discovery is unavailable. Choose a checkout directly.".into(),
                    );
                }
                let path = {
                    let _picker = self.picker.try_lock().map_err(|_| BUSY)?;
                    proposal::choose(*scan)?
                };
                *pending = if let Some(path) = path {
                    self.allow_path(&path)?;
                    if *scan {
                        Some(Proposal::scan(worker::scan(path, None, None, cancel)?)?)
                    } else {
                        let result = worker::family(path.clone(), self.family_root(), cancel);
                        #[cfg(target_os = "macos")]
                        let result = result.map_err(|reason| self.add_folder_notice(reason));
                        let entries = result?;
                        for entry in &entries {
                            self.allow_checkout(entry)?;
                        }
                        Some(Proposal::family(&path, entries))
                    }
                } else {
                    None
                };
            }
            Request::Rescan { root } => {
                let (path, expected) = {
                    let state = self.lock()?;
                    let (dir, identity) = state.model.root(*root).ok_or(STALE)?;
                    (dir.to_owned(), identity.to_owned())
                };
                self.allow_path(&path)?;
                *pending = Some(Proposal::scan(worker::scan(
                    path,
                    None,
                    Some(expected),
                    cancel,
                )?)?);
            }
            Request::More { token } => {
                let review = pending.as_mut().ok_or(STALE)?;
                review.check(token)?;
                let (root, _) = review.root.as_ref().ok_or(STALE)?;
                self.allow_path(root)?;
                let batch = worker::scan(
                    root.clone(),
                    Some(review.next.take().ok_or(STALE)?),
                    None,
                    cancel,
                )?;
                review.append(batch)?;
            }
            Request::Register { token, ids } => {
                let review = pending.as_ref().ok_or(STALE)?;
                review.check(token)?;
                let selected = review.selected(ids, &self.lock()?.model)?;
                for entry in &selected {
                    self.allow_checkout(entry)?;
                }
                worker::verify(
                    review.root.as_ref(),
                    &selected,
                    self.family_root().as_deref(),
                    cancel,
                )?;
                return Ok(Prepared::Register(selected));
            }
            Request::Verify {} => {
                let mut checks = HashMap::new();
                for row in self.snapshot()?.entries {
                    if cancel.load(Ordering::Acquire) {
                        return Err(STALE.into());
                    }
                    checks.insert(row.id, self.check(row.id, cancel));
                }
                return Ok(Prepared::Verified(checks));
            }
        }
        Ok(Prepared::Review)
    }
}

enum Prepared {
    #[cfg(target_os = "macos")]
    Direct(Box<main_only::PreparedRead>),
    #[cfg(feature = "primary-logs")]
    Primary(Box<primary::PreparedRead>),
    #[cfg(windows)]
    Dismissed,
    #[cfg(windows)]
    Finder(Box<finder::Session>),
    #[cfg(windows)]
    Confirmed(Box<Proposal>, std::time::Instant),
    Review,
    FailedCheck(usize, String),
    Layout(Action, Option<(usize, Check)>),
    Register(Vec<Checkout>),
    Verified(HashMap<usize, Result<Check, String>>),
}

#[cfg(test)]
mod heads;

#[cfg(test)]
mod tests {
    use super::*;
    fn directory(dir: &Path, mode: &str) -> PathBuf {
        let path = dir.join("organizer").join("v1").join(mode);
        std::fs::create_dir_all(&path).unwrap();
        path.join("profile")
    }

    #[test]
    fn profile_modes_and_preemptive_cancel() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let profile = directory(&dir, "practice-v1");
        assert!(Organizer::open(&profile, true, true).is_err());
        assert!(Organizer::open(&profile, false, false).is_err());
        assert!(!profile.exists());
        let org = Organizer::open(&profile, true, false).unwrap();
        let view = View::default();
        let key = view.begin().unwrap();
        org.cancel(&view, &key, 2).unwrap();
        let verify = |generation| {
            org.handle(
                &view,
                &key,
                0,
                generation,
                Request::Verify {},
                #[cfg(any(windows, target_os = "macos"))]
                None,
            )
        };
        assert!(verify(1).is_err());
        assert!(verify(3).is_ok());
        assert!(verify(3).is_err());
        let active = Arc::new(AtomicBool::new(false));
        org.lock().unwrap().active = Some(active.clone());
        assert!(verify(4).is_err());
        assert!(active.load(Ordering::Acquire));
        org.cancel(&view, &key, 5).unwrap();
        assert!(verify(5).is_err());
        assert!(verify(6).is_ok());
        assert!(org.current(0, "unknown", false).is_err());
        assert!(org.cancel(&view, "old", 5).is_err());
        assert!(org.allow_path(&dir).is_err());
        assert!(org
            .allow_path(&profile.parent().unwrap().join("repos/example"))
            .is_ok());
    }

    #[test]
    fn manager_ipc_does_not_accept_paths_or_approval_overrides() {
        for raw in [
            r#"{"kind":"pick","scan":false,"path":"x"}"#,
            r#"{"kind":"register","ids":[0],"token":"t","allow":true}"#,
            r#"{"kind":"rescan","root":0,"cursor":{}}"#,
            r#"{"kind":"verify","path":"x"}"#,
            r#"{"kind":"find","root":"x"}"#,
            r#"{"kind":"findMore","token":"t","cursor":{}}"#,
            r#"{"kind":"reviewDirect","token":"t","id":0,"yes":true}"#,
            r#"{"kind":"reviewDirect","token":"t","id":0,"grant":{}}"#,
            r#"{"kind":"reviewDirect","token":"t","id":0,"path":"x"}"#,
            r#"{"kind":"reviewDirect","token":"t","id":0,"hwnd":123}"#,
            r#"{"kind":"layout","action":{"kind":"open","repo":0,"path":"x"}}"#,
        ] {
            assert!(serde_json::from_str::<Request>(raw).is_err());
        }
    }
}
