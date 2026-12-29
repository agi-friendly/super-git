//! Native, read-only inputs to a whole-file review. No Writer, journal,
//! confirmation token or execution method belongs to this observation.
// Only an isolated native test can ask to inspect identity and policy.
// No packaged role, including Writer Lab, exposes this observation.
#[cfg(test)]
pub(super) mod policy;

use super::{environment, guard, STALE};
use crate::{
    changes::{self, settings},
    organizer::Organizer,
    preview::{self, witness, Version},
    reader::{Checkout, Library, Repository},
    workspace::{DraftRequest, DraftView, Workspace},
};
use std::sync::atomic::{AtomicBool, Ordering};
use super_git_core::git::{
    local_commit::{self, stage, CommitInput, CommitScope},
    log,
};

pub(super) const INELIGIBLE: &str =
    "Cannot safely review these versions. Check the index, branch, locks and checkout settings.";
pub(super) const MESSAGE: &str =
    "Save or restore the draft for the current branch and HEAD before committing.";

// The same checkout can be pinned by two profiles with the same layout
// revision. Never resolve a message or publish a review in the other one.
pub(super) struct Pin {
    generation: String,
    revision: u64,
    pub id: usize,
    pub checkout: Checkout,
    draft: DraftView,
}

impl Pin {
    pub(super) fn capture(model: &mut Workspace) -> Result<Self, String> {
        let generation = model.verified_generation()?.to_owned();
        let layout = model.snapshot();
        let id = layout.target.ok_or(STALE)?;
        Ok(Self {
            generation,
            revision: layout.revision,
            id,
            checkout: model.entry(id).ok_or(STALE)?.clone(),
            // Before the worker sees Git, bind even the unavailable draft.
            // Resolve its branch and HEAD only against freshly read metadata.
            draft: model.draft(None, DraftRequest::Open {})?,
        })
    }

    fn same(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.revision == other.revision
            && self.id == other.id
            && self.checkout == other.checkout
            && self.draft.same_revision(&other.draft)
    }
}

pub(super) struct Observation {
    pub pin: Pin,
    pub selection: preview::Request,
    pub paths: Vec<String>,
    pub head: String,
    repo: Repository,
    bytes: witness::Witness,
    guard: guard::Guard,
    settings: [u8; 32],
}

pub(super) enum Comparison {
    Stage(stage::StagePreview),
    Commit(local_commit::CommitPreview, String),
}

fn current(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err(STALE.into());
    }
    Ok(())
}

pub(super) fn index(c: &Checkout) -> Result<String, String> {
    let digest = settings::preflight(c)?.ok_or(INELIGIBLE)?;
    if log::worktree_generation(&c.path, &c.git_dir).map_err(|_| STALE)? != c.member_id {
        return Err(STALE.into());
    }
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn status(pin: &Pin, expected: &str) -> Result<(Vec<log::FileChange>, String), String> {
    let c = &pin.checkout;
    let list = changes::workspace(c, pin.id, changes::Request::List {}, c.path.parent())?;
    let changes::Reply::List {
        snapshot,
        rows,
        head: Some(head),
        branch: Some(branch),
        ..
    } = list
    else {
        return Err(STALE.into());
    };
    if expected != snapshot || branch != c.branch {
        return Err(STALE.into());
    }
    Ok((rows, head))
}

impl Observation {
    pub(super) fn read(
        pin: Pin,
        selection: preview::Request,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        if selection.snapshot.len() != 64 || !(1..=128).contains(&selection.rows.len()) {
            return Err(STALE.into());
        }
        current(cancel)?;
        let c = &pin.checkout;
        // A replacement at the same path has no grant for a recursive
        // metadata inventory, even if that inventory would eventually fail.
        settings::verify_member(c)?;
        let settings = environment::review_settings()?;
        let guard = guard::capture(c)?;
        let index = index(c)?;
        let library = Library::checkout_bound(c, pin.id, c.path.parent()).map_err(|_| STALE)?;
        environment::verify_objects(&c.path, cancel)?;
        guard.recheck(c)?;
        let [repo] = <[_; 1]>::try_from(library.catalog()).map_err(|_| STALE)?;
        let (rows, head) = status(&pin, &selection.snapshot)?;
        if !repo.available
            || repo.id != pin.id
            || repo.identity != c.identity
            || repo.branch.as_ref() != Some(&c.branch)
            || repo.head.as_ref() != Some(&head)
            || guard.tip() != Some(&head)
            || library.location(pin.id)? != *c
        {
            return Err(STALE.into());
        }
        let paths = preview::selected(&selection, &rows)?;
        let bytes = witness::read(&c.path, &rows, selection.version, &paths)?;
        if bytes.index_hash() != index {
            return Err(STALE.into());
        }
        current(cancel)?;
        Ok(Self {
            pin,
            selection,
            paths,
            head,
            repo,
            bytes,
            guard,
            settings,
        })
    }

    pub(super) fn index_hash(&self) -> &str {
        self.bytes.index_hash()
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        self.pin.same(&other.pin) && self.settings == other.settings && self.bytes == other.bytes
    }

    pub(super) fn bind(&self, model: &mut Workspace) -> Result<DraftView, String> {
        if !self.pin.same(&Pin::capture(model)?) {
            return Err(STALE.into());
        }
        model.draft(Some(&self.repo), DraftRequest::Open {})
    }

    pub(super) fn verify_target(&self) -> Result<(), String> {
        let c = &self.pin.checkout;
        if self.settings != environment::review_settings()? || self.index_hash() != index(c)? {
            return Err(STALE.into());
        }
        self.guard.recheck(c)
    }

    // Even an unchanged MM row can hide a same-size rewrite. Confirm both
    // content and status again, including excluded edits and new paths.
    fn verify_contents(&self, cancel: &AtomicBool) -> Result<(), String> {
        current(cancel)?;
        self.verify_target()?;
        let c = &self.pin.checkout;
        environment::verify_objects(&c.path, cancel)?;
        let (rows, head) = status(&self.pin, &self.selection.snapshot)?;
        if head != self.head
            || witness::read(&c.path, &rows, self.selection.version, &self.paths)? != self.bytes
        {
            return Err(STALE.into());
        }
        self.verify_target()?;
        current(cancel)
    }

    pub(super) fn compare(
        &self,
        manager: &Organizer,
        work_id: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Comparison, String> {
        current(cancel)?;
        let draft = manager.with_review_pin(|m| self.bind(m))?;
        self.verify_target()?;
        let c = &self.pin.checkout;
        let result = match self.selection.version {
            Version::Working => {
                let plan = stage::preview(&stage_input(c, &self.head, &self.paths))
                    .map_err(|_| INELIGIBLE)?;
                let r = &plan.review;
                if !r.blockers.is_empty()
                    || r.paths != self.paths
                    || r.patch.is_empty()
                    || !r.matches_source_index(self.index_hash())
                    || r.head != self.head
                    || r.branch != c.branch
                {
                    return Err(INELIGIBLE.into());
                }
                Comparison::Stage(plan)
            }
            Version::Staged => {
                let message = draft.review_message()?.ok_or(MESSAGE)?;
                let plan = local_commit::preview(&commit_input(
                    c,
                    &self.head,
                    &self.paths,
                    message,
                    work_id,
                ))
                .map_err(|_| INELIGIBLE)?;
                let r = &plan.review;
                if !r.blockers.is_empty()
                    || r.staged_paths != self.paths
                    || r.staged_diff.is_empty()
                    || r.head != self.head
                    || r.branch != c.branch
                    || r.author.is_empty()
                    || r.committer.is_empty()
                    || r.index_hash != self.index_hash()
                {
                    return Err(INELIGIBLE.into());
                }
                Comparison::Commit(plan, message.to_owned())
            }
        };
        self.verify_contents(cancel)?;
        manager.with_review_pin(|m| self.bind(m))?;
        current(cancel)?;
        Ok(result)
    }
}

pub(super) fn stage_input(c: &Checkout, head: &str, paths: &[String]) -> stage::StageInput {
    stage::StageInput {
        path: c.path.clone(),
        git_dir: c.git_dir.clone(),
        family: c.family.clone(),
        instance: c.instance.clone(),
        member_id: c.member_id.clone(),
        head: head.to_owned(),
        branch: c.branch.clone(),
        selected: paths.to_vec(),
    }
}

pub(super) fn commit_input(
    c: &Checkout,
    head: &str,
    paths: &[String],
    message: &str,
    work_id: Option<&str>,
) -> CommitInput {
    CommitInput {
        path: c.path.clone(),
        git_dir: c.git_dir.clone(),
        family: c.family.clone(),
        instance: c.instance.clone(),
        member_id: c.member_id.clone(),
        head: head.to_owned(),
        branch: c.branch.clone(),
        selected: paths.to_vec(),
        scope: CommitScope::Selected,
        work_id: work_id.map(str::to_owned),
        message: message.into(),
    }
}
