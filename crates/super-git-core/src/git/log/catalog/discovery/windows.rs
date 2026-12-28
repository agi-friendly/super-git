use super::{
    branch, Check, BARE, CHANGED, FILE_LIMIT, LIMIT, LINK, MARKER, NESTED, OUTSIDE, PATH, POINTER,
    VOLUME,
};
use crate::git::log::windows_identity::{self, Identity};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub(super) struct Metadata(Identity);
impl Metadata {
    pub(super) fn dev(&self) -> u64 {
        self.0.volume
    }
    pub(super) fn nlink(&self) -> u32 {
        self.0.links
    }
    pub(super) fn is_dir(&self) -> bool {
        self.0.directory
    }
    pub(super) fn is_file(&self) -> bool {
        !self.0.directory
    }
}

pub(super) fn non_link_metadata(path: &Path) -> Check<Option<Metadata>> {
    match windows_identity::checked(path, false) {
        Ok((_, _, id)) => Ok(Some(Metadata(id))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) if error.kind() == ErrorKind::InvalidData => Err(LINK),
        Err(_) => Err(MARKER),
    }
}

pub(super) fn checkout_path(root: &Path, path: &Path) -> Check<u64> {
    if root.parent().is_none()
        || !path.starts_with(root)
        || path.iter().any(|name| name.eq_ignore_ascii_case(".git"))
    {
        return Err(PATH);
    }
    let (root_name, root_id) = windows_identity::directory(root).map_err(|_| PATH)?;
    let (path_name, path_id) = windows_identity::directory(path).map_err(|_| PATH)?;
    if root_name.as_os_str() != root.as_os_str() || path_name.as_os_str() != path.as_os_str() {
        return Err(PATH);
    }
    if path_id.volume != root_id.volume {
        return Err(VOLUME);
    }
    for current in path.ancestors().take_while(|p| p.starts_with(root)) {
        if current != path && non_link_metadata(&current.join(".git"))?.is_some() {
            return Err(NESTED);
        }
        if non_link_metadata(&current.join("HEAD"))?.is_some() {
            for marker in ["objects", "refs", "packed-refs", "commondir"] {
                if non_link_metadata(&current.join(marker))?.is_some() {
                    return Err(BARE);
                }
            }
        }
    }
    Ok(root_id.volume)
}

pub(super) fn text(path: &Path, device: u64) -> Check<String> {
    // The direct directory API may canonicalize an initial user spelling.
    // Internal metadata bytes must instead name the exact opened file, and
    // retain its ancestor/read handles through the complete bounded read.
    let held = windows_identity::read_exact(path).map_err(|_| MARKER)?;
    let id = &held.identity;
    if id.volume != device || id.directory || id.links != 1 {
        return Err(MARKER);
    }
    if id.size > FILE_LIMIT {
        return Err(LIMIT);
    }
    let bytes = held.read_bounded(FILE_LIMIT).map_err(|_| CHANGED)?;
    let content = String::from_utf8(bytes).map_err(|_| MARKER)?;
    if content.contains('\0') {
        return Err(MARKER);
    }
    Ok(content)
}

pub(super) fn resolve_local(base: &Path, pointer: &Path, device: u64) -> Check<PathBuf> {
    let target = if pointer.is_absolute() {
        pointer.to_owned()
    } else {
        let mut target = base.to_owned();
        // A pointer containing both traversal and a redirected directory
        // must not be collapsed before verification.
        for component in pointer.components() {
            match component {
                Component::Normal(name) => {
                    target.push(name);
                    let (_, _, id) =
                        windows_identity::checked(&target, false).map_err(|_| POINTER)?;
                    if id.volume != device {
                        return Err(VOLUME);
                    }
                }
                Component::ParentDir if target.pop() => {}
                _ => return Err(POINTER),
            }
            if target.parent().is_none() {
                return Err(OUTSIDE);
            }
        }
        target
    };
    let (canonical, _, id) = windows_identity::checked(&target, false).map_err(|_| POINTER)?;
    if id.volume != device {
        return Err(VOLUME);
    }
    Ok(canonical)
}

pub(super) fn resolve(root: &Path, file: &Path, prefix: &str, device: u64) -> Check<PathBuf> {
    let raw = text(file, device)?;
    let value = raw
        .strip_prefix(prefix)
        .ok_or(POINTER)?
        .trim_end_matches(['\r', '\n']);
    if value.is_empty() || value.contains(['\r', '\n']) {
        return Err(POINTER);
    }
    let target = resolve_local(file.parent().ok_or(POINTER)?, Path::new(value), device)?;
    if !target.starts_with(root) {
        return Err(OUTSIDE);
    }
    Ok(target)
}

// Git worktree list inspects registered administration records. Refuse
// unverifiable or redirected siblings before letting Git consult those
// paths; this initial Windows proof is limited to 100 local siblings.
pub(super) fn verify_family_records(common: &Path) -> Check<()> {
    let device = non_link_metadata(common)?.ok_or(MARKER)?.dev();
    // Also verify the primary HEAD when a linked checkout was selected.
    branch(common, common, device)?;
    let worktrees = common.join("worktrees");
    let Some(info) = non_link_metadata(&worktrees)? else {
        return Ok(());
    };
    if !info.is_dir() || info.dev() != device {
        return Err(MARKER);
    }
    for (index, item) in std::fs::read_dir(&worktrees)
        .map_err(|_| MARKER)?
        .enumerate()
    {
        if index >= 100 {
            return Err(LIMIT);
        }
        let admin = item.map_err(|_| MARKER)?.path();
        let info = non_link_metadata(&admin)?.ok_or(MARKER)?;
        if !info.is_dir() || info.dev() != device {
            return Err(MARKER);
        }
        // Before Git can enumerate this sibling, verify its HEAD and any
        // lock explanation with the same opened-handle, bounded, single-link
        // rules as the selected checkout. A missing lock marker is ordinary.
        branch(&admin, common, device)?;
        let locked = admin.join("locked");
        if non_link_metadata(&locked)?.is_some() {
            text(&locked, device)?;
        }
        let pointer = text(&admin.join("gitdir"), device)?;
        let marker = resolve_local(
            &admin,
            Path::new(pointer.trim_end_matches(['\r', '\n'])),
            device,
        )?;
        if !marker.ends_with(".git") {
            return Err(POINTER);
        }
        let reverse = text(&marker, device)?;
        let reverse = reverse
            .strip_prefix("gitdir: ")
            .ok_or(POINTER)?
            .trim_end_matches(['\r', '\n']);
        if resolve_local(marker.parent().ok_or(POINTER)?, Path::new(reverse), device)? != admin {
            return Err(POINTER);
        }
        let common_pointer = text(&admin.join("commondir"), device)?;
        if resolve_local(
            &admin,
            Path::new(common_pointer.trim_end_matches(['\r', '\n'])),
            device,
        )? != common
        {
            return Err(POINTER);
        }
    }
    Ok(())
}

mod standalone;
pub use standalone::{
    scan_direct_candidates, standalone_assess, standalone_scan, with_direct_candidate,
    DirectCandidate, FinderBatch, StandaloneBatch, StandaloneCursor,
};

pub(super) use standalone::{strict_metadata, strict_text};
