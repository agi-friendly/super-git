//! Read-only, window-local evidence. No plan or execution ticket is issued.
//! Keep draft bytes in the host and revoke the observation on a new list.
use super::{inspector::Job, *};
use crate::{
    changes::{self, candidate::Assessment},
    organizer::{Organizer, ReadGrant},
    workspace::{DraftRequest, Workspace},
};

pub(super) struct CandidateList {
    profile: String,
    revision: u64,
    target: usize,
    identity: String,
    saved: String,
    snapshot: String,
    head: Option<String>,
    branch: Option<String>,
    count: usize,
}

impl CandidateList {
    pub(super) fn remember(
        model: &mut Workspace,
        revision: u64,
        pin: &Repository,
        list: &changes::Reply,
    ) -> Result<Self, String> {
        let changes::Reply::List {
            snapshot,
            head,
            branch,
            rows,
            ..
        } = list
        else {
            return Err(CANCELED.into());
        };
        Ok(Self {
            profile: model.verified_generation()?.to_owned(),
            revision,
            target: pin.id,
            identity: pin.identity.clone(),
            saved: model
                .draft(None, DraftRequest::Open {})?
                .revision_proof()
                .to_owned(),
            snapshot: snapshot.clone(),
            head: head.clone(),
            branch: branch.clone(),
            count: rows.len(),
        })
    }

    fn check(
        &self,
        model: &mut Workspace,
        revision: u64,
        pin: &Repository,
        snapshot: &str,
        row: usize,
    ) -> Result<(), String> {
        if self.revision != revision
            || self.target != pin.id
            || self.identity != pin.identity
            || snapshot != self.snapshot
            || row >= self.count
            || self.profile != model.verified_generation()?
            || self.saved != model.draft(None, DraftRequest::Open {})?.revision_proof()
        {
            return Err(CANCELED.into());
        }
        Ok(())
    }

    fn finish(
        &self,
        model: &mut Workspace,
        pin: &Repository,
        expected: usize,
        mut data: changes::Reply,
    ) -> Result<changes::Reply, String> {
        let changes::Reply::Candidate {
            row,
            snapshot,
            head,
            branch,
            assessment,
            message,
        } = &mut data
        else {
            return Err(CANCELED.into());
        };
        if *row != expected
            || *snapshot != self.snapshot
            || *head != self.head
            || *branch != self.branch
            || message.is_some()
        {
            return Err(CANCELED.into());
        }
        if matches!(assessment, Assessment::Limited { .. }) {
            let observed = Repository {
                head: head.clone(),
                branch: branch.clone(),
                ..pin.clone()
            };
            let current = model.draft(Some(&observed), DraftRequest::Open {})?;
            *message = assessment.attach_message(&current);
        }
        data.bounded()
    }
}

impl View {
    pub(super) fn candidate(
        &self,
        manager: &Organizer,
        key: &str,
        (revision, pin): (u64, ReadGrant),
        job: Job,
        snapshot: String,
        row: usize,
    ) -> Result<changes::Reply, String> {
        manager.with_content_pin(revision, &pin, |model| {
            let window = self.review_state(key)?;
            if job.cancel.load(Ordering::Acquire) {
                return Err(CANCELED.into());
            }
            window
                .candidate_list
                .as_ref()
                .ok_or(CANCELED)?
                .check(model, revision, &pin.repo, &snapshot, row)
        })?;
        let request = changes::Request::Candidate {
            snapshot: snapshot.clone(),
            row,
        };
        let result = worker::changes(&pin.source, request, &job.cancel);
        manager.with_content_pin(revision, &pin, |model| {
            let mut window = self.review_state(key)?;
            window.changes.complete(&job)?;
            let list = window.candidate_list.as_ref().ok_or(CANCELED)?;
            list.check(model, revision, &pin.repo, &snapshot, row)?;
            list.finish(model, &pin.repo, row, result?)
        })
    }
}

#[cfg(test)]
mod tests;
