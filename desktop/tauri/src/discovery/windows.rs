//! Native Windows Finder bridge. A marker search never opens a family.
//! The direct review operation accepts only an already consented native grant.
use std::path::Path;

use crate::reader::{Checkout, Library};
use super_git_core::git::log::catalog::{scan_direct_candidates, with_direct_candidate};

pub(crate) use crate::organizer::direct_review::DirectGrant;
pub(crate) use super_git_core::git::log::catalog::{
    DirectCandidate, FinderBatch, StandaloneCursor as FinderCursor,
};

pub(crate) fn scan(
    root: &Path,
    prior: Option<&FinderCursor>,
    expected: Option<&str>,
) -> Result<FinderBatch, String> {
    scan_direct_candidates(root, prior, expected).map_err(String::from)
}

/// Native worker only: the parent has already obtained separate direct
/// consent. Keep the exact original marker held across the direct callback.
/// Practice remains restricted to its native example boundary.
pub(crate) fn review_direct(
    grant: DirectGrant,
    boundary: Option<&Path>,
) -> Result<Vec<Checkout>, String> {
    let root = boundary
        .filter(|root| {
            crate::worker::practice_boundary(root)
                && grant.root().as_os_str() == root.as_os_str()
                && grant.item().path.starts_with(root)
        })
        .ok_or("The checkout is outside the allowed example folder.")?;
    with_direct_candidate(grant.root(), grant.root_id(), grant.item(), |path| {
        Library::preview_family(path, Some(root))
    })
}
