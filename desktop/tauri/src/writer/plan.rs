//! All authority is reconstructed from the native pin and its saved draft.
//! Selection numbers refer to one observed list, never to caller-supplied paths.
use super::*;
use crate::{
    changes::{self, settings},
    preview::{self, witness, Version},
    reader::{Library, Repository},
    workspace::{DraftRequest, DraftView, Workspace},
};
use super_git_core::git::{
    local_commit::{self, stage, CommitInput, CommitScope, ReconcileInput},
    log,
};

const INELIGIBLE: &str =
    "Cannot safely review these versions. Check the index, branch, locks and checkout settings.";
const MESSAGE: &str =
    "Save or restore the draft for the current branch and HEAD before committing.";
const LIMIT: &str = "Choose a smaller review with ordinary text paths and no hidden characters.";

struct Selection {
    action: Kind,
    rows: Vec<usize>,
    snapshot: String,
}

pub(super) struct Review {
    pub intent: Intent,
    pub preview: Preview,
    selection: Selection,
    revision: u64,
    repo: Repository,
    draft: DraftView,
    bytes: witness::Witness,
    guard: guard::Guard,
    settings: [u8; 32],
    issued: Instant,
}

fn target(workspace: &Workspace) -> Result<(u64, usize, Checkout), String> {
    let snap = workspace.snapshot();
    let id = snap.target.ok_or(STALE)?;
    Ok((snap.revision, id, workspace.entry(id).ok_or(STALE)?.clone()))
}

fn digest(bytes: [u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn inspect(writer: &Writer, c: &Checkout) -> Result<(guard::Guard, [u8; 32], String), String> {
    validate_location(&writer.profile, c)?;
    let settings = environment::context(&writer.profile, writer.check)?;
    let held = guard::capture(c)?;
    let index = digest(settings::preflight(c)?.ok_or(INELIGIBLE)?);
    // Reading a catalog member never grants write authority.
    if log::worktree_generation(&c.path, &c.git_dir).map_err(|_| STALE)? != c.member_id {
        return Err(STALE.into());
    }
    environment::verify_objects(&c.path, writer)?;
    held.recheck(c)?;
    Ok((held, settings, index))
}

impl Review {
    #[cfg(test)]
    pub(super) fn expire(&mut self) {
        self.issued -= TTL;
    }

    pub(super) fn new(
        writer: &Writer,
        manager: &Organizer,
        action: Kind,
        snapshot: String,
        rows: Vec<usize>,
    ) -> Result<Self, String> {
        if snapshot.len() != 64 || !(1..=128).contains(&rows.len()) {
            return Err(STALE.into());
        }
        let selection = Selection {
            action,
            rows,
            snapshot,
        };
        Self::build(
            writer,
            manager,
            selection,
            Uuid::new_v4().to_string(),
            Uuid::new_v4().to_string(),
        )
    }

    fn build(
        writer: &Writer,
        manager: &Organizer,
        selection: Selection,
        id: String,
        token: String,
    ) -> Result<Self, String> {
        let (revision, repo_id, checkout) = manager.with_write_pin(|m| target(m))?;
        let (guard, settings, index) = inspect(writer, &checkout)?;
        let library = Library::checkout_bound(&checkout, repo_id, checkout.path.parent())
            .map_err(|_| STALE)?;
        let repos = library.catalog();
        let [repo] = repos.as_slice() else {
            return Err(STALE.into());
        };
        let list = changes::workspace(
            &checkout,
            repo_id,
            changes::Request::List {},
            checkout.path.parent(),
        )?;
        let changes::Reply::List {
            snapshot,
            rows,
            head,
            branch,
            ..
        } = list
        else {
            return Err(STALE.into());
        };
        if selection.snapshot != snapshot
            || !repo.available
            || repo.identity != checkout.identity
            || branch.as_ref() != Some(&checkout.branch)
            || repo.branch != branch
            || repo.head != head
            || library.location(repo_id)? != checkout
        {
            return Err(STALE.into());
        }
        let version = match selection.action {
            Kind::Stage => Version::Working,
            Kind::Commit => Version::Staged,
        };
        let paths = preview::selected(
            &preview::Request {
                snapshot,
                rows: selection.rows.clone(),
                version,
            },
            &rows,
        )?;
        let bytes = witness::read(&checkout.path, &rows, version, &paths)?;
        if bytes.index_hash() != index {
            return Err(STALE.into());
        }
        let draft = manager.with_write_pin(|m| {
            if target(m)? != (revision, repo_id, checkout.clone()) {
                return Err(STALE.into());
            }
            m.draft(Some(repo), DraftRequest::Open {})
        })?;
        let mut intent = Intent {
            id,
            action: selection.action,
            checkout,
            head: head.ok_or(STALE)?,
            plan: String::new(),
            paths,
            index,
        };
        let preview = match intent.action {
            Kind::Stage => {
                let plan = stage::preview(&intent.stage()).map_err(|_| INELIGIBLE)?;
                let r = plan.review;
                if !r.blockers.is_empty()
                    || r.paths != intent.paths
                    || r.head != intent.head
                    || r.branch != intent.checkout.branch
                {
                    return Err(INELIGIBLE.into());
                }
                intent.plan = plan.plan_id;
                Preview {
                    token,
                    display: intent.display()?,
                    patch: r.patch,
                    remaining_staged: r.remaining_staged,
                    overwrites: r.overwrites,
                    excluded: vec![],
                    excluded_patch: String::new(),
                    message: None,
                    author: None,
                    committer: None,
                }
            }
            Kind::Commit => {
                let message = draft.review_message()?.ok_or(MESSAGE)?;
                let plan =
                    local_commit::preview(&intent.commit(message)).map_err(|_| INELIGIBLE)?;
                let r = plan.review;
                if !r.blockers.is_empty()
                    || r.staged_paths != intent.paths
                    || r.head != intent.head
                    || r.branch != intent.checkout.branch
                    || r.author.is_empty()
                    || r.committer.is_empty()
                    || r.index_hash != intent.index
                {
                    return Err(INELIGIBLE.into());
                }
                intent.plan = plan.plan_id;
                Preview {
                    token,
                    display: intent.display()?,
                    patch: r.staged_diff,
                    remaining_staged: r.remaining_staged,
                    overwrites: vec![],
                    excluded: r.excluded,
                    excluded_patch: r.unstaged_diff,
                    message: Some(message.into()),
                    author: Some(r.author),
                    committer: Some(r.committer),
                }
            }
        };
        let c = &intent.checkout;
        if preview.patch.is_empty()
            || bytes != witness::read(&c.path, &rows, version, &intent.paths)?
        {
            return Err(STALE.into());
        }
        let proposal = Self {
            intent,
            preview,
            selection,
            revision,
            repo: repo.clone(),
            draft,
            bytes,
            guard,
            settings,
            issued: Instant::now(),
        };
        proposal.confirmation()?;
        manager.with_write_pin(|model| proposal.matches(writer, model))?;
        Ok(proposal)
    }

    fn matches(&self, writer: &Writer, m: &mut Workspace) -> Result<(), String> {
        let c = &self.intent.checkout;
        if self.issued.elapsed() >= TTL
            || target(m)? != (self.revision, self.repo.id, c.clone())
            || !m
                .draft(Some(&self.repo), DraftRequest::Open {})?
                .same_revision(&self.draft)
            || environment::context(&writer.profile, writer.check)? != self.settings
            || digest(settings::preflight(c)?.ok_or(STALE)?) != self.intent.index
        {
            return Err(STALE.into());
        }
        self.guard.recheck(c)
    }

    pub(super) fn validate(&self, writer: &Writer, manager: &Organizer) -> Result<(), String> {
        manager.with_write_pin(|m| self.matches(writer, m))?;
        let again = Self::build(
            writer,
            manager,
            Selection {
                action: self.selection.action,
                rows: self.selection.rows.clone(),
                snapshot: self.selection.snapshot.clone(),
            },
            self.intent.id.clone(),
            self.preview.token.clone(),
        )?;
        if again.intent != self.intent
            || again.preview != self.preview
            || self.bytes != again.bytes
            || !self.draft.same_revision(&again.draft)
            || self.revision != again.revision
            || self.issued.elapsed() >= TTL
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    pub(super) fn confirmation(&self) -> Result<String, String> {
        let p = &self.preview;
        let label = match self.intent.action {
            Kind::Stage => "Stage selected working versions. HEAD will not move.",
            Kind::Commit => "Commit selected index versions. Working files will not be staged.",
        };
        let names = |paths: &[String]| {
            if paths.is_empty() {
                "(none)".to_owned()
            } else {
                paths.join("\n")
            }
        };
        let mut text=format!("{}\n\nWork Target #{}\n{}\nBranch   {}\nHEAD   {}\nIndex   {}\n\nSelected\n{}\n\nReplaces existing staged versions\n{}\n\nStays staged\n{}",
            label,self.repo.id,p.display.target,p.display.branch,p.display.head,self.intent.index,
            names(&p.display.paths),names(&p.overwrites),names(&p.remaining_staged));
        if let (Some(author), Some(committer), Some(message)) =
            (&p.author, &p.committer, &p.message)
        {
            text.push_str(&format!("\n\nAuthor   {author}\nCommitter   {committer}\n\nMessage ({} bytes)\n{message}\n\nExcluded working paths\n{}",message.len(),names(&p.excluded)));
        }
        text.push_str(&format!("\n\nIncluded patch\n{}", p.patch));
        if !p.excluded_patch.is_empty() {
            text.push_str(&format!("\nExcluded working patch\n{}", p.excluded_patch));
        }
        if text.len()>64*1024 || text.lines().count()>1000 || text.chars().any(|c|
            (c.is_control() && !matches!(c,'\t'|'\n')) ||
            matches!(c,'\u{ad}'|'\u{61c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')){
            return Err(LIMIT.into());
        }
        Ok(text)
    }

    pub(super) fn dispatch(
        &self,
        writer: &Writer,
        manager: &Organizer,
        job: &Job<'_>,
        journal: &mut Journal,
    ) -> Result<Reply, String> {
        // Hold the model stable across the final dispatch, never across
        // the system dialog. The core rebuilds the plan under Git locks.
        manager.with_write_pin(|m| {
            self.matches(writer, m)?;
            job.current()?;
            journal.begin(&self.intent)?;
            #[cfg(test)]
            if writer.cancel_after_intent.swap(false, Ordering::AcqRel) {
                job.stop.store(true, Ordering::Release);
            }
            let mut execute = || -> Result<Proof, String> {
                // A decision can expire while the intent is being synced.
                // Only this side of dispatch can prove no executor was called.
                m.verify_current()?;
                if self.matches(writer, m).is_err() || job.current().is_err() {
                    return Ok(Proof::NotApplied);
                }
                let result = self.intent.execute(&self.preview)?;
                m.verify_current()?;
                if result != Proof::NotApplied && self.intent.evidence(writer)? != result {
                    return Err(UNKNOWN.into());
                }
                Ok(result)
            };
            let Ok(proof) = execute() else {
                return Ok(Reply::Unknown { reason: UNKNOWN });
            };
            // Simulate loss of the final profile write only in the test binary.
            #[cfg(test)]
            if writer.interrupt_after_git.swap(false, Ordering::AcqRel) {
                return Ok(Reply::Unknown { reason: UNKNOWN });
            }
            let result = ResultRecord {
                id: self.intent.id.clone(),
                proof,
            };
            if journal.finish(&self.intent.id, &result).is_err() {
                return Ok(Reply::Unknown { reason: UNKNOWN });
            }
            record(&self.intent, Some(&result.proof), None, true)
        })
    }
}

impl Intent {
    fn stage(&self) -> stage::StageInput {
        let c = &self.checkout;
        stage::StageInput {
            path: c.path.clone(),
            git_dir: c.git_dir.clone(),
            family: c.family.clone(),
            instance: c.instance.clone(),
            member_id: c.member_id.clone(),
            head: self.head.clone(),
            branch: c.branch.clone(),
            selected: self.paths.clone(),
        }
    }
    fn commit(&self, message: &str) -> CommitInput {
        let c = &self.checkout;
        CommitInput {
            path: c.path.clone(),
            git_dir: c.git_dir.clone(),
            family: c.family.clone(),
            instance: c.instance.clone(),
            member_id: c.member_id.clone(),
            head: self.head.clone(),
            branch: c.branch.clone(),
            selected: self.paths.clone(),
            scope: CommitScope::Selected,
            work_id: Some(self.id.clone()),
            message: message.into(),
        }
    }

    fn execute(&self, preview: &Preview) -> Result<Proof, String> {
        match self.action {
            Kind::Stage => {
                let receipt = stage::execute_attempt(
                    &self.stage(),
                    &self.plan,
                    true,
                    !preview.overwrites.is_empty(),
                    &self.id,
                )
                .map_err(|_| UNKNOWN)?;
                if receipt.plan_id != self.plan
                    || receipt.paths != self.paths
                    || receipt.previous_index != self.index
                {
                    return Err(UNKNOWN.into());
                }
                Ok(Proof::Staged {
                    index: receipt.staged_index,
                })
            }
            Kind::Commit => {
                let input = self.commit(preview.message.as_deref().ok_or(MESSAGE)?);
                match local_commit::execute_with_outcome(&input, &self.plan, true) {
                    Ok(receipt) => Ok(Proof::Committed {
                        commit: receipt.commit,
                        tree: receipt.tree,
                    }),
                    Err(failure) if failure.outcome == local_commit::Outcome::NotApplied => {
                        Ok(Proof::NotApplied)
                    }
                    Err(_) => Err(UNKNOWN.into()),
                }
            }
        }
    }

    pub(super) fn evidence(&self, writer: &Writer) -> Result<Proof, String> {
        let c = &self.checkout;
        let (held, settings, index) = inspect(writer, c)?;
        let proof = match self.action {
            Kind::Stage => {
                let receipt = stage::reconcile_attempt(&self.stage(), &self.plan, &self.id)
                    .map_err(|_| UNKNOWN)?;
                if receipt.paths != self.paths
                    || receipt.previous_index != self.index
                    || receipt.staged_index != index
                    || receipt.plan_id != self.plan
                {
                    return Err(UNKNOWN.into());
                }
                Proof::Staged {
                    index: receipt.staged_index,
                }
            }
            Kind::Commit => {
                if index != self.index {
                    return Err(UNKNOWN.into());
                }
                let query = ReconcileInput {
                    path: c.path.clone(),
                    git_dir: c.git_dir.clone(),
                    family: c.family.clone(),
                    instance: c.instance.clone(),
                    work_id: Some(self.id.clone()),
                    head: self.head.clone(),
                    branch: c.branch.clone(),
                    plan_id: self.plan.clone(),
                };
                let receipt =
                    local_commit::reconcile_attempt(&query, &c.member_id).map_err(|_| UNKNOWN)?;
                if receipt.plan_id != self.plan
                    || receipt.parent != self.head
                    || receipt.branch != c.branch
                {
                    return Err(UNKNOWN.into());
                }
                Proof::Committed {
                    commit: receipt.commit,
                    tree: receipt.tree,
                }
            }
        };
        environment::verify_objects(&c.path, writer)?;
        held.recheck(c)?;
        if environment::context(&writer.profile, writer.check)? != settings
            || digest(settings::preflight(c)?.ok_or(STALE)?) != index
        {
            return Err(UNKNOWN.into());
        }
        Ok(proof)
    }
}
