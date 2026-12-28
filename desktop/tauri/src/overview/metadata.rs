//! Scope the extra metadata read by the overview engine. The main history
//! reader already guards objects, refs and worktree pointers.
use super::{Checkout, Repository, LIMIT, UNAVAILABLE};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

pub(super) fn verify(checkout: &Checkout, repo: &Repository) -> Result<(), String> {
    let admin = &checkout.git_dir;
    let common = if checkout.main {
        admin.as_path()
    } else {
        admin.parent().and_then(Path::parent).ok_or(UNAVAILABLE)?
    };
    let device = fs::symlink_metadata(admin).map_err(|_| UNAVAILABLE)?.dev();
    // Git's log defaults can consult a worktree mailmap. This view has
    // no permission to inspect its contents, even when it is a regular file.
    if !matches!(fs::symlink_metadata(checkout.path.join(".mailmap")),
        Err(e) if e.kind() == io::ErrorKind::NotFound)
    {
        return Err(UNAVAILABLE.into());
    }
    // Only a direct HEAD is suitable for deriving branch.<name>.merge.
    let head = admin.join("HEAD");
    let info = fs::symlink_metadata(&head).map_err(|_| UNAVAILABLE)?;
    if !info.is_file() || info.dev() != device || info.nlink() != 1 || info.len() > 4096 {
        return Err(UNAVAILABLE.into());
    }
    let mut raw = String::new();
    fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(head)
        .map_err(|_| UNAVAILABLE)?
        .take(4097)
        .read_to_string(&mut raw)
        .map_err(|_| UNAVAILABLE)?;
    let expected = match (&repo.branch, &repo.head) {
        (Some(branch), _) => format!("ref: refs/heads/{branch}"),
        (None, Some(tip)) => tip.clone(),
        _ => return Err(UNAVAILABLE.into()),
    };
    if raw.strip_suffix('\n').unwrap_or(&raw) != expected {
        return Err(UNAVAILABLE.into());
    }

    // Reflog lookup and operation detection can read files not covered
    // by the ordinary history reader, including sequencer/todo.
    for name in ["logs", "remotes", "branches"] {
        check_tree(&common.join(name), device)?;
    }
    if admin != common {
        check_tree(&admin.join("logs"), device)?;
    }
    for name in [
        "sequencer",
        "rebase-merge",
        "rebase-apply",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "MERGE_HEAD",
        "BISECT_LOG",
    ] {
        check_tree(&admin.join(name), device)?;
    }
    Ok(())
}

fn check_tree(root: &Path, device: u64) -> Result<(), String> {
    let mut pending = vec![(root.to_owned(), 0)];
    let mut budget = 16_384usize;
    while let Some((path, depth)) = pending.pop() {
        let info = match fs::symlink_metadata(&path) {
            Err(e) if depth == 0 && e.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other.map_err(|_| UNAVAILABLE)?,
        };
        if info.dev() != device || !(info.is_dir() || info.is_file() && info.nlink() == 1) {
            return Err(UNAVAILABLE.into());
        }
        if depth > 32 || info.len() > 16 * 1024 * 1024 {
            return Err(LIMIT.into());
        }
        if info.is_dir() {
            for entry in fs::read_dir(&path).map_err(|_| UNAVAILABLE)? {
                budget = budget.checked_sub(1).ok_or(LIMIT)?;
                pending.push((entry.map_err(|_| UNAVAILABLE)?.path(), depth + 1));
            }
        }
    }
    Ok(())
}
