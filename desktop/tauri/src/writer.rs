//! Opt-in native adapter. A review can ask the owning window for consent
//! exactly once. No web request or persisted record can provide that consent.
mod environment;
mod guard;
pub(crate) mod history;
mod journal;
mod plan;
mod preflight;
mod prompt;
mod stage_practice;
#[cfg(test)]
mod tests;

use crate::{organizer::Organizer, reader::Checkout, session::View, Host, DENIED};
pub(crate) use environment::{paired_profile, prepare, validate_location};
use journal::shared::{Pair, Slot, Stamp, State as Reservation};
use journal::{Attempt, Journal};
use plan::Review;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{State, WebviewWindow};
use uuid::Uuid;

const STALE: &str =
    "This review is no longer current. Refresh Changes and review the pinned checkout.";
const BUSY: &str = "Finish or cancel the current review first.";
const UNKNOWN: &str =
    "No verified result. Check the recorded attempt and the checkout. Do not retry.";
const TTL: Duration = Duration::from_secs(300);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Stage,
    Commit,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Request {
    State {},
    Preview {
        action: Kind,
        snapshot: String,
        rows: Vec<usize>,
    },
    #[serde(rename = "request")]
    Confirm {
        token: String,
    },
    Verify {
        token: String,
    },
    Cancel {},
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Intent {
    id: String,
    action: Kind,
    checkout: Checkout,
    head: String,
    plan: String,
    paths: Vec<String>,
    index: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ResultRecord {
    id: String,
    proof: Proof,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
enum Proof {
    Staged { index: String },
    Committed { commit: String, tree: String },
    NotApplied,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(crate) struct Display {
    action: Kind,
    branch: String,
    target: String,
    head: String,
    paths: Vec<String>,
}

impl Intent {
    fn display(&self) -> Result<Display, String> {
        Ok(Display {
            action: self.action,
            branch: self.checkout.branch.clone(),
            target: self.checkout.path.to_str().ok_or(STALE)?.to_owned(),
            head: self.head.clone(),
            paths: self.paths.clone(),
        })
    }
}

#[derive(Serialize, Clone, PartialEq, Eq)]
pub(crate) struct Preview {
    #[serde(flatten)]
    display: Display,
    token: String,
    overwrites: Vec<String>,
    remaining_staged: Vec<String>,
    patch: String,
    excluded: Vec<String>,
    excluded_patch: String,
    author: Option<String>,
    committer: Option<String>,
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Reply {
    Ready,
    Cancelled,
    Blocked {
        reason: String,
    },
    Unknown {
        reason: &'static str,
    },
    Preview(Box<Preview>),
    Record {
        #[serde(flatten)]
        display: Display,
        token: Option<String>,
        outcome: &'static str,
        commit: Option<String>,
        tree: Option<String>,
        index: Option<String>,
    },
}

fn record(
    intent: &Intent,
    proof: Option<&Proof>,
    token: Option<String>,
    checked: bool,
) -> Result<Reply, String> {
    let (outcome, commit, tree, index) = match proof {
        Some(Proof::Committed { commit, tree }) => {
            ("verified", Some(commit.clone()), Some(tree.clone()), None)
        }
        Some(Proof::Staged { index }) => ("verified", None, None, Some(index.clone())),
        Some(Proof::NotApplied) => ("notApplied", None, None, None),
        None => ("unknown", None, None, None),
    };
    Ok(Reply::Record {
        display: intent.display()?,
        token,
        outcome: if !checked && proof.is_some_and(|p| *p != Proof::NotApplied) {
            "recorded"
        } else {
            outcome
        },
        commit,
        tree,
        index,
    })
}

struct Check {
    stamp: Option<Stamp>,
    token: String,
    id: String,
    issued: Instant,
}

#[derive(Default)]
struct Owner {
    key: String,
    generation: u64,
    review: Option<Box<Review>>,
    evidence: Option<Check>,
    active: Option<Arc<AtomicBool>>,
}

pub struct Writer {
    profile: PathBuf,
    journal: Mutex<Journal>,
    pair: Option<Pair>,
    pub(crate) stage_trial: Option<&'static str>,
    history: history::Browser,
    owner: Mutex<Owner>,
    busy: AtomicBool,
    check: bool,
    #[cfg(test)]
    interrupt_after_git: AtomicBool,
    #[cfg(test)]
    cancel_after_intent: AtomicBool,
    #[cfg(test)]
    interrupt_after_finish: AtomicBool,
}

struct Job<'a> {
    writer: &'a Writer,
    stop: Arc<AtomicBool>,
    key: &'a str,
    view: &'a View,
}
impl Drop for Job<'_> {
    fn drop(&mut self) {
        if let Ok(mut owner) = self.writer.owner.lock() {
            owner.active = None;
        }
        self.writer.busy.store(false, Ordering::Release);
    }
}
impl Job<'_> {
    fn current(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        self.view.authorize(self.key)
    }
}

impl Writer {
    // Stage Practice B may start while A is dispatching. Acquire the
    // actual shared lock before even creating B's workspace.lock, then
    // retain that same descriptor through both catalog and journal setup.
    pub fn session(profile: &std::path::Path, check: bool) -> Result<(Organizer, Self), String> {
        if !environment::stage_trial(profile, check)? {
            let manager = Organizer::open(profile, false, check)?;
            let writer = Self::open(&manager, check)?;
            return Ok((manager, writer));
        }
        let root = profile.parent().ok_or(DENIED)?;
        let initializing = profile == root.join("profile")
            && matches!(std::fs::symlink_metadata(root.join("shared")),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            && std::fs::read_dir(profile)
                .map_err(|_| DENIED)?
                .next()
                .is_none();
        let hold = if initializing {
            None
        } else {
            Some(Pair::open(profile, check, false)?.ok_or(DENIED)?)
        };
        let proof = stage_practice::inspect(profile, check)?;
        let manager = Organizer::open(profile, false, check)?;
        let writer = Self::initialize(&manager, check, Some(proof), hold)?;
        Ok((manager, writer))
    }

    fn open(manager: &Organizer, check: bool) -> Result<Self, String> {
        Self::initialize(manager, check, None, None)
    }

    fn initialize(
        manager: &Organizer,
        check: bool,
        proof: Option<stage_practice::Enrollment>,
        hold: Option<(Pair, Slot)>,
    ) -> Result<Self, String> {
        let profile = environment::profile_of(manager)?;
        environment::context(&profile, check)?;
        if environment::stage_trial(&profile, check)? != proof.is_some() {
            return Err(DENIED.into());
        }
        let (journal, bound, fresh) = manager.with_write_pin(|_| {
            if let Some(proof) = &proof {
                proof.verify(&profile, check)?;
            }
            if let Some((_, slot)) = &hold {
                slot.verify_enrollment()?;
            }
            let fresh = environment::fresh(&profile)?;
            let bound = if let Some(held) = hold {
                if fresh && profile.ends_with("profile") {
                    return Err(DENIED.into());
                }
                Some(held)
            } else {
                if proof.is_some() && !fresh {
                    return Err(DENIED.into());
                }
                Pair::open(&profile, check, fresh)?
            };
            let journal = Journal::open(&profile, fresh)?;
            Ok((journal, bound, fresh))
        })?;
        let stage_trial = if let Some(proof) = proof {
            let (_, slot) = bound.as_ref().ok_or(DENIED)?;
            slot.verify_enrollment()?;
            let label = stage_practice::enroll(manager, &profile, check, fresh, &proof)?;
            slot.verify_enrollment()?;
            Some(label)
        } else {
            None
        };
        let pair = bound.map(|(pair, _)| pair);
        Ok(Self {
            profile,
            stage_trial,
            pair,
            journal: Mutex::new(journal),
            history: history::Browser::default(),
            owner: Mutex::default(),
            busy: AtomicBool::new(false),
            #[cfg(test)]
            interrupt_after_git: AtomicBool::new(false),
            #[cfg(test)]
            cancel_after_intent: AtomicBool::new(false),
            #[cfg(test)]
            interrupt_after_finish: AtomicBool::new(false),
            check,
        })
    }

    // Always lock in profile journal → shared slot → model order.
    // No shared lock survives a user decision. The ledger seal catches
    // a competing approval even when it left every Git byte unchanged.
    fn slot(&self) -> Result<Option<Slot>, String> {
        self.pair.as_ref().map(|pair| pair.lock(self)).transpose()
    }

    fn review_stamp(
        &self,
        manager: &Organizer,
        journal: &Journal,
        action: Kind,
    ) -> Result<Option<Stamp>, String> {
        let Some(slot) = self.slot()? else {
            return Ok(None);
        };
        if action != Kind::Stage && (!self.check || self.stage_trial.is_some()) {
            return Err(DENIED.into());
        }
        manager.with_write_pin(|m| slot.ready(m, journal)).map(Some)
    }

    fn cancellation(&self) -> Result<Arc<AtomicBool>, String> {
        self.owner
            .lock()
            .map_err(|_| STALE)?
            .active
            .clone()
            .ok_or_else(|| STALE.to_owned())
    }

    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    pub fn revoke(&self) {
        self.history.revoke();
        if let Ok(mut owner) = self.owner.lock() {
            if let Some(active) = &owner.active {
                active.store(true, Ordering::Release);
            }
            *owner = Owner::default();
        }
    }

    fn handle(
        &self,
        manager: &Organizer,
        view: &View,
        key: &str,
        generation: u64,
        request: Request,
        consent: impl FnOnce(prompt::Decision<'_>) -> bool,
    ) -> Result<Reply, String> {
        view.authorize(key)?;
        let (job, review, evidence) = {
            let mut owner = self.owner.lock().map_err(|_| DENIED)?;
            if generation == 0
                || generation > 9_007_199_254_740_991
                || (owner.key == key && generation <= owner.generation)
            {
                return Err(STALE.into());
            }
            if owner.key != key {
                if let Some(active) = &owner.active {
                    active.store(true, Ordering::Release);
                }
                *owner = Owner {
                    key: key.to_owned(),
                    ..Owner::default()
                };
            }
            owner.generation = generation;
            // Cancellation never competes for the work slot. It can retire a
            // prompt but it cannot interrupt an already dispatched transaction.
            if matches!(request, Request::Cancel {}) {
                owner.review = None;
                owner.evidence = None;
                if let Some(active) = &owner.active {
                    active.store(true, Ordering::Release);
                }
                return Ok(Reply::Cancelled);
            }
            if self.busy.swap(true, Ordering::AcqRel) {
                return Err(BUSY.into());
            }
            let stop = Arc::new(AtomicBool::new(false));
            owner.active = Some(stop.clone());
            (
                Job {
                    writer: self,
                    stop,
                    key,
                    view,
                },
                owner.review.take(),
                owner.evidence.take(),
            )
        };
        job.current()?;
        let mut journal = self.journal.lock().map_err(|_| UNKNOWN)?;
        let last = journal.latest()?;
        match request {
            Request::State {} => {
                let stamp = if let Some(slot) = self.slot()? {
                    let (stamp, state) = manager.with_write_pin(|m| slot.stamp(m, &journal))?;
                    if state == Reservation::PeerPending {
                        return Ok(Reply::Blocked {
                            reason: "Another profile has an unresolved stage. Check it in the original profile.".into(),
                        });
                    }
                    if state == Reservation::OwnerPending
                        && last
                            .as_ref()
                            .and_then(|a| a.outcome.as_ref())
                            .is_some_and(|r| r.proof == Proof::NotApplied)
                    {
                        return Ok(Reply::Blocked {
                            reason: "Stage did not run, but the shared reservation remains unresolved. Do not retry.".into(),
                        });
                    }
                    Some(stamp)
                } else {
                    None
                };
                let Some(last) = last else {
                    return Ok(Reply::Ready);
                };
                let target = manager.with_write_pin(|model| {
                    Ok(model
                        .snapshot()
                        .target
                        .and_then(|id| model.entry(id))
                        .cloned())
                })?;
                let token = if target.as_ref() == Some(&last.intent.checkout)
                    && !last
                        .outcome
                        .as_ref()
                        .is_some_and(|r| r.proof == Proof::NotApplied)
                {
                    let token = Uuid::new_v4().to_string();
                    let mut owner = self.owner.lock().map_err(|_| DENIED)?;
                    job.current()?;
                    owner.evidence = Some(Check {
                        stamp,
                        token: token.clone(),
                        id: last.intent.id.clone(),
                        issued: Instant::now(),
                    });
                    Some(token)
                } else {
                    None
                };
                record(
                    &last.intent,
                    last.outcome.as_ref().map(|r| &r.proof),
                    token,
                    false,
                )
            }
            Request::Verify { token } => {
                let selection = evidence
                    .filter(|c| c.token == token && c.issued.elapsed() < TTL)
                    .ok_or(STALE)?;
                let attempt = last.filter(|a| a.intent.id == selection.id).ok_or(STALE)?;
                self.verify(manager, &job, &mut journal, attempt, selection.stamp)
            }
            Request::Preview {
                action,
                snapshot,
                rows,
            } => {
                if last.is_some_and(|a| a.outcome.is_none()) {
                    return Err(UNKNOWN.into());
                }
                let stamp = self.review_stamp(manager, &journal, action)?;
                let mut ready = Review::new(self, manager, action, snapshot, rows)?;
                if self.review_stamp(manager, &journal, action)? != stamp {
                    return Err(STALE.into());
                }
                ready.stamp = stamp;
                let answer = Reply::Preview(Box::new(ready.preview.clone()));
                let mut owner = self.owner.lock().map_err(|_| DENIED)?;
                job.current()?;
                owner.review = Some(Box::new(ready));
                Ok(answer)
            }
            Request::Confirm { token } => {
                let review = review.filter(|r| r.preview.token == token).ok_or(STALE)?;
                if last.is_some_and(|a| a.outcome.is_none()) {
                    return Err(UNKNOWN.into());
                }
                if self.review_stamp(manager, &journal, review.intent.action)? != review.stamp {
                    return Err(STALE.into());
                }
                review.validate(self, manager)?;
                job.current()?;
                if self.review_stamp(manager, &journal, review.intent.action)? != review.stamp {
                    return Err(STALE.into());
                }
                // The second sheet must describe the same review, in the
                // same window and shared epoch, even after a long pause.
                let changed = std::cell::Cell::new(false);
                let recheck = || {
                    changed.set(true);
                    job.current()?;
                    review.validate(self, manager)?;
                    if self.review_stamp(manager, &journal, review.intent.action)? != review.stamp {
                        return Err(STALE.into());
                    }
                    job.current()?;
                    changed.set(false);
                    Ok(())
                };
                if self.check
                    || !consent(prompt::Decision {
                        action: review.intent.action,
                        replace: !review.preview.overwrites.is_empty(),
                        text: review.confirmation()?,
                        cancelled: job.stop.clone(),
                        deadline: review.deadline(),
                        recheck: &recheck,
                    })
                {
                    // A changed replacement needs fresh status, not a retry
                    // of the checkboxes from the earlier version.
                    if changed.get() || Instant::now() >= review.deadline() {
                        return Err(STALE.into());
                    }
                    return Ok(Reply::Cancelled);
                }
                job.current()?;
                // Another profile could have acted while the sheet was open.
                // Fence the rebuild as well as installation and publication.
                let mut slot = self.slot()?;
                if let Some(shared) = &slot {
                    let stamp = manager.with_write_pin(|m| shared.ready(m, &journal))?;
                    if Some(stamp) != review.stamp {
                        return Err(STALE.into());
                    }
                }
                review.validate(self, manager)?;
                job.current()?;
                let reply = review.dispatch(self, manager, &job, &mut journal, slot.as_mut())?;
                if let Some(slot) = &mut slot {
                    if matches!(
                        reply,
                        Reply::Record {
                            outcome: "verified",
                            ..
                        }
                    ) && slot
                        .settle_locked(self, manager, &journal, &job.stop, review.stamp, || {})
                        .is_err()
                    {
                        return Ok(Reply::Unknown { reason: UNKNOWN });
                    }
                }
                Ok(reply)
            }
            Request::Cancel {} => unreachable!(),
        }
    }

    fn verify(
        &self,
        manager: &Organizer,
        job: &Job<'_>,
        journal: &mut Journal,
        prior: Attempt,
        expected: Option<Stamp>,
    ) -> Result<Reply, String> {
        let mut slot = self.slot()?;
        let intent = &prior.intent;
        let check = |model: &crate::workspace::Workspace, journal: &Journal| {
            let pinned = model.snapshot().target.and_then(|i| model.entry(i));
            if pinned != Some(&intent.checkout) {
                return Err(STALE.into());
            }
            job.current()?;
            if let Some(slot) = &slot {
                let (stamp, state) = slot.stamp(model, journal)?;
                if Some(stamp) != expected || state == Reservation::PeerPending {
                    return Err(STALE.into());
                }
                if state == Reservation::OwnerPending {
                    slot.owned(self, model, journal, intent)?;
                    return Ok(true);
                }
                if prior.outcome.is_none() {
                    return Err(UNKNOWN.into());
                }
            }
            Ok(false)
        };
        let settling = manager.with_write_pin(|model| check(model, journal))?;
        let result = intent.evidence(self);
        let verified = manager.with_write_pin(|model| {
            if check(model, journal)? != settling
                || !matches!(journal.latest()?, Some(a) if a.intent == *intent && a.outcome == prior.outcome)
            {
                return Err(UNKNOWN.into());
            }
            let Ok(proof) = result else { return Ok(None) };
            if prior.outcome.as_ref().is_some_and(|r| r.proof != proof) {
                return Ok(None);
            }
            if settling {
                let Proof::Staged { index } = &proof else { return Err(UNKNOWN.into()) };
                if &preflight::index(&intent.checkout)? != index {
                    return Err(UNKNOWN.into());
                }
            }
            // Only owner verification may append a missing profile result.
            // Neither this save nor shared settlement invokes an executor.
            if prior.outcome.is_none() {
                journal.finish(
                    &intent.id,
                    &ResultRecord { id: intent.id.clone(), proof: proof.clone() },
                )?;
                self.history.recovered(&intent.id);
            }
            Ok(Some(proof))
        })?;
        let Some(proof) = verified else {
            return record(intent, None, None, true);
        };
        if settling {
            let gate = slot.as_mut().ok_or(UNKNOWN)?;
            if gate
                .settle_locked(self, manager, journal, &job.stop, expected, || {})
                .is_err()
            {
                return Ok(Reply::Unknown { reason: UNKNOWN });
            }
        }
        record(intent, Some(&proof), None, true)
    }
}

#[tauri::command]
pub async fn write_review(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: Request,
) -> Result<Reply, String> {
    let manager = host.manager(&window, &session)?;
    let writer = host.writer.clone();
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        match writer.handle(&manager, &view, &session, generation, request, |decision| {
            prompt::approve(&window, decision)
        }) {
            Ok(reply) => reply,
            Err(reason) if reason == UNKNOWN => Reply::Unknown { reason: UNKNOWN },
            Err(reason) => Reply::Blocked { reason },
        }
    })
    .await
    .map_err(|_| UNKNOWN.into())
}
