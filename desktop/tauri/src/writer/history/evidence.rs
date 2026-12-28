//! A journal summary is not a receipt. Resolve the original checkout from
//! its current registration and check both evidence stores independently.
use super::*;
use crate::{changes::settings, reader::Library, worker::Source};
use super_git_core::git::local_commit::history::{HistoryRequest, WorkProof};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProofRead {
    id: String,
    plan: String,
    head: String,
    index: String,
    paths: Vec<String>,
    proof: Proof,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) enum Evidence {
    Stage,
    Commit {
        message: String,
        author: String,
        date: String,
        patch: String,
    },
}

fn registered(manager: &Organizer, checkout: &Checkout) -> Result<(u64, usize), String> {
    manager.with_review_pin(|model| {
        let snapshot = model.snapshot();
        let entry = snapshot
            .entries
            .iter()
            .find(|item| model.entry(item.id) == Some(checkout))
            .ok_or(UNVERIFIED)?;
        Ok((snapshot.revision, entry.id))
    })
}

pub(in crate::writer) fn inspect_record(
    writer: &Writer,
    manager: &Organizer,
    attempt: &Attempt,
    cancel: &AtomicBool,
) -> Result<Evidence, String> {
    let intent = &attempt.intent;
    let c = &intent.checkout;
    let result = attempt.outcome.as_ref().ok_or(UNVERIFIED)?;
    if cancel.load(Ordering::Acquire)
        || result.id != intent.id
        || !matches!(
            (intent.action, &result.proof),
            (Kind::Stage, Proof::Staged { .. }) | (Kind::Commit, Proof::Committed { .. })
        )
    {
        return Err(UNVERIFIED.into());
    }
    let member = registered(manager, c)?;
    validate_location(&writer.profile, c)?;
    let ctx = environment::context(&writer.profile, writer.check)?;
    settings::verify_member(c)?;
    let held = guard::capture(c)?;
    let index = preflight::index(c)?;
    // Git can return content for a damaged object under its old filename.
    // Verify all loose objects in this restricted store, not only the tip.
    environment::verify_objects(&c.path, cancel)?;
    held.recheck(c)?;
    if cancel.load(Ordering::Acquire) {
        return Err(REFRESH.into());
    }
    let source = Source::Member {
        id: member.1,
        checkout: Box::new(c.clone()),
        boundary: c.path.parent().map(Path::to_owned),
    };
    let request = ProofRead {
        id: intent.id.clone(),
        plan: intent.plan.clone(),
        head: intent.head.clone(),
        index: intent.index.clone(),
        paths: intent.paths.clone(),
        proof: result.proof.clone(),
    };
    // A libtest process cannot re-enter the application's worker executable.
    // Its in-process test runs the identical proof routine on a generated pair.
    #[cfg(test)]
    let evidence = read_proof(&source, request)?;
    #[cfg(not(test))]
    let evidence = crate::worker::recorded_work(&source, request, cancel)?;
    if cancel.load(Ordering::Acquire) {
        return Err(REFRESH.into());
    }
    held.recheck(c)?;
    environment::verify_objects(&c.path, cancel)?;
    held.recheck(c)?;
    if environment::context(&writer.profile, writer.check)? != ctx
        || preflight::index(c)? != index
        || registered(manager, c)? != member
        || cancel.load(Ordering::Acquire)
    {
        return Err(UNVERIFIED.into());
    }
    Ok(evidence)
}

pub(crate) fn read_proof(source: &Source, request: ProofRead) -> Result<Evidence, String> {
    let Source::Member {
        id,
        checkout: c,
        boundary: Some(root),
    } = source
    else {
        return Err(DENIED.into());
    };
    let base = root.parent().ok_or(DENIED)?;
    let name = base.file_name().and_then(|s| s.to_str()).ok_or(DENIED)?;
    if !base
        .parent()
        .is_some_and(|p| p.ends_with("writer-lab/organizer/v1"))
        || !(name == "local-writer"
            || name.starts_with("local-writer-")
            || name.starts_with("workspace-check-writer-"))
        || root.file_name() != Some("repos".as_ref())
        || !root.is_absolute()
        || !(1..=128).contains(&request.paths.len())
        || request.paths.iter().collect::<HashSet<_>>().len() != request.paths.len()
    {
        return Err(DENIED.into());
    }
    validate_location(&base.join("profile"), c)?;
    settings::verify_member(c)?;
    let held = guard::capture(c)?;
    let index = preflight::index(c)?;
    let library = Library::checkout_bound(c, *id, Some(root)).map_err(|_| UNVERIFIED)?;
    if library.location(*id)? != **c {
        return Err(UNVERIFIED.into());
    }
    let result = match request.proof {
        Proof::Staged { index: staged } => {
            if staged != index || held.tip() != Some(&request.head) {
                return Err(UNVERIFIED.into());
            }
            // This core reader verifies the original installed index, backup,
            // UUID and receipt. It never completes or repairs an attempt.
            let receipt = stage::reconcile_attempt(
                &preflight::stage_input(c, &request.head, &request.paths),
                &request.plan,
                &request.id,
            )
            .map_err(|_| UNVERIFIED)?;
            if receipt.plan_id != request.plan
                || receipt.paths != request.paths
                || receipt.previous_index != request.index
                || receipt.staged_index != staged
            {
                return Err(UNVERIFIED.into());
            }
            Evidence::Stage
        }
        Proof::Committed { commit, tree } => {
            let detail = core::inspect_member(
                HistoryRequest {
                    path: c.path.clone(),
                    git_dir: c.git_dir.clone(),
                    family: c.family.clone(),
                    instance: c.instance.clone(),
                    sha: commit.clone(),
                    proof: Some(WorkProof {
                        work_id: request.id,
                        plan_id: request.plan,
                        branch: c.branch.clone(),
                        parent: request.head.clone(),
                        tree: tree.clone(),
                    }),
                },
                &c.member_id,
            )
            .map_err(|_| UNVERIFIED)?;
            let recorded: HashSet<_> = request.paths.iter().map(String::as_str).collect();
            if !detail.verified
                || detail.sha != commit
                || detail.tree != tree
                || detail.parents != [request.head]
                || detail.files.len() != recorded.len()
                || detail
                    .files
                    .iter()
                    .map(|f| f.path.as_str())
                    .collect::<HashSet<_>>()
                    != recorded
            {
                return Err(UNVERIFIED.into());
            }
            Evidence::Commit {
                message: detail.message,
                author: detail.author,
                date: detail.date,
                patch: detail.patch,
            }
        }
        Proof::NotApplied => return Err(UNVERIFIED.into()),
    };
    held.recheck(c)?;
    if preflight::index(c)? != index || library.location(*id)? != **c {
        return Err(UNVERIFIED.into());
    }
    Ok(result)
}
