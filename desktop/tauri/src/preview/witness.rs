//! Observe only ordinary files in the approved example. Resolve each
//! component against its open parent, including the index directory.
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use rustix::fs::{open, openat, Mode, OFlags};
use sha2::{Digest, Sha256};

use super::{FileChange, Version, STALE, UNSUPPORTED};

const MAX_BYTES: u64 = 8 * 1024 * 1024;
const FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

#[derive(PartialEq)]
pub(crate) struct Witness {
    index: FileState,
    files: Vec<FileState>,
}

#[derive(PartialEq)]
struct FileState {
    inode: u64,
    mode: u32,
    hash: String,
}

impl Witness {
    pub(crate) fn index_hash(&self) -> &str {
        &self.index.hash
    }
}

fn directory(path: &Path) -> Result<File, String> {
    if !path.is_absolute() {
        return Err(UNSUPPORTED.into());
    }
    let flags = FLAGS | OFlags::DIRECTORY;
    let mut dir = File::from(open("/", flags, Mode::empty()).map_err(|_| STALE)?);
    for part in path.components().skip(1) {
        let Component::Normal(name) = part else {
            return Err(UNSUPPORTED.into());
        };
        dir = openat(dir, name, flags, Mode::empty())
            .map_err(|_| STALE)?
            .into();
    }
    Ok(dir)
}

fn file(root: &File, path: &str, budget: &mut u64) -> Result<FileState, String> {
    let device = root.metadata().map_err(|_| STALE)?.dev();
    let mut dir = root.try_clone().map_err(|_| STALE)?;
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(UNSUPPORTED.into());
        };
        let last = parts.peek().is_none();
        let flags = if last {
            FLAGS
        } else {
            FLAGS | OFlags::DIRECTORY
        };
        let entry = File::from(openat(dir, name, flags, Mode::empty()).map_err(|_| STALE)?);
        let meta = entry.metadata().map_err(|_| STALE)?;
        if meta.dev() != device {
            return Err(STALE.into());
        }
        if !last {
            dir = entry;
            continue;
        }
        if !meta.is_file() || meta.nlink() != 1 || meta.len() > *budget {
            return Err(UNSUPPORTED.into());
        }
        let mut bytes = Vec::new();
        entry
            .take(meta.len() + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| STALE)?;
        if bytes.len() as u64 != meta.len() {
            return Err(STALE.into());
        }
        *budget -= meta.len();
        return Ok(FileState {
            inode: meta.ino(),
            mode: meta.mode(),
            hash: format!("{:x}", Sha256::digest(bytes)),
        });
    }
    Err(UNSUPPORTED.into())
}

pub(crate) fn read(
    path: &Path,
    rows: &[FileChange],
    version: Version,
    selected: &[String],
) -> Result<Witness, String> {
    let root = directory(path)?;
    let mut budget = MAX_BYTES;
    let index = file(&root, ".git/index", &mut budget)?;
    let mut files = vec![];
    budget = MAX_BYTES;
    for row in rows {
        // Untracked content is outside a commit review. Only a Working
        // choice on that specific row may include its bytes.
        if row.index == '?' && !(version == Version::Working && selected.contains(&row.path)) {
            continue;
        }
        if row.worktree != 'D' && row.index != 'D' {
            files.push(file(&root, &row.path, &mut budget)?);
        }
    }
    Ok(Witness { index, files })
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use super::*;

    #[test]
    fn compare_bytes_even_if_size_and_status_stay_the_same() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap();
        let root = directory(&path).unwrap();
        fs::write(path.join("item"), b"old").unwrap();
        let mut budget = 6;
        let old = file(&root, "item", &mut budget).unwrap();
        fs::write(path.join("item"), b"new").unwrap();
        let new = file(&root, "item", &mut budget).unwrap();
        assert_ne!(old.hash, new.hash);
        assert!(file(&root, "item", &mut budget).is_err());
    }

    #[test]
    fn no_redirected_or_multiply_linked_input() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap();
        let root = directory(&path).unwrap();
        fs::create_dir(path.join("files")).unwrap();
        fs::write(path.join("files/one"), b"text").unwrap();
        symlink("files", path.join("alias")).unwrap();
        symlink("files/one", path.join("redirect")).unwrap();
        let mut budget = MAX_BYTES;
        assert!(file(&root, "files/one", &mut budget).is_ok());
        assert!(directory(&path.join("alias")).is_err());
        for name in ["alias/one", "redirect", "files", "../other", "/absolute"] {
            assert!(file(&root, name, &mut budget).is_err());
        }
        fs::hard_link(path.join("files/one"), path.join("second")).unwrap();
        assert!(file(&root, "files/one", &mut budget).is_err());
    }
}
