//! One disposable checkout, two profiles, one in-flight installation.
//! Sharing evidence gives neither profile authority to dispatch or retry Git.
//! The original one-shot fixture and the paired approval harness use the
//! same reserve and receipt checks, with distinct enrollment rules.
mod paired;
use super::{contents, seal, Files, Journal, Record, HEADER, INVALID, PENDING, SAVE, STALE};
use crate::{
    workspace::Workspace,
    writer::{
        environment, guard, history, preflight, Checkout, Intent, Kind, Organizer, Proof, Writer,
    },
};
pub(in crate::writer) use paired::{Pair, Stamp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::DirBuilder,
    os::unix::fs::DirBuilderExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use super_git_core::git::log::read_member_generation;

type Key = [u8; 32];
type Check<T> = Result<T, String>;

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
enum Entry {
    Bound { member: Key },
    Reserved { owner: Key, begin: Key, policy: Key },
    Settled { finish: Key },
    Released { finish: Key },
}

#[derive(Debug, PartialEq)]
pub(in crate::writer) enum State {
    Empty,
    OwnerPending,
    PeerPending,
    // The previous reservation is closed. Its approval is never reusable.
    Spent,
}

pub(in crate::writer) struct Slot {
    files: Files,
    paired: bool,
    member: Key,
    head: Key,
}

fn hash(data: impl Serialize) -> Check<Key> {
    Ok(Sha256::digest(serde_json::to_vec(&data).map_err(|_| INVALID)?).into())
}

fn line(data: impl Serialize) -> Check<Vec<u8>> {
    let mut bytes = serde_json::to_vec(&data).map_err(|_| INVALID)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
fn fixed_slot(dir: &Path, c: &Checkout) -> Check<()> {
    let scratch = std::env::current_dir().map_err(|_| INVALID)?;
    let base = scratch.parent().ok_or(INVALID)?;
    if !scratch.ends_with("run-pair")
        || !base
            .parent()
            .is_some_and(|p| p.ends_with("writer-lab/organizer/v1"))
        || dir.as_os_str() != base.join("shared").as_os_str()
        || c.path.as_os_str() != base.join("repos/Atlas").as_os_str()
    {
        return Err(INVALID.into());
    }
    Ok(())
}

fn member_key(c: &Checkout, paired: bool) -> Check<Key> {
    // A tip, branch, index or draft change must not select a different lock.
    // A new instance at the same path cannot inherit the old enrollment.
    if !c.main || c.scope.is_some() || c.git_dir.as_os_str() != c.path.join(".git").as_os_str() {
        return Err(INVALID.into());
    }
    if super_git_core::git::log::worktree_generation(&c.path, &c.git_dir).map_err(|_| STALE)?
        != c.member_id
    {
        return Err(STALE.into());
    }
    if paired {
        return paired::checkout_key(&c.path, &c.git_dir, &c.member_id);
    }
    hash((
        "stage-slot.v1",
        &c.path,
        &c.git_dir,
        &c.family,
        &c.instance,
        &c.member_id,
    ))
}

fn owner_key(model: &Workspace, journal: &Journal) -> Check<Key> {
    let generation = model.verified_generation()?;
    let path = &journal.files.profile;
    if read_member_generation(path, path).map_err(|_| INVALID)? != generation {
        return Err(STALE.into());
    }
    journal.verified()?;
    hash(("stage-owner.v1", generation, journal.files.seed()?))
}

fn observation(model: &Workspace, writer: &Writer, intent: &Intent) -> Check<(u64, Key, String)> {
    let checkout = &intent.checkout;
    let pin = model.snapshot();
    if intent.action != Kind::Stage || pin.target.and_then(|i| model.entry(i)) != Some(checkout) {
        return Err(STALE.into());
    }
    super::super::validate_location(&writer.profile, checkout)?;
    let settings = environment::context(&writer.profile, writer.check)?;
    crate::changes::settings::verify_member(checkout)?;
    let held = guard::capture(checkout)?;
    if held.tip() != Some(&intent.head) {
        return Err(STALE.into());
    }
    let index = preflight::index(checkout)?;
    held.recheck(checkout)?;
    Ok((
        pin.revision,
        hash((settings, held.config_digest()?))?,
        index,
    ))
}

impl Slot {
    #[cfg(test)]
    pub(in crate::writer) fn provision(dir: &Path, c: &Checkout) -> Check<()> {
        fixed_slot(dir, c)?;
        Self::create(dir, member_key(c, false)?, false).map(drop)
    }

    fn create(dir: &Path, member: Key, paired: bool) -> Check<Self> {
        DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|_| INVALID)?;
        let files = Files::open(dir, true)?;
        files.records.try_lock().map_err(|_| PENDING)?;
        let head = seal(files.seed()?, HEADER);
        let mut slot = Self {
            paired,
            files,
            member,
            head,
        };
        slot.append(Entry::Bound { member })?;
        slot.files.dir.sync_all().map_err(|_| SAVE)?;
        Ok(slot)
    }

    #[cfg(test)]
    pub(in crate::writer) fn acquire(dir: &Path, c: &Checkout) -> Check<Self> {
        fixed_slot(dir, c)?;
        Self::open(dir, member_key(c, false)?, false)
    }

    fn open(dir: &Path, member: Key, paired: bool) -> Check<Self> {
        // Only explicit provisioning creates files. Never bootstrap on a
        // failed lookup or fall back to the caller's own profile lock.
        let files = Files::open(dir, false)?;
        files.records.try_lock().map_err(|_| PENDING)?;
        let (head, _) = read(&files, member, paired)?;
        Ok(Self {
            paired,
            files,
            member,
            head,
        })
    }

    fn append(&mut self, entry: Entry) -> Check<()> {
        let data = line(entry)?;
        let head = seal(self.head, &data);
        self.files.persist(&data, &head)?;
        if read(&self.files, self.member, self.paired)?.0 != head {
            return Err(SAVE.into());
        }
        self.head = head;
        Ok(())
    }

    fn current(&self) -> Check<Entry> {
        let (head, mut events) = read(&self.files, self.member, self.paired)?;
        if head != self.head {
            return Err(STALE.into());
        }
        events.pop().ok_or_else(|| INVALID.into())
    }

    pub(in crate::writer) fn state(&self, model: &Workspace, journal: &Journal) -> Check<State> {
        let owner = owner_key(model, journal)?;
        let pin = model
            .snapshot()
            .target
            .and_then(|id| model.entry(id))
            .ok_or(STALE)?;
        if member_key(pin, self.paired)? != self.member {
            return Err(STALE.into());
        }
        match self.current()? {
            Entry::Bound { .. } if journal.latest()?.is_none() => Ok(State::Empty),
            Entry::Bound { .. } => Err(STALE.into()),
            Entry::Reserved { owner: origin, .. } if origin != owner => Ok(State::PeerPending),
            Entry::Reserved { begin, .. } => {
                // A reservation alone proves neither dispatch nor outcome.
                // Only the owner's matching journal tail can be inspected.
                let latest = journal.latest()?.ok_or(PENDING)?;
                let expected = match latest.outcome {
                    Some(result) => seal(begin, &line(Record::Finish(result))?),
                    None => begin,
                };
                if expected != journal.head || &latest.intent.checkout != pin {
                    return Err(STALE.into());
                }
                Ok(State::OwnerPending)
            }
            Entry::Settled { .. } | Entry::Released { .. } => Ok(State::Spent),
        }
    }

    // Called before the real lab's journal.begin in this experiment. Bind
    // the exact *next* seal, including the native UUID, plan, paths, previous
    // index and physical checkout. Nothing stored here is a renderer token.
    #[cfg(test)]
    pub(in crate::writer) fn reserve(
        &mut self,
        writer: &Writer,
        manager: &Organizer,
        intent: &Intent,
    ) -> Check<()> {
        let journal = writer.journal.try_lock().map_err(|_| PENDING)?;
        manager.with_write_pin(|model| {
            if self.state(model, &journal)? != State::Empty {
                return Err(PENDING.into());
            }
            self.reserve_locked(writer, model, &journal, intent)
        })
    }

    fn reserve_locked(
        &mut self,
        writer: &Writer,
        model: &Workspace,
        journal: &Journal,
        intent: &Intent,
    ) -> Check<()> {
        let (_, policy, index) = observation(model, writer, intent)?;
        if index != intent.index || member_key(&intent.checkout, self.paired)? != self.member {
            return Err(STALE.into());
        }
        let owner = owner_key(model, journal)?;
        let begin = seal(
            journal.head,
            &line(Record::Begin(Box::new(intent.clone())))?,
        );
        self.append(Entry::Reserved {
            owner,
            begin,
            policy,
        })
    }

    #[cfg(test)]
    pub(in crate::writer) fn settle(
        &mut self,
        writer: &Writer,
        manager: &Organizer,
        cancel: &AtomicBool,
        before_publish: impl FnOnce(),
    ) -> Check<()> {
        let journal = writer.journal.try_lock().map_err(|_| PENDING)?;
        self.settle_locked(writer, manager, &journal, cancel, None, before_publish)
    }

    // Never reacquire the writer's journal from within its dispatcher.
    // The expensive evidence check must not hold the model lock.
    pub(in crate::writer) fn settle_locked(
        &mut self,
        writer: &Writer,
        manager: &Organizer,
        journal: &Journal,
        cancel: &AtomicBool,
        requested: Option<Stamp>,
        before_publish: impl FnOnce(),
    ) -> Check<()> {
        let attempt = journal.latest()?.ok_or(STALE)?;
        let result = attempt.outcome.as_ref().ok_or(PENDING)?;
        let Proof::Staged { index } = &result.proof else {
            return Err(STALE.into());
        };
        let intent = &attempt.intent;
        let check = |slot: &Slot, model: &Workspace| -> Check<u64> {
            let Entry::Reserved {
                owner,
                begin,
                policy,
            } = slot.current()?
            else {
                return Err(STALE.into());
            };
            if cancel.load(Ordering::Acquire)
                || owner_key(model, journal)? != owner
                || member_key(&intent.checkout, slot.paired)? != slot.member
                || intent.id != result.id
                || seal(begin, &line(Record::Finish(result.clone()))?) != journal.head
            {
                return Err(STALE.into());
            }
            let (revision, current, live) = observation(model, writer, intent)?;
            if current != policy
                || &live != index
                || (slot.paired && requested.is_none_or(|stamp| !stamp.at_revision(revision)))
            {
                return Err(STALE.into());
            }
            Ok(revision)
        };
        let revision = manager.with_write_pin(|model| check(self, model))?;
        if !matches!(
            history::inspect_record(writer, manager, &attempt, cancel)?,
            history::Evidence::Stage
        ) {
            return Err(STALE.into());
        }
        before_publish();
        // A lock, changed policy or damaged object may have appeared during
        // verification. Never hold the model mutex across a full store check.
        manager.with_write_pin(|model| {
            if check(self, model)? != revision {
                return Err(STALE.into());
            }
            Ok(())
        })?;
        environment::verify_objects(&intent.checkout.path, cancel)?;
        manager.with_write_pin(|model| {
            if check(self, model)? != revision {
                return Err(STALE.into());
            }
            // A matching journal alone cannot certify an installation. Recheck
            // the actual receipt, issued claim, backup and live index at release.
            let input = preflight::stage_input(&intent.checkout, &intent.head, &intent.paths);
            let verified = super_git_core::git::local_commit::stage::reconcile_attempt(
                &input,
                &intent.plan,
                &intent.id,
            )
            .map_err(|_| STALE)?;
            if verified.previous_index != intent.index
                || verified.staged_index != *index
                || verified.paths != intent.paths
                || verified.plan_id != intent.plan
                || check(self, model)? != revision
            {
                return Err(STALE.into());
            }
            self.append(Entry::Settled {
                finish: journal.head,
            })
        })
    }
}

fn read(files: &Files, member: Key, paired: bool) -> Check<(Key, Vec<Entry>)> {
    let before = files.verify_paths()?;
    let bytes = contents(&files.records, before[0].len, 8192)?;
    let limit = if paired { paired::RECORDS } else { 4 };
    let seals = contents(&files.seals, before[1].len, limit * 32)?;
    if !bytes.ends_with(b"\n") || !bytes.starts_with(HEADER) {
        return Err(INVALID.into());
    }
    let mut head = files.seed()?;
    let mut hashes = seals.chunks(32);
    let mut events = Vec::new();
    for (i, data) in bytes.split_inclusive(|c| *c == b'\n').enumerate() {
        head = seal(head, data);
        if hashes.next() != Some(head.as_slice()) {
            return Err(INVALID.into());
        }
        if i == 0 {
            continue;
        }
        let event: Entry = serde_json::from_slice(data).map_err(|_| INVALID)?;
        match (&event, i) {
            (Entry::Bound { member: original }, 1) if *original == member => (),
            (Entry::Reserved { .. }, n) if n >= 2 && n % 2 == 0 => (),
            (Entry::Settled { .. }, n) if n >= 3 && n % 2 == 1 => (),
            (Entry::Released { .. }, n) if paired && n >= 3 && n % 2 == 1 => (),
            _ => return Err(INVALID.into()),
        }
        events.push(event);
    }
    if events.is_empty() || hashes.next().is_some() || files.verify_paths()? != before {
        return Err(INVALID.into());
    }
    Ok((head, events))
}
