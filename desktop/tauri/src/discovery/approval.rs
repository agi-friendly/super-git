//! Detect an earlier member changing while later members of the same
//! confirmation are verified. No Git invocation or pointer resolution here.
use crate::reader::Checkout;

use super::*;

pub fn approval_witness(root: &Path, entry: &Checkout) -> Result<String, String> {
    if entry
        .scope
        .as_ref()
        .is_none_or(|s| s.root.as_os_str() != root.as_os_str())
    {
        return Err(CHANGED.into());
    }
    let parent = Folder::root(root)?;
    Ok(witness(&parent, &entry.path, &entry.git_dir, entry.main)?)
}

fn exact_components<'a>(root: &Folder, path: &'a Path) -> Check<Vec<&'a str>> {
    let relative = path.strip_prefix(&root.path).map_err(|_| CHANGED)?;
    let parts = relative
        .to_str()
        .ok_or(CHANGED)?
        .split('/')
        .collect::<Vec<_>>();
    if root.path.join(relative).as_os_str() != path.as_os_str()
        || parts
            .iter()
            .any(|name| !literal(name) || matches!(*name, "." | ".."))
    {
        return Err(CHANGED);
    }
    Ok(parts)
}

fn scoped_child(parent: &Folder, name: &str) -> Check<Folder> {
    let info = metadata(&parent.fd, name)?.ok_or(CHANGED)?;
    if info.st_dev != parent.info.st_dev {
        return Err(VOLUME);
    }
    let child = parent.open_child(name, &info)?;
    if child.path.as_os_str() != parent.path.join(name).as_os_str() {
        return Err(CHANGED);
    }
    Ok(child)
}

fn file(hash: &mut Sha256, folder: &Folder, name: &str, required: bool) -> Check<()> {
    match metadata(&folder.fd, name)? {
        Some(info)
            if info.st_dev == folder.info.st_dev
                && FileType::from_raw_mode(info.st_mode) == FileType::RegularFile
                && info.st_nlink == 1 =>
        {
            hash.update([1]);
            stamp(hash, &info);
        }
        None if !required => hash.update([0]),
        _ => return Err(CHANGED),
    }
    Ok(())
}

pub(super) fn witness(root: &Folder, checkout: &Path, admin: &Path, main: bool) -> Check<String> {
    // Check both paths lexically before opening even the first descendant.
    // An admin path is native evidence from the proposal, never the contents
    // of an untrusted gitfile at registration time.
    let member = exact_components(root, checkout)?;
    let dirs = exact_components(root, admin)?;
    let common = match dirs.as_slice() {
        [prefix @ .., ".git"] if main && prefix == member => prefix.len(),
        [prefix @ .., ".git", "worktrees", _] if !main && !prefix.is_empty() => prefix.len(),
        _ => return Err(CHANGED),
    };
    if member.len() > DEPTH || member.iter().any(|name| name.eq_ignore_ascii_case(".git")) {
        return Err(CHANGED);
    }
    let mut hash = Sha256::new();
    hash.update(b"super-git.discovery.approval.v1");
    hash.update(root.root_id());
    let mut current = None;
    for (index, name) in member.iter().enumerate() {
        let child = scoped_child(current.as_ref().unwrap_or(root), name)?;
        if skip(name, &child.info) || child.marker()?.is_some() != (index + 1 == member.len()) {
            return Err(CHANGED);
        }
        stamp(&mut hash, &child.info);
        current = Some(child);
    }
    if !main {
        file(&mut hash, &current.ok_or(CHANGED)?, ".git", true)?;
    }
    let mut current = None;
    for (index, name) in dirs.iter().enumerate() {
        let child = scoped_child(current.as_ref().unwrap_or(root), name)?;
        if index < common
            && (name.eq_ignore_ascii_case(".git")
                || child.marker()?.is_some() != (index + 1 == common))
        {
            return Err(CHANGED);
        }
        stamp(&mut hash, &child.info);
        if index == common {
            file(&mut hash, &child, "config", true)?;
            file(&mut hash, &child, "config.worktree", false)?;
            file(&mut hash, &child, "HEAD", true)?;
        }
        current = Some(child);
    }
    if !main {
        let slot = current.ok_or(CHANGED)?;
        for name in ["HEAD", "commondir", "gitdir"] {
            file(&mut hash, &slot, name, true)?;
        }
        file(&mut hash, &slot, "config.worktree", false)?;
    }
    Ok(format!("{:x}", hash.finalize()))
}
