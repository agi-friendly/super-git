//! Private native grants. Discovery never gains the wider permission of a
//! directly picked family, and a verified sibling is only a proposal.
use std::path::{Path, PathBuf};
use super_git_core::git::command::metrics::{self, Kind};

use serde::{Deserialize, Serialize};

use super::{catalog, guard, Grant, Library, Slot, CHANGED};

pub(super) const BLOCKED: &str =
    "Cannot verify the selected checkout, linked worktree records or Git settings.";
#[cfg(unix)]
const REVIEW: &str =
    "This checkout needs individual settings review. It cannot be added from this search.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub root: PathBuf,
    pub proof: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub identity: String,
    pub name: String,
    pub branch: String,
    pub main: bool,
    #[serde(default)]
    pub scope: Option<Scope>,
}

impl Checkout {
    pub(super) fn new(entry: &catalog::Entry, identity: String, scope: Option<Scope>) -> Self {
        Self {
            path: entry.path.clone(),
            git_dir: entry.git_dir.clone(),
            family: entry.family.clone(),
            instance: entry.instance.clone(),
            member_id: entry.member_id.clone(),
            identity,
            name: entry.name.clone(),
            branch: entry.branch.clone(),
            main: entry.main,
            scope,
        }
    }

    fn checked(
        entry: &catalog::Entry,
        layout: &guard::Layout,
        scope: Option<Scope>,
    ) -> Result<Self, String> {
        if !entry.available
            || entry.main != (entry.git_dir == layout.common)
            || entry.instance.is_empty()
            || entry.family.is_empty()
            || entry.branch.is_empty()
        {
            return Err(BLOCKED.into());
        }
        let identity = layout.identity(&entry.path, &entry.git_dir, &entry.member_id)?;
        Ok(Self::new(entry, identity, scope))
    }

    // Never run even a metadata-only Git command in a replacement checkout.
    fn bound_layout(&self, boundary: Option<&Path>) -> Result<guard::Layout, String> {
        let layout = guard::Layout::inspect(
            &self.path,
            Some(&self.git_dir),
            self.scope.as_ref(),
            true,
            boundary,
        )?;
        if self.main != (self.git_dir == layout.common)
            || self.identity != layout.identity(&self.path, &self.git_dir, &self.member_id)?
        {
            return Err(CHANGED.into());
        }
        if let Some(scope) = &self.scope {
            let (entry, current) = scoped_entry(&scope.root, &self.path, Some(&scope.proof))?;
            if Self::new(&entry, self.identity.clone(), Some(current)) != *self {
                return Err(CHANGED.into());
            }
        }
        Ok(layout)
    }

    #[cfg(all(target_os = "macos", feature = "manager-branches"))]
    pub(crate) fn verify_branch_member(&self, root: &Path) -> Result<(), String> {
        self.verify(Some(root))
    }

    pub(super) fn verify(&self, boundary: Option<&Path>) -> Result<(), String> {
        self.bound_layout(boundary)?.validate_endpoints()?;
        Ok(())
    }

    pub(super) fn preflight(&self, boundary: Option<&Path>) -> Result<(), String> {
        preflight(&self.bound_layout(boundary)?)
    }
}

// The core returns fixed, static reasons. Translate only known categories;
// never expose arbitrary errors or perform another read to guess a cause.
fn registration_refusal(reason: &'static str) -> &'static str {
    match reason {
        "Unsupported or invalid Git settings. Check the local configuration in a trusted tool."
        | "Unsupported per-worktree Git settings. Discovery accepts only local user names and email addresses."
        | "Git settings include another file. Check the configuration in a trusted tool."
        | "Git settings can run hooks, helpers or external commands. Check the configuration in a trusted tool."
        | "Unknown local metadata settings. Review this checkout before registering it."
        | "Family tracking requires supported settings on every worktree. Review individual checkouts instead." =>
            "Unsupported or unsafe Git settings prevented verification. Review the family settings in a trusted Git tool.",
        "Invalid linked gitfile. Check its pointer and the original worktree location."
        | "Linked worktree gitfile and return path disagree. Check the exact folder spelling and Git metadata." =>
            "Cannot verify matching linked worktree pointers. Check the family in a trusted Git tool.",
        "Linked worktree metadata is missing. Reconnect the original folder or check its gitfile in Git." =>
            "Linked worktree metadata is missing. Check the original worktree in a trusted Git tool.",
        _ => BLOCKED,
    }
}

// Validate the full inventory before Git can consult any sibling. The Unix
// core's family query checks HEAD, config, slots and reciprocal pointers
// before worktree list. Windows makes that check in the checkout reader.
fn preflight(layout: &guard::Layout) -> Result<(), String> {
    layout.validate_endpoints()?;
    #[cfg(unix)]
    {
        let main = layout.common.parent().ok_or(BLOCKED)?;
        let primary = catalog::discover(main, main).map_err(registration_refusal)?;
        let [entry] = primary.entries.as_slice() else {
            return Err(BLOCKED.into());
        };
        if layout.paths.len() == 1 {
            return Ok(());
        }
        let mut roots = Vec::new();
        for path in layout.paths.values() {
            let root = path.parent().ok_or(BLOCKED)?;
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        let query = serde_json::from_value(serde_json::json!({
            "path": main, "git_dir": layout.common,
            "family": entry.family, "instance": entry.instance, "roots": roots,
        }))
        .map_err(|_| BLOCKED)?;
        catalog::inspect_family(query).map_err(registration_refusal)?;
    }
    Ok(())
}

#[cfg(unix)]
fn scoped_entry(
    root: &Path,
    path: &Path,
    proof: Option<&str>,
) -> Result<(catalog::Entry, Scope), String> {
    // In the core, passing a proof to assess also approves review-only
    // metadata. A Workspace proof is only a stale-choice witness.
    let assessment = catalog::assess(root, path, None).map_err(String::from)?;
    if assessment.needs_review {
        return Err(REVIEW.into());
    }
    if proof.is_some_and(|prior| prior != assessment.proof) {
        return Err(CHANGED.into());
    }
    let [entry] = <[_; 1]>::try_from(assessment.catalog.entries).map_err(|_| BLOCKED)?;
    Ok((
        entry,
        Scope {
            root: root.to_owned(),
            proof: assessment.proof,
        },
    ))
}

#[cfg(not(unix))]
fn scoped_entry(_: &Path, _: &Path, _: Option<&str>) -> Result<(catalog::Entry, Scope), String> {
    Err("Folder discovery is unavailable on this platform.".into())
}

impl Library {
    pub fn preview_family(path: &Path, boundary: Option<&Path>) -> Result<Vec<Checkout>, String> {
        let root = boundary.map(guard::exact_path).transpose()?;
        let path = guard::bounded_path(path, root.as_deref())?;
        let layout = guard::Layout::inspect(&path, None, None, true, root.as_deref())?;
        preflight(&layout)?;
        let registered = catalog::register(catalog::CatalogRequest { path: path.clone() })
            .map_err(registration_refusal)?;
        if registered.selected.as_os_str() != path.as_os_str()
            || registered.entries.len() != layout.paths.len()
            || !registered
                .entries
                .iter()
                .any(|entry| entry.path.as_os_str() == path.as_os_str())
        {
            return Err(CHANGED.into());
        }
        let after = guard::Layout::inspect(
            &path,
            Some(&layout.selected_admin),
            None,
            true,
            root.as_deref(),
        )?;
        let mut proposals = Vec::with_capacity(registered.entries.len());
        for entry in registered.entries {
            let proposal = Checkout::checked(&entry, &layout, None)?;
            if proposal.identity != after.identity(&entry.path, &entry.git_dir, &entry.member_id)? {
                return Err(CHANGED.into());
            }
            proposals.push(proposal);
        }
        Ok(proposals)
    }

    #[cfg(unix)]
    pub fn preview_scoped(
        root: &Path,
        path: &Path,
        proof: Option<&str>,
    ) -> Result<Checkout, String> {
        // The discovery helper confines its query to this one candidate.
        // Never use the direct family reader to bypass this root or review.
        let (entry, scope) = scoped_entry(root, path, proof)?;
        let layout = guard::Layout::inspect(path, Some(&entry.git_dir), Some(&scope), false, None)?;
        Checkout::checked(&entry, &layout, Some(scope))
    }

    /// Confirm a direct proposal once per family. The host still matches
    /// every checked row against this result before saving the batch.
    pub fn review_family(
        checkout: &Checkout,
        boundary: Option<&Path>,
    ) -> Result<Vec<Checkout>, String> {
        if checkout.scope.is_some() {
            return Err(BLOCKED.into());
        }
        checkout.verify(boundary)?;
        let current = Self::preview_family(&checkout.path, boundary)?;
        if !current.contains(checkout) {
            return Err(CHANGED.into());
        }
        Ok(current)
    }

    /// A history request will consult the worktree list. Before approving a
    /// scoped candidate, refuse any outside endpoint without following it.
    /// Only the chosen checkout can be registered.
    pub fn verify_registration(checkout: &Checkout) -> Result<(), String> {
        if checkout.scope.is_none() {
            return Err(BLOCKED.into());
        }
        checkout.preflight(None)
    }

    pub fn checkout_bound(
        checkout: &Checkout,
        id: usize,
        boundary: Option<&Path>,
    ) -> Result<Self, String> {
        let _phase = metrics::start(Kind::Bind);
        checkout.preflight(boundary)?;
        let grant = Grant::Workspace {
            boundary: boundary.map(Path::to_owned),
        };
        let slot = Slot::metadata(id, checkout.clone(), grant)?;
        Ok(Self(vec![slot]))
    }
}

#[cfg(test)]
mod diagnostics_tests {
    use super::*;

    #[test]
    fn known_registration_errors_are_sanitized_and_unknowns_stay_generic() {
        assert!(registration_refusal(
            "Git settings include another file. Check the configuration in a trusted tool."
        )
        .starts_with("Unsupported or unsafe Git settings"));
        assert!(registration_refusal("Linked worktree metadata is missing. Reconnect the original folder or check its gitfile in Git.")
            .starts_with("Linked worktree metadata is missing."));
        assert!(registration_refusal("Linked worktree gitfile and return path disagree. Check the exact folder spelling and Git metadata.")
            .starts_with("Cannot verify matching linked worktree pointers"));
        assert_eq!(
            registration_refusal("private path or configuration value"),
            BLOCKED
        );
    }
}
