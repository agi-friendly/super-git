//! A displayed list belongs to this window, layout and exact Work Target.
//! Switching to another checkout and back invalidates it even at the same SHA.
use super::{View, CANCELED};
use crate::{
    changes::{Reply, Request},
    organizer::Organizer,
    reader::Checkout,
    sealed_changes::{observe, STALE},
    worker::Source,
};
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use super_git_core::git::log::{working_diff::Side, FileChange};

#[derive(Clone)]
pub(super) struct List {
    ticket: String,
    revision: u64,
    id: usize,
    identity: String,
    rows: Vec<FileChange>,
}

impl List {
    fn new(revision: u64, id: usize, checkout: &Checkout, rows: Vec<FileChange>) -> Self {
        let ticket = Sha256::new()
            .chain_update(b"super-git.work-changes.list.v1")
            .chain_update(uuid::Uuid::new_v4().as_bytes())
            .chain_update(checkout.identity.as_bytes())
            .finalize();
        Self {
            ticket: format!("{ticket:x}"),
            revision,
            id,
            identity: checkout.identity.clone(),
            rows,
        }
    }

    fn matches(&self, revision: u64, id: usize, identity: &str, ticket: &str) -> bool {
        self.revision == revision
            && self.id == id
            && self.identity == identity
            && self.ticket == ticket
    }
}

impl View {
    pub fn sealed_changes(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: Request,
    ) -> Result<Reply, String> {
        if !manager.practice() {
            return Err(STALE.into());
        }
        let layout = manager.snapshot()?;
        let revision = layout.revision;
        let id = layout.target.ok_or(STALE)?;
        let pin = manager.grant(id)?;
        let Source::Member { checkout, .. } = &pin.source else {
            return Err(STALE.into());
        };
        let (job, previous) = {
            let mut window = self.review_state(key)?;
            let job = window.changes.reserve(generation, &self.pending)?;
            let previous = match &request {
                Request::List {} => {
                    window.sealed_list = None;
                    None
                }
                Request::Diff { snapshot, .. } => Some(
                    window
                        .sealed_list
                        .as_ref()
                        .filter(|list| list.matches(revision, id, &checkout.identity, snapshot))
                        .ok_or(STALE)?
                        .clone(),
                ),
                Request::Staged { .. } | Request::Candidate { .. } | Request::Working { .. } => {
                    return Err(STALE.into())
                }
            };
            (job, previous)
        };
        let _slot = self.worker.lock().map_err(|_| CANCELED)?;
        if job.cancel.load(Ordering::Acquire) {
            return Err(CANCELED.into());
        }
        let check = |model: &crate::workspace::Workspace| -> Result<(), String> {
            model.verify_current()?;
            if model.snapshot().target != Some(id) || model.entry(id) != Some(checkout.as_ref()) {
                return Err(STALE.into());
            }
            Ok(())
        };
        manager.with_layout(revision, |model| check(model))?;
        let result = observe(
            &pin.source,
            &job.cancel,
            |entry, id, observed| match request {
                Request::List {} => {
                    let rows = observed.changes.iter().map(|c| c.file.clone()).collect();
                    let list = List::new(revision, id, entry, rows);
                    let reply = Reply::List {
                        name: entry.name.clone(),
                        branch: Some(entry.branch.clone()),
                        head: Some(observed.head.clone()),
                        snapshot: list.ticket.clone(),
                        rows: list.rows.clone(),
                    };
                    Ok((reply, Some(list)))
                }
                Request::Diff {
                    snapshot,
                    row,
                    side,
                } => {
                    let change = observed.changes.get(row).ok_or(STALE)?;
                    if previous.as_ref().and_then(|list| list.rows.get(row)) != Some(&change.file) {
                        return Err(STALE.into());
                    }
                    let patch = match side {
                        Side::Staged => &change.staged,
                        Side::Unstaged => &change.unstaged,
                    }
                    .clone()
                    .ok_or(STALE)?;
                    Ok((
                        Reply::Diff {
                            snapshot,
                            row,
                            side,
                            patch,
                        },
                        None,
                    ))
                }
                Request::Staged { .. } | Request::Candidate { .. } | Request::Working { .. } => {
                    Err(STALE.into())
                }
            },
        );
        // Match the existing Organizer -> window lock order. A dismissed
        // panel, changed profile or newer generation cannot publish here.
        manager.with_layout(revision, |model| {
            check(model)?;
            let mut window = self.review_state(key)?;
            window.changes.complete(&job)?;
            let (reply, list) = result.inspect_err(|_| {
                // A failed file or identity proof must not remain reusable.
                window.sealed_list = None;
            })?;
            if let Some(list) = list {
                window.sealed_list = Some(list);
            } else if window.sealed_list.as_ref().map(|list| &list.ticket)
                != previous.as_ref().map(|list| &list.ticket)
            {
                return Err(STALE.into());
            }
            reply.bounded()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Panel;

    fn list() -> List {
        List {
            ticket: "previous".into(),
            id: 0,
            revision: 2,
            identity: "harbor".into(),
            rows: vec![],
        }
    }

    #[test]
    fn a_matching_sha_alone_cannot_transfer_a_comparison() {
        let list = list();
        assert!(list.matches(2, 0, "harbor", "previous"));
        assert!(!list.matches(2, 1, "harbor", "previous"));
        assert!(!list.matches(2, 0, "meadow", "previous"));
        assert!(!list.matches(3, 0, "harbor", "previous"));
        assert!(!list.matches(2, 0, "harbor", "other"));
    }

    #[test]
    fn close_or_repin_revokes_the_list_but_a_late_cancel_cannot_revoke_a_newer_list() {
        let view = View::default();
        let key = view.begin().unwrap();
        let job = {
            let mut window = view.review_state(&key).unwrap();
            window.sealed_list = Some(list());
            window.changes.reserve(3, &view.pending).unwrap()
        };
        view.stop_review(&key, 2, Panel::Sealed).unwrap();
        assert!(view.review_state(&key).unwrap().sealed_list.is_some());
        view.stop_review(&key, 4, Panel::Sealed).unwrap();
        assert!(job.cancel.load(Ordering::Acquire));
        {
            let mut state = view.review_state(&key).unwrap();
            assert!(state.sealed_list.is_none());
            assert!(state.changes.complete(&job).is_err());
            state.sealed_list = Some(list());
        }
        view.unpin();
        assert!(view.review_state(&key).unwrap().sealed_list.is_none());
        view.review_state(&key).unwrap().sealed_list = Some(list());
        let next = view.begin().unwrap();
        assert_ne!(key, next);
        assert!(view.review_state(&key).is_err());
        assert!(view.review_state(&next).unwrap().sealed_list.is_none());
    }
}
