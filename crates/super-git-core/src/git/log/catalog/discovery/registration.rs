//! Direct registration is a trusted family lookup. Validate the selected
//! checkout before asking Git about siblings, then reconcile both identities.
use super::{
    non_link_metadata, text, Check, Layout, BARE, CHANGED, GIT, MARKER, OUTSIDE, PATH, POINTER,
};
use crate::git::log::catalog::{read, Catalog, CatalogRequest};
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::path::Component;
use std::path::{Path, PathBuf};

pub fn register(input: CatalogRequest) -> Check<Catalog> {
    // The direct helper has historically accepted a shortcut or subdirectory.
    // The Manager itself requires an exact non-symlink working folder.
    if input
        .path
        .iter()
        .any(|name| name.eq_ignore_ascii_case(".git"))
    {
        return Err(BARE);
    }
    #[cfg(unix)]
    let selected = fs::canonicalize(&input.path).map_err(|_| PATH)?;
    #[cfg(windows)]
    let selected = crate::git::log::windows_identity::directory(&input.path)
        .map_err(|_| PATH)?
        .0;
    #[cfg(unix)]
    let mut path = selected.as_path();
    #[cfg(windows)]
    let path = selected.as_path();
    #[cfg(unix)]
    while non_link_metadata(&path.join(".git"))?.is_none() {
        path = path.parent().ok_or(MARKER)?;
    }
    let root = direct_root(path)?;
    let layout = Layout::inspect(&root, path)?;
    let expected = layout.entry(path)?;
    let mut catalog = read(CatalogRequest {
        path: path.to_owned(),
    })
    .map_err(|_| GIT)?;
    if catalog.selected != path || !catalog.entries.contains(&expected) {
        return Err(CHANGED);
    }
    for sibling in &mut catalog.entries {
        if sibling.path != path && sibling.available {
            // An individual worktree can have its own unsafe config or a
            // broken return path. Keep the family row, never claim it is usable.
            let checked = direct_root(&sibling.path)
                .and_then(|root| Layout::inspect(&root, &sibling.path))
                .and_then(|actual| actual.entry(&sibling.path));
            if checked.as_ref().ok() != Some(sibling) {
                sibling.available = false;
                sibling.git_dir.clear();
                sibling.member_id.clear();
            }
        }
    }
    if Layout::inspect(&root, path)? != layout {
        return Err(CHANGED);
    }
    Ok(catalog)
}

// Direct selection permits the checkout's own standard linked metadata.
// Find the common ancestor lexically. Layout then checks the original
// pointer component by component, including any traversal through "..".
// Never use this wider boundary for search or its review action.
#[cfg(unix)]
pub(super) fn direct_root(path: &Path) -> Check<PathBuf> {
    let marker = path.join(".git");
    let device = non_link_metadata(path)?.ok_or(PATH)?.dev();
    if non_link_metadata(&marker)?.ok_or(MARKER)?.is_dir() {
        return Ok(path.to_owned());
    }
    let raw = text(&marker, device)?;
    let value = raw
        .strip_prefix("gitdir: ")
        .ok_or(POINTER)?
        .trim_end_matches(['\r', '\n']);
    let pointer = Path::new(value);
    if !pointer
        .parent()
        .is_some_and(|p| p.ends_with(".git/worktrees"))
    {
        return Err("Unsupported gitfile. Choose a standard linked worktree with a non-bare primary checkout.");
    }
    let mut target = path.to_owned();
    for component in pointer.components() {
        match component {
            Component::RootDir => target = PathBuf::from("/"),
            Component::Normal(name) => target.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                if !target.pop() {
                    return Err(OUTSIDE);
                }
            }
            _ => return Err(OUTSIDE),
        }
    }
    path.ancestors()
        .find(|dir| dir.parent().is_some() && target.starts_with(dir))
        .map(Path::to_owned)
        .ok_or(OUTSIDE)
}

#[cfg(windows)]
pub(super) fn direct_root(path: &Path) -> Check<PathBuf> {
    use super::windows;
    let marker = path.join(".git");
    let device = non_link_metadata(path)?.ok_or(PATH)?.dev();
    if non_link_metadata(&marker)?.ok_or(MARKER)?.is_dir() {
        return Ok(path.to_owned());
    }
    let raw = text(&marker, device)?;
    let value = raw
        .strip_prefix("gitdir: ")
        .ok_or(POINTER)?
        .trim_end_matches(['\r', '\n']);
    let target = windows::resolve_local(path, Path::new(value), device)?;
    if !target
        .parent()
        .is_some_and(|p| p.ends_with(".git/worktrees"))
    {
        return Err(POINTER);
    }
    path.ancestors()
        .find(|dir| dir.parent().is_some() && target.starts_with(dir))
        .map(Path::to_owned)
        .ok_or(OUTSIDE)
}
