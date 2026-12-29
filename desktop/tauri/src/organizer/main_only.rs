//! Reading one main is a separate, user-selected operation. Neither a saved
//! path nor failure to register a family can initiate a filesystem read here.
#[cfg(test)]
mod ordinary_tests;
mod picker;
#[cfg(test)]
mod tests;
use super::primary_common::*;
use super::{proposal, Organizer, Prepared, Response, State, BUSY, INVALID, STALE};
use crate::{
    changes::settings,
    worker,
    workspace::{self, MainRecord},
};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};
use super_git_core::git::log::{
    catalog::Primary,
    primary_page::{Index, Page, Witness},
};
use uuid::Uuid;

const CHANGED: &str = "The selected checkout, refs or object store changed. Select the main again. If the saved entry is outdated, forget only that entry before registering again.";
const PATH: &str = "Choose the exact local main folder. Aliases, linked folders and redirected paths are unavailable.";
const INDEX: &str = "Cannot verify the full history within the 10,000-row and 4 MiB index limits. No partial history was opened.";
const ROWS: usize = 10_000;
const PAGE: usize = 100;

pub(super) enum Mode {
    Ordinary,
    Check(PathBuf),
}

impl Mode {
    pub(super) fn for_profile(
        dir: &Path,
        practice: bool,
        check: bool,
    ) -> Result<Option<Self>, String> {
        if practice || !workspace::main_profile(dir) {
            return Ok(None);
        }
        let base = dir.parent().ok_or(INVALID)?;
        let hidden = base
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"main-check-"));
        if check != hidden {
            return Err(INVALID.into());
        }
        if !check {
            return Ok(Some(Self::Ordinary));
        }
        // A hidden probe cannot stand in for user consent on any other path.
        let home = base.join("home");
        if env::current_dir().map_err(|_| INVALID)?.as_os_str() != home.as_os_str()
            || ["HOME", "TMPDIR", "XDG_CONFIG_HOME"]
                .iter()
                .any(|k| env::var_os(k).as_deref() != Some(home.as_os_str()))
            || ["SG_CHANGES_MODE", "SG_CHANGES_HOME", "SG_CHANGES_XDG"]
                .iter()
                .any(|k| env::var_os(k).is_some())
        {
            return Err(INVALID.into());
        }
        settings::require_local(&home)?;
        let large = base
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"main-check-large-"));
        Ok(Some(Self::Check(base.join(if large {
            "repos/Atlas 별빛"
        } else {
            "repos/Atlas"
        }))))
    }

    fn before_open(&self, path: &Path) -> Result<(), String> {
        if !workspace::valid_main_path(path) {
            return Err(PATH.into());
        }
        if let Self::Check(exact) = self {
            // Only the large generated fixture exercises the panel's
            // alternative decomposition. This is not a general alias policy.
            if path.as_os_str() != exact.as_os_str()
                && !(exact.file_name() == Some("Atlas 별빛".as_ref())
                    && path.as_os_str()
                        == exact
                            .with_file_name(
                                "Atlas \u{1107}\u{1167}\u{11af}\u{1107}\u{1175}\u{11be}",
                            )
                            .as_os_str())
            {
                return Err(PATH.into());
            }
        }
        Ok(())
    }

    fn allow(&self, path: &Path, saved: Option<&MainRecord>) -> Result<(), String> {
        if !workspace::valid_main_path(path)
            || matches!(self, Self::Check(p) if p.as_os_str()!=path.as_os_str())
        {
            return Err(PATH.into());
        }
        if saved.is_some_and(|s| s.path.as_os_str() != path.as_os_str()) {
            return Err("Select the saved main folder or forget its local entry first.".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    List {},
    Pick {},
    // A hidden broker decision can never be submitted as a native one.
    ReadOnce {},
    OpenOnce {},
    Register {
        token: String,
    },
    Paged {
        token: String,
    },
    Page {
        ticket: String,
        direction: Direction,
    },
    Forget {},
}

#[derive(Serialize, Default)]
pub(super) struct Display {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    temporary: bool,
    expired: bool,
    saved: Option<Item>,
    review: Option<Review>,
    offer: Option<Offer>,
    log: Option<Log>,
}

impl From<&MainRecord> for Item {
    fn from(saved: &MainRecord) -> Self {
        Self {
            id: 0,
            name: saved.name.clone(),
            path: saved.path.clone(),
            branch: saved.branch.clone(),
            head: saved.head.clone(),
            slots: saved.slots.clone(),
        }
    }
}

// Only the native session carries the verified scope. A receipt is inert
// after restart until the owner selects and confirms the same directory.
pub(super) struct Session {
    scope: Scope,
    owner: String,
    profile: String,
    revision: u64,
    expires: Instant,
    token: String,
    grant: Primary,
    total: usize,
    source: Witness,
    phase: Phase,
    index: Option<Expiring<Index>>,
}

// A one-time ticket must never satisfy a registration or a saved reopen.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Scope {
    Registration,
    Once,
    NativeOnce,
}

enum Phase {
    Review,
    Offer,
    Reading(Cursor),
}

pub(super) enum PreparedRead {
    List,
    OnceCancelled,
    Forget,
    Review(Box<Session>),
    Open {
        session: Box<Session>,
        save: bool,
        page: Option<Page>,
    },
}

// Hold the OS-selected root over the decision. No Git metadata, sibling
// path or parent inventory is needed to ask for this permission.
fn hold(path: &Path) -> Result<File, String> {
    let file = settings::hold_local(path).map_err(|_| PATH)?;
    if rustix::fs::getpath(&file).map_err(|_| PATH)?.to_bytes()
        != path.as_os_str().as_encoded_bytes()
    {
        return Err(PATH.into());
    }
    Ok(file)
}

fn still_selected(path: &Path, held: &File) -> Result<(), String> {
    let now = hold(path)?.metadata().map_err(|_| PATH)?;
    let prior = held.metadata().map_err(|_| PATH)?;
    if (now.dev(), now.ino()) != (prior.dev(), prior.ino()) {
        return Err(CHANGED.into());
    }
    Ok(())
}

// Scripted consent remains limited to these exact disposable examples.
// It cannot substitute for the ordinary native picker.
fn check_example(grant: &Primary) -> bool {
    let head = match grant.name.as_str() {
        "Atlas" => "d147d4843aa8305cdfacf32da0c6d25e728eeb7b",
        "Atlas 별빛" => "0c58f353207b03abe470cae0e457b1e10c86aa07",
        _ => return false,
    };
    if grant.head != head || grant.branch != "trunk" {
        return false;
    }
    let slots = grant.slots.iter().map(|s| (s.name.as_str(), s.locked));
    slots.clone().eq([
        ("active", false),
        ("missing", false),
        ("offline", true),
        ("opaque", false),
    ]) || (grant.name == "Atlas"
        && slots.eq([
            ("absent", false),
            ("healthy", false),
            ("locked", true),
            ("marker", false),
            ("moved", false),
            ("offline", true),
        ]))
}

impl Organizer {
    pub(crate) fn direct_main(&self) -> bool {
        crate::STANDARD_ORGANIZER && !self.practice() && self.main_mode.is_some()
    }
    pub(crate) fn direct_check(&self) -> bool {
        self.direct_main() && matches!(self.main_mode, Some(Mode::Check(_)))
    }

    pub(super) fn add_folder_notice(&self, reason: String) -> String {
        if self.direct_main() && !self.direct_check() && crate::reader::main_hint(&reason) {
            format!("{reason} If this is the main checkout, choose Open Main Once… in Manager to read HEAD without registering it.")
        } else {
            reason
        }
    }

    fn temporary_allowed(&self, revision: u64, saved: Option<&MainRecord>) -> bool {
        self.direct_check() && revision == 0 && saved.is_none()
    }

    // Validate the requested role before consuming a pending proposal.
    // A renderer can request the native sheet but cannot supply its answer.
    pub(super) fn allow_main_action(
        &self,
        action: &Action,
        state: &State,
        revision: u64,
        window: Option<&tauri::WebviewWindow>,
    ) -> bool {
        // A repeated Forget must not fall through to the saved main
        // after the first invalid request. Only dismissal ends this
        // dialog before the user can enter the registration workflow.
        if state
            .direct
            .as_ref()
            .is_some_and(|s| s.scope == Scope::NativeOnce)
        {
            return matches!(action, Action::Paged { .. } | Action::Page { .. });
        }
        match action {
            Action::ReadOnce {} => {
                self.direct_check() && revision == 0 && state.model.snapshot().revision == 0
            }
            Action::OpenOnce {} => {
                self.direct_main()
                    && matches!(self.main_mode, Some(Mode::Ordinary))
                    && window.is_some_and(|w| w.label() == "primary")
                    && state.pending.is_none()
                    && state.direct.is_none()
                    && state.active.is_none()
                    && state.model.snapshot().revision == revision
            }
            _ => true,
        }
    }

    fn pick_main(
        &self,
        scope: Scope,
        saved: Option<&MainRecord>,
        cancel: &Arc<AtomicBool>,
        window: Option<&tauri::WebviewWindow>,
    ) -> Result<Option<(PathBuf, File)>, String> {
        let _picker = self.picker.try_lock().map_err(|_| BUSY)?;
        if cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        let mode = self.main_mode.as_ref().ok_or(INVALID)?;
        let (path, native) = match mode {
            Mode::Ordinary => {
                if scope == Scope::Once {
                    return Err(INVALID.into());
                }
                let Some(pick) =
                    picker::choose(window, cancel.clone(), scope == Scope::NativeOnce)?
                else {
                    return Ok(None);
                };
                (pick.path.clone(), Some(pick))
            }
            Mode::Check(_) => {
                if scope == Scope::NativeOnce {
                    return Err(INVALID.into());
                }
                let Some(path) = proposal::choose_main()? else {
                    return Ok(None);
                };
                (path, None)
            }
        };
        if cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        mode.before_open(&path)?;
        let root = settings::hold_local(&path).map_err(|_| PATH)?;
        let exact = rustix::fs::getpath(&root).map_err(|_| PATH)?;
        let exact = Path::new(exact.to_str().map_err(|_| PATH)?);
        // An unrelated stored main neither supplies authority nor limits
        // a fresh, independently confirmed temporary selection.
        mode.allow(
            exact,
            if scope == Scope::Registration {
                saved
            } else {
                None
            },
        )?;
        let spelling = (exact.as_os_str() != path.as_os_str()).then_some(exact);
        if spelling.is_some() && path.as_os_str().as_encoded_bytes().is_ascii() {
            return Err(PATH.into());
        }
        if cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        let accepted = match native.as_ref() {
            Some(pick) => picker::confirm(window, pick, exact, cancel.clone())?,
            None => proposal::confirm_main(spelling)?,
        };
        if !accepted {
            return Ok(None);
        }
        if cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        still_selected(exact, &root)?;
        if native
            .as_ref()
            .is_some_and(|pick| !pick.is_current(window, cancel))
        {
            return Err(STALE.into());
        }
        Ok(Some((exact.to_owned(), root)))
    }

    pub(super) fn prepare_direct(
        &self,
        action: &Action,
        prior: Option<Box<Session>>,
        cancel: &Arc<AtomicBool>,
        owner: &str,
        revision: u64,
        window: Option<&tauri::WebviewWindow>,
    ) -> Result<Prepared, String> {
        if !self.direct_main() || owner.is_empty() || cancel.load(Ordering::Acquire) {
            return Err(INVALID.into());
        }
        let (saved, profile) = {
            let state = self.lock()?;
            (
                state.model.main_record()?.cloned(),
                state.model.verified_generation()?.to_owned(),
            )
        };
        let finish = |read| Ok(Prepared::Direct(Box::new(read)));
        // A temporary page is never an implicit way to enter the saved
        // record inspector. In particular, Forget must not delete a saved
        // main while a different checkout is being read.
        if prior
            .as_ref()
            .is_some_and(|s| s.scope != Scope::Registration)
            && !matches!(action, Action::Paged { .. } | Action::Page { .. })
        {
            return Err(STALE.into());
        }
        match action {
            Action::List {} => return finish(PreparedRead::List),
            Action::Forget {} if saved.is_some() => return finish(PreparedRead::Forget),
            Action::Pick {} | Action::ReadOnce {} | Action::OpenOnce {} => {
                let scope = match action {
                    Action::Pick {} => Scope::Registration,
                    Action::ReadOnce {} if self.temporary_allowed(revision, saved.as_ref()) => {
                        Scope::Once
                    }
                    Action::OpenOnce {} if matches!(self.main_mode, Some(Mode::Ordinary)) => {
                        Scope::NativeOnce
                    }
                    _ => return Err(INVALID.into()),
                };
                drop(prior);
                let Some((path, held)) = self.pick_main(scope, saved.as_ref(), cancel, window)?
                else {
                    return finish(if scope == Scope::Registration {
                        PreparedRead::List
                    } else {
                        PreparedRead::OnceCancelled
                    });
                };
                let expires = Instant::now() + TTL;
                let read = bounded(cancel, expires, || {
                    let grant = worker::main_inspect(&path, cancel)?;
                    still_selected(&path, &held)?;
                    if scope == Scope::Once && !check_example(&grant) {
                        return Err(INVALID.into());
                    }
                    if scope == Scope::Registration
                        && saved.as_ref().is_some_and(|record| !record.matches(&grant))
                    {
                        return Err(CHANGED.into());
                    }
                    let source = worker::main_proof(&grant, cancel)?;
                    let total = worker::main_count(&grant, cancel)?;
                    let mut session = Box::new(Session {
                        scope,
                        owner: owner.to_owned(),
                        profile,
                        revision,
                        expires,
                        token: String::new(),
                        grant,
                        total,
                        source,
                        phase: Phase::Review,
                        index: None,
                    });
                    session.verify(cancel)?;
                    still_selected(&path, &held)?;
                    if scope != Scope::Registration || saved.is_some() {
                        let page = session.start(cancel)?;
                        still_selected(&path, &held)?;
                        Ok(PreparedRead::Open {
                            session,
                            save: false,
                            page,
                        })
                    } else {
                        Ok(PreparedRead::Review(session))
                    }
                })?;
                return finish(read);
            }
            _ => (),
        }
        let mut session = prior.ok_or(EXPIRED)?;
        session.check(owner, &profile, revision)?;
        let save = matches!(action, Action::Register { .. });
        if !session.can_continue(action, saved.as_ref(), self.main_mode.as_ref())
            || (session.scope == Scope::NativeOnce && window.is_none_or(|w| w.label() != "primary"))
        {
            return Err(STALE.into());
        }
        let page = bounded(cancel, session.expires, || match (action, &session.phase) {
            (Action::Register { token }, Phase::Review) if token == &session.token => {
                session.start(cancel)
            }
            (Action::Paged { token }, Phase::Offer) if token == &session.token => {
                session.read(0, false, cancel).map(Some)
            }
            (Action::Page { ticket, direction }, Phase::Reading(cursor))
                if ticket == &session.token =>
            {
                let (offset, oldest) = cursor.destination(direction)?;
                let page = session.read(offset, oldest, cancel)?;
                cursor.check(direction, &Cursor::from(&page)?)?;
                Ok(Some(page))
            }
            _ => Err(EXPIRED.into()),
        })?;
        finish(PreparedRead::Open {
            session,
            save,
            page,
        })
    }
}

impl Session {
    // Neither knowing a ticket nor matching a SHA can change the purpose
    // of an earlier decision. Check the operation before starting a worker.
    fn can_continue(
        &self,
        action: &Action,
        saved: Option<&MainRecord>,
        mode: Option<&Mode>,
    ) -> bool {
        match self.scope {
            Scope::Once => {
                matches!(mode, Some(Mode::Check(_)))
                    && self.revision == 0
                    && saved.is_none()
                    && matches!(action, Action::Paged { .. } | Action::Page { .. })
            }
            Scope::NativeOnce => {
                matches!(mode, Some(Mode::Ordinary))
                    && matches!(action, Action::Paged { .. } | Action::Page { .. })
            }
            Scope::Registration if matches!(action, Action::Register { .. }) => saved.is_none(),
            Scope::Registration => saved.is_some_and(|record| record.matches(&self.grant)),
        }
    }

    fn remaining(&self) -> Result<u64, String> {
        let ms = self
            .expires
            .saturating_duration_since(Instant::now())
            .as_millis() as u64;
        (ms > 0).then_some(ms).ok_or_else(|| EXPIRED.into())
    }
    fn check(&self, owner: &str, profile: &str, revision: u64) -> Result<(), String> {
        if Instant::now() >= self.expires
            || self.owner != owner
            || self.profile != profile
            || self.revision != revision
        {
            return Err(EXPIRED.into());
        }
        Ok(())
    }

    fn verify(&self, cancel: &AtomicBool) -> Result<Witness, String> {
        let proof = worker::main_proof(&self.grant, cancel)?;
        if proof != self.source {
            return Err(CHANGED.into());
        }
        Ok(proof)
    }

    fn start(&mut self, cancel: &AtomicBool) -> Result<Option<Page>, String> {
        // Choose by an independently verified count. A failed seed (including
        // large subjects or corrupt objects) must never offer a different path.
        self.verify(cancel)?;
        if self.total > ROWS {
            if worker::main_count(&self.grant, cancel)? != self.total {
                return Err(CHANGED.into());
            }
            self.verify(cancel)?;
            self.phase = Phase::Offer;
            return Ok(None);
        }
        let seed = worker::main_seed(&self.grant, cancel).map_err(|_| INDEX)?;
        let index = seed.bind(&self.grant).map_err(|_| INDEX)?;
        if index.len() != self.total {
            return Err(CHANGED.into());
        }
        self.index = Some(Expiring::new(index, self.expires)?);
        self.read(0, false, cancel).map(Some)
    }

    fn read(&self, offset: usize, oldest: bool, cancel: &AtomicBool) -> Result<Page, String> {
        let page = if let Some(index) = &self.index {
            let slot = index.value.lock().map_err(|_| STALE)?;
            let index = slot.as_ref().ok_or(EXPIRED)?;
            index
                .with_proofs(&self.grant, offset, oldest, || {
                    self.verify(cancel)
                        .map_err(|_| std::io::Error::other(CHANGED).into())
                })
                .map_err(|_| CHANGED)?
        } else {
            if self.total <= ROWS {
                return Err(STALE.into());
            }
            self.verify(cancel)?;
            let page = worker::main_page(&self.grant, offset, oldest, cancel)?;
            self.verify(cancel)?;
            page
        };
        validate_page(&page, &self.grant.head, self.total, offset, oldest)?;
        Ok(page)
    }
}

fn validate_page(
    page: &Page,
    head: &str,
    total: usize,
    offset: usize,
    oldest: bool,
) -> Result<(), String> {
    let last = total.checked_sub(1).ok_or(STALE)? / PAGE * PAGE;
    let expected = if oldest { last } else { offset };
    if expected >= total
        || !expected.is_multiple_of(PAGE)
        || page.offset != expected
        || page.commits.len() != (total - expected).min(PAGE)
        || page.total != oldest.then_some(total)
        || page.next != (expected < last).then_some(expected + PAGE)
        || (expected == 0 && page.commits[0].sha != head)
    {
        return Err(CHANGED.into());
    }
    Cursor::from(page).map(drop)
}

pub(super) fn publish(
    state: &mut State,
    owner: &str,
    result: PreparedRead,
    mode: Option<&Mode>,
) -> Result<Response, String> {
    let mut display = Display::default();
    let token = Uuid::new_v4().to_string();
    let check = |session: &Session| {
        session.check(
            owner,
            state.model.verified_generation()?,
            state.model.snapshot().revision,
        )
    };
    let mut include_saved = true;
    match result {
        PreparedRead::OnceCancelled => include_saved = false,
        PreparedRead::List => (),
        PreparedRead::Forget => state.model.forget_main()?,
        PreparedRead::Review(mut session) => {
            check(&session)?;
            if session.scope != Scope::Registration || state.model.main_record()?.is_some() {
                return Err(STALE.into());
            }
            session.token = token.clone();
            display.review = Some(Review {
                remaining_ms: Some(session.remaining()?),
                item: item(&session.grant),
                token,
            });
            state.direct = Some(session);
        }
        PreparedRead::Open {
            mut session,
            save,
            page,
        } => {
            check(&session)?;
            let remaining_ms = session.remaining()?;
            session.token = token.clone();
            if let Some(page) = page {
                session.phase = Phase::Reading(Cursor::from(&page)?);
                display.log = Some(Log {
                    item: item(&session.grant),
                    ticket: token,
                    remaining_ms,
                    offset: page.offset,
                    total: Some(session.total),
                    more: page.next.is_some(),
                    mode: if session.index.is_some() {
                        "indexed"
                    } else {
                        "paged"
                    },
                    commits: page.commits,
                });
            } else if matches!(session.phase, Phase::Offer) && session.total > ROWS {
                display.offer = Some(Offer {
                    item: item(&session.grant),
                    token,
                    total: session.total,
                    remaining_ms,
                });
            } else {
                return Err(STALE.into());
            }
            // The caller holds the same generation fence as normal Manager
            // registration. No action here can create a Workspace member.
            if session.scope != Scope::Registration {
                if save {
                    return Err(STALE.into());
                }
                match (session.scope, mode) {
                    (Scope::NativeOnce, Some(Mode::Ordinary)) => {
                        // Validate the existing profile, but do not disclose
                        // its independent registration in the temporary reply.
                        state.model.main_record()?;
                    }
                    (Scope::Once, Some(Mode::Check(path)))
                        if session.revision == 0
                            && path.as_os_str() == session.grant.path.as_os_str()
                            && check_example(&session.grant) =>
                    {
                        state.model.verify_main_check(path)?;
                    }
                    _ => return Err(STALE.into()),
                }
                display.temporary = true;
                include_saved = false;
            } else if save {
                state.model.save_main(&session.grant)?;
                session.revision = state.model.snapshot().revision;
            } else if !state
                .model
                .main_record()?
                .is_some_and(|r| r.matches(&session.grant))
            {
                return Err(STALE.into());
            }
            // A successful save remains a committed profile change even
            // when its short-lived read expires during fsync. Publish the
            // receipt and new revision, never an expired log or ticket.
            match session.remaining() {
                Ok(ms) => {
                    if let Some(log) = &mut display.log {
                        log.remaining_ms = ms;
                    }
                    if let Some(offer) = &mut display.offer {
                        offer.remaining_ms = ms;
                    }
                    state.direct = Some(session);
                }
                Err(_) if save => {
                    display = Display {
                        expired: true,
                        ..Display::default()
                    };
                }
                Err(error) => return Err(error),
            }
        }
    }
    if include_saved {
        display.saved = state.model.main_record()?.map(Item::from);
    }
    Ok(Response {
        workspace: state.snapshot(),
        proposal: None,
        #[cfg(feature = "primary-logs")]
        primary: None,
        direct: Some(display),
    })
}
