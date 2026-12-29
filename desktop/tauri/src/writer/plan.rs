//! Only the lab's native grant may turn an observation into a one-use
//! request for a system confirmation. Ordinary profiles have no such grant.
use super::*;
use crate::{
    preview::{self, Version},
    workspace::Workspace,
};
use preflight::{Comparison, Observation, Pin, MESSAGE};
use super_git_core::git::local_commit::{self, stage, ReconcileInput};

const LIMIT: &str = "Choose a smaller review with ordinary text paths and no hidden characters.";

pub(super) struct Review {
    pub intent: Intent,
    pub stamp: Option<Stamp>,
    pub preview: Preview,
    observed: Observation,
    issued: Instant,
    stage: Option<stage_practice::Evidence>,
}

impl Review {
    pub(super) fn deadline(&self) -> Instant {
        self.issued + TTL
    }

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
        Self::build(
            writer,
            manager,
            preview::Request {
                snapshot,
                rows,
                version: match action {
                    Kind::Stage => Version::Working,
                    Kind::Commit => Version::Staged,
                },
            },
            Uuid::new_v4().to_string(),
            Uuid::new_v4().to_string(),
        )
    }

    fn build(
        writer: &Writer,
        manager: &Organizer,
        selection: preview::Request,
        id: String,
        token: String,
    ) -> Result<Self, String> {
        let pin = manager.with_write_pin(Pin::capture)?;
        validate_location(&writer.profile, &pin.checkout)?;
        let settings = environment::context(&writer.profile, writer.check)?;
        let cancel = writer.cancellation()?;
        let action = if selection.version == Version::Working {
            Kind::Stage
        } else {
            Kind::Commit
        };
        let held = stage_practice::scope(writer, &pin.checkout, action)?;
        let observed = Observation::read(pin, selection, &cancel)?;
        let stage = stage_practice::evidence(writer, &observed, held)?;
        let comparison = observed.compare(manager, Some(&id), &cancel)?;
        let (action, plan) = match &comparison {
            Comparison::Stage(p) => (Kind::Stage, p.plan_id.clone()),
            Comparison::Commit(p, _) => (Kind::Commit, p.plan_id.clone()),
        };
        let intent = Intent {
            id,
            action,
            plan,
            checkout: observed.pin.checkout.clone(),
            head: observed.head.clone(),
            paths: observed.paths.clone(),
            index: observed.index_hash().to_owned(),
        };
        let display = intent.display()?;
        let preview = match comparison {
            Comparison::Stage(p) => {
                let r = p.review;
                Preview {
                    token,
                    display,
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
            Comparison::Commit(p, message) => {
                let r = p.review;
                Preview {
                    token,
                    display,
                    patch: r.staged_diff,
                    remaining_staged: r.remaining_staged,
                    overwrites: vec![],
                    excluded: r.excluded,
                    excluded_patch: r.unstaged_diff,
                    message: Some(message),
                    author: Some(r.author),
                    committer: Some(r.committer),
                }
            }
        };
        if environment::context(&writer.profile, writer.check)? != settings {
            return Err(STALE.into());
        }
        let proposal = Self {
            stamp: None,
            intent,
            preview,
            observed,
            stage,
            issued: Instant::now(),
        };
        proposal.confirmation()?;
        manager.with_write_pin(|model| proposal.matches(writer, model))?;
        Ok(proposal)
    }

    fn matches(&self, writer: &Writer, m: &mut Workspace) -> Result<(), String> {
        if self.issued.elapsed() >= TTL {
            return Err(STALE.into());
        }
        validate_location(&writer.profile, &self.intent.checkout)?;
        environment::context(&writer.profile, writer.check)?;
        if let Some(stage) = &self.stage {
            stage.recheck(&self.intent.checkout)?;
        }
        self.observed.bind(m)?;
        self.observed.verify_target()
    }

    pub(super) fn validate(&self, writer: &Writer, manager: &Organizer) -> Result<(), String> {
        manager.with_write_pin(|m| self.matches(writer, m))?;
        let again = Self::build(
            writer,
            manager,
            self.observed.selection.clone(),
            self.intent.id.clone(),
            self.preview.token.clone(),
        )?;
        if again.stage.as_ref().map(|s| &s.text) != self.stage.as_ref().map(|s| &s.text)
            || again.intent != self.intent
            || again.preview != self.preview
            || !self.observed.same(&again.observed)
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
            label,self.observed.pin.id,p.display.target,p.display.branch,p.display.head,self.intent.index,
            names(&p.display.paths),names(&p.overwrites),names(&p.remaining_staged));
        if let Some(stage) = &self.stage {
            // Only the system sheet sees this fingerprint. The webview
            // cannot use it as an authority or choose its own target.
            text = format!("{}Plan   {}\n\n{}", stage.text, self.intent.plan, text);
        }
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
        mut slot: Option<&mut Slot>,
    ) -> Result<Reply, String> {
        // Hold the model stable across the final dispatch, never across
        // the system dialog. The core rebuilds the plan under Git locks.
        manager.with_write_pin(|m| {
            self.matches(writer, m)?;
            job.current()?;
            if let Some(shared) = slot.as_deref_mut() {
                shared.start(writer, m, journal, &self.intent, self.stamp.ok_or(STALE)?)?;
            } else if self.stamp.is_some() {
                return Err(STALE.into());
            }
            if let Err(error) = journal.begin(&self.intent) {
                if slot.is_some() {
                    return Ok(Reply::Unknown { reason: UNKNOWN });
                }
                return Err(error);
            }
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
                if let Some(shared) = &slot {
                    shared.owned(writer, m, journal, &self.intent)?;
                }
                // Evidence and fsync can consume the last of the review TTL.
                // This is the last point where non-dispatch is certain.
                if job.current().is_err() || self.issued.elapsed() >= TTL {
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
            #[cfg(test)]
            if writer.interrupt_after_finish.swap(false, Ordering::AcqRel) {
                return Ok(Reply::Unknown { reason: UNKNOWN });
            }
            if let Some(shared) = slot {
                // Only a live Stage that never reached execute can report
                // NotApplied. An installation error always stays unknown.
                if result.proof == Proof::NotApplied
                    && shared
                        .release_unstarted(writer, m, journal, &self.intent)
                        .is_err()
                {
                    return Ok(Reply::Unknown { reason: UNKNOWN });
                }
            }
            record(&self.intent, Some(&result.proof), None, true)
        })
    }
}

impl Intent {
    fn stage(&self) -> stage::StageInput {
        preflight::stage_input(&self.checkout, &self.head, &self.paths)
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
                let input = preflight::commit_input(
                    &self.checkout,
                    &self.head,
                    &self.paths,
                    preview.message.as_deref().ok_or(MESSAGE)?,
                    Some(&self.id),
                );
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
        validate_location(&writer.profile, c)?;
        crate::changes::settings::verify_member(c)?;
        let settings = environment::context(&writer.profile, writer.check)?;
        let held = guard::capture(c)?;
        let index = preflight::index(c)?;
        let cancel = writer.cancellation()?;
        environment::verify_objects(&c.path, &cancel)?;
        held.recheck(c)?;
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
        environment::verify_objects(&c.path, &cancel)?;
        held.recheck(c)?;
        if environment::context(&writer.profile, writer.check)? != settings
            || preflight::index(c)? != index
        {
            return Err(UNKNOWN.into());
        }
        Ok(proof)
    }
}
