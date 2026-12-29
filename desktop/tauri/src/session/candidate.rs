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
    rows: Vec<super_git_core::git::log::FileChange>,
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
            rows: rows.clone(),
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
            || row >= self.rows.len()
            || self.profile != model.verified_generation()?
            || self.saved != model.draft(None, DraftRequest::Open {})?.revision_proof()
        {
            return Err(CANCELED.into());
        }
        Ok(())
    }

    fn check_request(
        &self,
        model: &mut Workspace,
        revision: u64,
        pin: &Repository,
        request: &changes::Request,
    ) -> Result<(), String> {
        let (snapshot, row) = match request {
            changes::Request::Candidate { snapshot, row } => (snapshot, *row),
            changes::Request::Working { snapshot, rows } => {
                changes::working_selection(&self.rows, rows)?;
                (snapshot, rows[0])
            }
            _ => return Err(CANCELED.into()),
        };
        self.check(model, revision, pin, snapshot, row)
    }

    fn working(&self, expected: &[usize], data: changes::Reply) -> Result<changes::Reply, String> {
        let changes::Reply::Working {
            snapshot,
            rows,
            head,
            branch,
            files,
        } = &data
        else {
            return Err(CANCELED.into());
        };
        // The child must return exactly the displayed rows, in the chosen
        // order, including the old staged patch for every replacement.
        if *snapshot != self.snapshot
            || rows != expected
            || files.len() != expected.len()
            || self.head.as_ref() != Some(head)
            || self.branch.as_ref() != Some(branch)
        {
            return Err(CANCELED.into());
        }
        for (&row, file) in rows.iter().zip(files) {
            let listed = self.rows.get(row).ok_or(CANCELED)?;
            if listed.path != file.path
                || (listed.index == 'M') != file.staged_patch.is_some()
                || file.patch.is_empty()
                || file.staged_patch.as_ref().is_some_and(String::is_empty)
            {
                return Err(CANCELED.into());
            }
        }
        data.bounded()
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
    pub(super) fn review_contents(
        &self,
        manager: &Organizer,
        key: &str,
        (revision, pin): (u64, ReadGrant),
        job: Job,
        request: changes::Request,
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
                .check_request(model, revision, &pin.repo, &request)
        })?;
        let result = worker::changes(&pin.source, request.clone(), &job.cancel);
        manager.with_content_pin(revision, &pin, |model| {
            let mut window = self.review_state(key)?;
            window.changes.complete(&job)?;
            let list = window.candidate_list.as_ref().ok_or(CANCELED)?;
            list.check_request(model, revision, &pin.repo, &request)?;
            match request {
                changes::Request::Candidate { row, .. } => {
                    list.finish(model, &pin.repo, row, result?)
                }
                changes::Request::Working { rows, .. } => list.working(&rows, result?),
                _ => Err(CANCELED.into()),
            }
        })
    }
}

#[cfg(test)]
mod tests;
