//! Only the dedicated generated pair can offer this Stage exercise.
//! A layout choice, a saved profile or an older lab marker cannot grant it.
use super::{
    environment, guard, preflight::Observation, Checkout, Kind, Organizer, Writer, DENIED, STALE,
};
use crate::{changes, preview, reader::Library, workspace::Action};
use std::{fmt::Write, path::Path, sync::atomic::AtomicBool};
use super_git_core::git::log::working_diff::{self, Side};

pub(super) struct Enrollment {
    pub entries: Vec<Checkout>,
    held: Vec<guard::Guard>,
    settings: [u8; 32],
}

impl Enrollment {
    pub fn verify(&self, profile: &Path, check: bool) -> Result<(), String> {
        if environment::context(profile, check)? != self.settings {
            return Err(STALE.into());
        }
        for (held, entry) in self.held.iter().zip(&self.entries) {
            held.recheck(entry)?;
        }
        Ok(())
    }
}

pub(super) fn inspect(profile: &Path, check: bool) -> Result<Enrollment, String> {
    let base = profile.parent().ok_or(DENIED)?;
    if !base
        .parent()
        .is_some_and(|dir| dir.ends_with("stage-practice/writer-lab/organizer/v1"))
    {
        return Err(DENIED.into());
    }
    let issuer = environment::context(profile, check)?;
    let repos = base.join("repos");
    let mut entries = Vec::new();
    let mut guards = Vec::new();
    for name in ["Atlas", "Garden"] {
        let path = repos.join(name);
        // Verify the generated tree, object store and physical layout
        // before admitting either member. There is no discovery or picker.
        let held = guard::stage_sample(&path, name == "Atlas")?;
        environment::verify_objects(&path, &AtomicBool::new(false))?;
        let [entry] = <[_; 1]>::try_from(Library::preview_family(&path, Some(&repos))?)
            .map_err(|_| DENIED)?;
        if entry.path.as_os_str() != path.as_os_str()
            || entry.name != name
            || entry.branch != "main"
        {
            return Err(DENIED.into());
        }
        environment::validate_location(profile, &entry)?;
        held.recheck(&entry)?;
        entries.push(entry);
        guards.push(held);
    }
    let proof = Enrollment {
        entries,
        held: guards,
        settings: issuer,
    };
    proof.verify(profile, check)?;
    Ok(proof)
}

pub(super) fn enroll(
    manager: &Organizer,
    profile: &Path,
    check: bool,
    fresh: bool,
    proof: &Enrollment,
) -> Result<&'static str, String> {
    proof.verify(profile, check)?;
    let entries = &proof.entries;
    manager.with_write_pin(|model| {
        if fresh {
            if !model.snapshot().entries.is_empty() {
                return Err(DENIED.into());
            }
            model.register(0, entries.clone())?;
            for repo in [0, 1] {
                model.apply(model.snapshot().revision, Action::Open { repo })?;
            }
        }
        let layout = model.snapshot();
        if layout.entries.len() != 2
            || !layout.roots.is_empty()
            || entries
                .iter()
                .enumerate()
                .any(|(id, c)| model.entry(id) != Some(c))
        {
            return Err(DENIED.into());
        }
        Ok(())
    })?;
    Ok(if profile.ends_with("peer") { "B" } else { "A" })
}

pub(super) fn scope(
    writer: &Writer,
    checkout: &Checkout,
    action: Kind,
) -> Result<Option<guard::Guard>, String> {
    let Some(label) = writer.stage_trial else {
        return Ok(None);
    };
    if action != Kind::Stage
        || writer.pair.is_none()
        || !environment::stage_trial(&writer.profile, writer.check)?
        || (label == "B") != writer.profile.ends_with("peer")
        || checkout.path.as_os_str()
            != writer
                .profile
                .parent()
                .ok_or(DENIED)?
                .join("repos/Atlas")
                .as_os_str()
    {
        return Err(DENIED.into());
    }
    changes::settings::verify_member(checkout)?;
    let held = guard::stage_sample(&checkout.path, true)?;
    held.recheck(checkout)?;
    Ok(Some(held))
}

pub(super) struct Evidence {
    guard: guard::Guard,
    pub text: String,
}

impl Evidence {
    pub(super) fn recheck(&self, c: &Checkout) -> Result<(), String> {
        self.guard.recheck(c)
    }
}

// The native sheet is reconstructed from Git observations. Nothing in the
// renderer can supply a label, path, content digest or replacement decision.
pub(super) fn evidence(
    writer: &Writer,
    observed: &Observation,
    held: Option<guard::Guard>,
) -> Result<Option<Evidence>, String> {
    let Some(guard) = held else { return Ok(None) };
    let c = &observed.pin.checkout;
    let label = writer.stage_trial.ok_or(DENIED)?;
    let selection = &observed.selection;
    if observed.pin.id != 0
        || !(1..=2).contains(&observed.paths.len())
        || selection.version != preview::Version::Working
        || observed
            .paths
            .iter()
            .any(|p| !matches!(p.as_str(), "extra.txt" | "map.txt"))
    {
        return Err(DENIED.into());
    }
    let changes::Reply::List {
        rows,
        snapshot,
        head: Some(head),
        branch: Some(branch),
        ..
    } = changes::workspace(c, 0, changes::Request::List {}, c.path.parent())?
    else {
        return Err(STALE.into());
    };
    if snapshot != selection.snapshot
        || branch != c.branch
        || head != observed.head
        || preview::selected(selection, &rows)? != observed.paths
    {
        return Err(STALE.into());
    }
    changes::working_selection(&rows, &selection.rows)?;
    let requests = selection
        .rows
        .iter()
        .map(|&row| working_diff::Request {
            path: c.path.clone(),
            git_dir: c.git_dir.clone(),
            family: c.family.clone(),
            instance: c.instance.clone(),
            member_id: c.member_id.clone(),
            head: Some(head.clone()),
            branch: Some(branch.clone()),
            change: rows[row].clone(),
            side: Side::Unstaged,
        })
        .collect();
    let index = changes::settings::preflight(c)?.ok_or(STALE)?;
    let mut edits = working_diff::inspect_working_set(requests, &index).map_err(|_| STALE)?;
    edits.sort_by(|a, b| a.path.cmp(&b.path));
    if !edits.iter().map(|f| &f.path).eq(&observed.paths) {
        return Err(STALE.into());
    }
    let mut text=format!("Stage Practice · {label}\nSynthetic Atlas only · Working files and HEAD stay unchanged.\nCheckout   {}\n", c.member_id);
    for file in edits {
        writeln!(
            text,
            "\n{}\nMode   {}\nIndex blob   {}\nWorking blob   {}",
            file.path, file.mode, file.index_blob, file.working_blob
        )
        .map_err(|_| STALE)?;
        if let Some(patch) = file.staged_patch {
            writeln!(
                text,
                "Current staged changes · This version will be replaced\n{patch}"
            )
            .map_err(|_| STALE)?;
        }
    }
    guard.recheck(c)?;
    observed.verify_target()?;
    Ok(Some(Evidence { guard, text }))
}
