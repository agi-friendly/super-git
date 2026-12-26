//! A locally edited tracking ref is not evidence that an origin knows the
//! commit. The helper only records completed, independently verified reads.
use std::fs::{self, DirBuilder, File};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use super::Target;
use crate::git::worktree::list_worktrees;

#[cfg(test)]
mod tests;

// The application owns this directory alongside its locked session. The
// private helper never accepts a receipt path or a proposed have over stdin.
fn storage(targets: &[Target], create: bool) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("SUPER_GIT_DESKTOP_HOME")?);
    let root = home.join("fetch-bases");
    if !home.is_absolute()
        || fs::canonicalize(&home).ok()?.as_os_str() != home.as_os_str()
        || !private_directory(&home)
        || targets
            .iter()
            .any(|it| home.starts_with(&it.path) || home.starts_with(&it.git_dir))
    {
        return None;
    }
    // A linked checkout can point outside its own folder. Exclude the
    // common store, its main worktree and every registered sibling.
    let trees = list_worktrees(&targets.first()?.path).ok()?;
    if trees.is_empty() || trees.iter().any(|tree| home.starts_with(&tree.path)) {
        return None;
    }
    if let Some(demo) = std::env::var_os("SUPER_GIT_DEMO_ROOT") {
        let demo = fs::canonicalize(demo).ok()?;
        if home != demo.parent()?.join("state") {
            return None;
        }
    }
    // The anonymous file gives the effective filesystem owner without
    // trusting a username inherited from a shell.
    let owner = tempfile::tempfile().ok()?.metadata().ok()?.uid();
    if fs::metadata(&home).ok()?.uid() != owner {
        return None;
    }
    if create && !root.try_exists().ok()? {
        DirBuilder::new().mode(0o700).create(&root).ok()?;
    }
    if !private_directory(&root)
        || fs::metadata(&home).ok()?.uid() != fs::metadata(&root).ok()?.uid()
    {
        return None;
    }
    Some(root)
}

fn private_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.mode() & 0o077 == 0)
}

// Persist neither URLs nor candidate object IDs. A match checks only the
// currently verified upstream tip. The file can never supply a different ID.
fn record(
    root: &Path,
    origin: &str,
    target: &Target,
    salt: &[u8; 32],
) -> Option<(PathBuf, Vec<u8>)> {
    let scope = serde_json::to_vec(&(
        "super-git.fetch-base.v1",
        &target.family,
        &target.instance,
        origin,
        &target.upstream,
    ))
    .ok()?;
    let name = format!("{:x}", Sha256::digest(scope));
    let tip = target.upstream_tip.as_deref()?;
    let mut bound = Sha256::new();
    bound.update(salt);
    bound.update(name.as_bytes());
    bound.update(tip.as_bytes());
    let witness = format!("{:x}", bound.finalize());
    let bytes = serde_json::to_vec(&serde_json::json!({"version":1,"witness":witness})).ok()?;
    Some((root.join(format!("{name}.json")), bytes))
}

fn safe_file(root: &Path, path: &Path) -> Option<fs::Metadata> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_file()
        && meta.nlink() == 1
        && meta.mode() & 0o077 == 0
        && meta.uid() == fs::metadata(root).ok()?.uid())
    .then_some(meta)
}

// Keep a private per-installation salt outside the receipt folder. A
// copied receipt set or a public, reproducible digest is not enough to
// enable negotiation in a new desktop profile. This trusts the local user.
fn profile(root: &Path, create: bool) -> Option<[u8; 32]> {
    let home = root.parent()?;
    let path = home.join("fetch-profile");
    let mut salt = [0u8; 32];
    if create && !path.try_exists().ok()? {
        File::open("/dev/urandom")
            .ok()?
            .read_exact(&mut salt)
            .ok()?;
        let mut temp = NamedTempFile::new_in(home).ok()?;
        temp.write_all(&salt).ok()?;
        temp.as_file().sync_all().ok()?;
        temp.persist_noclobber(&path).ok()?;
    }
    let meta = safe_file(home, &path)?;
    if meta.len() != 32 {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
        return None;
    }
    file.read_exact(&mut salt).ok()?;
    Some(salt)
}

fn matches(root: &Path, origin: &str, target: &Target) -> Option<String> {
    let (path, expected) = record(root, origin, target, &profile(root, false)?)?;
    let meta = safe_file(root, &path)?;
    if meta.len() != expected.len() as u64 {
        return None;
    }
    let file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
        return None;
    }
    let mut data = Vec::new();
    file.take(meta.len() + 1).read_to_end(&mut data).ok()?;
    if data != expected {
        return None;
    }
    target.upstream_tip.clone()
}

pub(super) fn confirmed(origin: &str, targets: &[Target], unique: &[usize]) -> Option<Vec<String>> {
    let root = storage(targets, false)?;
    unique
        .iter()
        .map(|&idx| matches(&root, origin, &targets[idx]))
        .collect()
}

fn save(root: &Path, origin: &str, target: &Target) -> Option<()> {
    let (path, data) = record(root, origin, target, &profile(root, true)?)?;
    if fs::symlink_metadata(&path).is_ok() {
        safe_file(root, &path)?;
        if matches(root, origin, target).is_some() {
            return Some(());
        }
    }
    let mut temp = NamedTempFile::new_in(root).ok()?;
    temp.write_all(&data).ok()?;
    temp.as_file().sync_all().ok()?;
    temp.persist(path).ok()?;
    Some(())
}

pub(super) fn remember(origin: &str, targets: &[Target], unique: &[usize]) -> bool {
    let Some(root) = storage(targets, true) else {
        return false;
    };
    unique
        .iter()
        .all(|&idx| save(&root, origin, &targets[idx]).is_some())
}
