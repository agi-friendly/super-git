//! The paired harness has one physical Stage target. Both profiles must
//! consult the same ledger. A newer reservation always retires old reviews,
//! even when the intervening action demonstrably never reached Git.
use super::*;
use crate::writer::journal::{Attempt, ResultRecord};
use std::path::PathBuf;
use super_git_core::git::log::worktree_generation;

// One header and one binding, then at most eight complete pairs of events.
// Reserve the terminal frame before admitting a new attempt.
pub(super) const RECORDS: usize = 2 + 8 * 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::writer) struct Stamp {
    seal: Key,
    revision: u64,
}

impl Stamp {
    pub(super) fn at_revision(self, revision: u64) -> bool {
        self.revision == revision
    }
}

pub(in crate::writer) struct Pair {
    dir: PathBuf,
    member: Key,
    seed: Key,
}

pub(super) fn checkout_key(path: &Path, admin: &Path, generation: &str) -> Check<Key> {
    hash(("stage-pair.v1", path, admin, generation))
}

impl Pair {
    pub(in crate::writer) fn open(
        profile: &Path,
        check: bool,
        fresh: bool,
    ) -> Check<Option<(Self, Slot)>> {
        if !environment::paired_profile(profile, check)? {
            return Ok(None);
        }
        let root = profile.parent().ok_or(INVALID)?;
        let dir = root.join("shared");
        let path = root.join("repos/Atlas");
        let admin = path.join(".git");
        let generation = worktree_generation(&path, &admin).map_err(|_| INVALID)?;
        let member = checkout_key(&path, &admin, &generation)?;
        let slot = if fresh && profile == root.join("profile") {
            let slot = Slot::create(&dir, member, true)?;
            super::super::private_directory(root)?
                .sync_all()
                .map_err(|_| SAVE)?;
            slot
        } else {
            Slot::open(&dir, member, true)?
        };
        let seed = slot.files.seed()?;
        Ok(Some((Self { dir, member, seed }, slot)))
    }

    pub(in crate::writer) fn lock(&self, writer: &Writer) -> Check<Slot> {
        if !environment::paired_profile(&writer.profile, writer.check)? {
            return Err(INVALID.into());
        }
        let slot = Slot::open(&self.dir, self.member, true)?;
        if slot.files.seed()? != self.seed {
            return Err(INVALID.into());
        }
        Ok(slot)
    }
}

impl Slot {
    pub(in crate::writer) fn verify_enrollment(&self) -> Check<()> {
        self.current().map(drop)
    }

    // The peer never reads another profile. Match its own latest local
    // seal against the most recent reservation by this owner instead.
    fn check_tail(&self, model: &Workspace, journal: &Journal) -> Check<()> {
        let owner = owner_key(model, journal)?;
        let (head, events) = read(&self.files, self.member, true)?;
        if head != self.head {
            return Err(STALE.into());
        }
        let mut latest = None;
        for parts in events[1..].chunks(2) {
            let Entry::Reserved {
                owner: issued,
                begin,
                ..
            } = &parts[0]
            else {
                return Err(INVALID.into());
            };
            if issued != &owner {
                continue;
            }
            latest = Some(match parts.get(1) {
                Some(Entry::Settled { finish } | Entry::Released { finish }) => *finish,
                None => match journal.latest()?.ok_or(PENDING)?.outcome {
                    None => *begin,
                    Some(done) => seal(*begin, &line(Record::Finish(done))?),
                },
                _ => return Err(INVALID.into()),
            });
        }
        if latest != journal.latest()?.map(|_| journal.head) {
            return Err(STALE.into());
        }
        Ok(())
    }

    pub(in crate::writer) fn stamp(
        &self,
        model: &Workspace,
        journal: &Journal,
    ) -> Check<(Stamp, State)> {
        let state = self.state(model, journal)?;
        self.check_tail(model, journal)?;
        Ok((
            Stamp {
                seal: self.head,
                revision: model.snapshot().revision,
            },
            state,
        ))
    }

    pub(in crate::writer) fn ready(&self, model: &Workspace, journal: &Journal) -> Check<Stamp> {
        let (stamp, state) = self.stamp(model, journal)?;
        if !matches!(state, State::Empty | State::Spent) {
            return Err(PENDING.into());
        }
        let (_, events) = read(&self.files, self.member, true)?;
        if events.len() + 3 > RECORDS {
            return Err(super::super::FULL.into());
        }
        Ok(stamp)
    }

    pub(in crate::writer) fn start(
        &mut self,
        writer: &Writer,
        model: &Workspace,
        journal: &Journal,
        intent: &Intent,
        stamp: Stamp,
    ) -> Check<()> {
        if stamp != self.ready(model, journal)? || writer.check {
            return Err(STALE.into());
        }
        self.reserve_locked(writer, model, journal, intent)
    }

    // Only the original local Begin may cross into verification or dispatch.
    // Foreign profiles and a reservation without the matching local row stop.
    pub(in crate::writer) fn owned(
        &self,
        writer: &Writer,
        model: &Workspace,
        journal: &Journal,
        intent: &Intent,
    ) -> Check<()> {
        if self.state(model, journal)? != State::OwnerPending
            || journal.latest()?.is_none_or(|a| a.intent != *intent)
        {
            return Err(PENDING.into());
        }
        self.check_tail(model, journal)?;
        let Entry::Reserved { policy, .. } = self.current()? else {
            return Err(STALE.into());
        };
        if observation(model, writer, intent)?.1 != policy {
            return Err(STALE.into());
        }
        Ok(())
    }

    // Called exclusively by the pre-dispatch branch of the live Stage
    // transaction. A missing receipt or unchanged index is never enough.
    pub(in crate::writer) fn release_unstarted(
        &mut self,
        writer: &Writer,
        model: &Workspace,
        journal: &Journal,
        intent: &Intent,
    ) -> Check<()> {
        self.owned(writer, model, journal, intent)?;
        let Some(Attempt {
            outcome:
                Some(ResultRecord {
                    id,
                    proof: Proof::NotApplied,
                }),
            ..
        }) = journal.latest()?
        else {
            return Err(PENDING.into());
        };
        if id != intent.id || preflight::index(&intent.checkout)? != intent.index {
            return Err(STALE.into());
        }
        let dir = intent.checkout.git_dir.join("super-git-stage");
        for suffix in ["issued", "json"] {
            let path = dir.join(format!("attempt-{id}.{suffix}"));
            if !matches!(std::fs::symlink_metadata(path), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err(STALE.into());
            }
        }
        self.append(Entry::Released {
            finish: journal.head,
        })
    }
}
