//! Standalone and Practice paths never enumerate siblings. The separate
//! Workspace guard checks approved family metadata before a wider Git read.
use std::fs::{self, Metadata};
use std::io;
#[cfg(unix)]
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use super_git_core::git::command::metrics::{self, Kind};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use super_git_core::git::log::read_member_generation;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
};

use super::{digest, CHANGED, LIMIT, UNAVAILABLE};

mod workspace;
pub(super) use workspace::Layout;

type Check<T> = Result<T, &'static str>;
const PRACTICE_ERROR: &str = "Invalid Practice folder. Start with the Practice launcher.";
const STANDALONE: &str = "Choose an exact, standalone checkout without linked worktrees.";
const OUTSIDE_PRACTICE: &str = "Manager Practice can only use worktrees inside its example folder.";
const MAX_CONFIG: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    version: u8,
    digest: String,
}

fn absent(path: &Path) -> Check<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(STANDALONE),
    }
}

fn ordinary(info: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Do not hydrate offline placeholders or traverse reparse points.
        if info.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0 {
            return false;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.is_file() && info.nlink() != 1 {
            return false;
        }
    }
    info.is_dir() || info.is_file()
}

#[cfg(windows)]
fn single_link(file: &fs::File) -> Check<()> {
    use std::os::windows::io::AsRawHandle;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is borrowed from a live file and the output
    // buffer is a writable structure of the Win32 API's required type.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0
    {
        return Err(UNAVAILABLE);
    }
    Ok(())
}

fn same_volume(parent: &Metadata, child: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        parent.dev() == child.dev()
    }
    #[cfg(windows)]
    {
        // A Windows mount point is a reparse point. The core also checks
        // NTFS volume and file ID for the checkout and admin directory.
        ordinary(parent) && ordinary(child)
    }
}

fn directory(path: &Path) -> Check<Metadata> {
    let info = fs::symlink_metadata(path).map_err(|_| STANDALONE)?;
    if !ordinary(&info) || !info.is_dir() {
        return Err(STANDALONE);
    }
    Ok(info)
}

// Do not canonicalize an unchecked alias. On Windows the core accepts
// verbatim local disk paths for generation and opens each component itself.
pub(super) fn exact_path(path: &Path) -> Check<PathBuf> {
    bounded_path(path, None)
}

fn within(path: &Path, boundary: Option<&Path>) -> Check<()> {
    if boundary.is_some_and(|root| !path.starts_with(root)) {
        return Err(OUTSIDE_PRACTICE);
    }
    Ok(())
}

// Check the native example root lexically first. Even validating a Windows
// handle or canonical spelling must not probe an out-of-bounds endpoint.
pub(super) fn bounded_path(path: &Path, boundary: Option<&Path>) -> Check<PathBuf> {
    if !path.is_absolute()
        || path.file_name().is_none()
        || path
            .to_str()
            .is_none_or(|s| s.chars().any(char::is_control))
        || path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
        || path.iter().any(|name| name.eq_ignore_ascii_case(".git"))
    {
        return Err(STANDALONE);
    }
    #[cfg(unix)]
    {
        within(path, boundary)?;
        if path.components().collect::<PathBuf>().as_os_str() != path.as_os_str() {
            return Err(STANDALONE);
        }
        let mut ancestor = PathBuf::new();
        for name in path.iter() {
            ancestor.push(name);
            directory(&ancestor)?;
        }
        if fs::canonicalize(path).map_err(|_| STANDALONE)?.as_os_str() != path.as_os_str() {
            return Err(STANDALONE);
        }
        Ok(path.to_owned())
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(STANDALONE);
        };
        let selected = match prefix.kind() {
            Prefix::Disk(_) => {
                let mut raw = std::ffi::OsString::from(r"\\?\");
                raw.push(path.as_os_str());
                PathBuf::from(raw)
            }
            Prefix::VerbatimDisk(_) => path.to_owned(),
            _ => return Err(STANDALONE),
        };
        within(&selected, boundary)?;
        // This rejects UNC, junctions, path traversal, alternate streams,
        // device paths, aliases, removable drives and non-NTFS volumes.
        read_member_generation(&selected, &selected).map_err(|_| STANDALONE)?;
        Ok(selected)
    }
}

// Bound and validate both the directory entry and the actual handle. Never
// use an untrusted config value as a path or send file contents over IPC.
#[cfg(unix)]
fn small_file(path: &Path, parent: &Metadata, limit: usize) -> Check<Option<Vec<u8>>> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNAVAILABLE),
    };
    if !info.is_file()
        || !ordinary(&info)
        || !same_volume(parent, &info)
        || info.len() > limit as u64
    {
        return Err(UNAVAILABLE);
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let file = options.open(path).map_err(|_| UNAVAILABLE)?;
    let opened = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !opened.is_file()
        || !ordinary(&opened)
        || !same_volume(parent, &opened)
        || opened.len() != info.len()
    {
        return Err(CHANGED);
    }
    {
        use std::os::unix::fs::MetadataExt;
        if info.ino() != opened.ino() {
            return Err(CHANGED);
        }
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 != info.len() {
        return Err(CHANGED);
    }
    Ok(Some(bytes))
}

#[cfg(windows)]
fn small_file(path: &Path, _parent: &Metadata, limit: usize) -> Check<Option<Vec<u8>>> {
    // Let the native core verify the actual canonical opened path and hold
    // every read/list ancestor before any bytes. The renderer supplies no path.
    super_git_core::git::log::read_local_metadata_exact(path, limit).map_err(|_| UNAVAILABLE)
}

pub(super) fn practice_root(root: &Path) -> Check<PathBuf> {
    let root = exact_path(root)?;
    practice_stamp(&root)?;
    Ok(root)
}

fn practice_stamp(root: &Path) -> Check<(String, String)> {
    let repos = root.join("repos");
    let top = directory(root)?;
    if !same_volume(&top, &directory(&repos)?) {
        return Err(PRACTICE_ERROR);
    }
    absent(&root.join(".git"))?;
    absent(&repos.join(".git"))?;
    // Python checks the entire fixture at launch. The marker is not
    // authorization: each fixed checkout still requires full verification.
    let bytes =
        small_file(&root.join(".super-git-log-v1.json"), &top, 512)?.ok_or(PRACTICE_ERROR)?;
    let marker: Marker = serde_json::from_slice(&bytes).map_err(|_| PRACTICE_ERROR)?;
    if marker.version != 1 || !digest(&marker.digest) {
        return Err(PRACTICE_ERROR);
    }
    let generation = read_member_generation(root, &repos).map_err(|_| PRACTICE_ERROR)?;
    Ok((generation, marker.digest))
}

// Git may follow a loose object or a nested reference outside the granted
// directory. Check only these admin namespaces, never the working files.
fn guard_store(path: &Path, admin: &Metadata) -> Check<()> {
    let _phase = metrics::start(Kind::Store);
    let mut pending = vec![(path.to_owned(), 0)];
    let mut remaining = 16_384usize;
    while let Some((current, depth)) = pending.pop() {
        if depth > 32 {
            return Err(LIMIT);
        }
        if !same_volume(admin, &directory(&current)?) {
            return Err(UNAVAILABLE);
        }
        for entry in fs::read_dir(&current).map_err(|_| UNAVAILABLE)? {
            remaining = remaining.checked_sub(1).ok_or(LIMIT)?;
            let child = entry.map_err(|_| UNAVAILABLE)?.path();
            let info = fs::symlink_metadata(&child).map_err(|_| UNAVAILABLE)?;
            if !ordinary(&info) || !same_volume(admin, &info) {
                return Err(UNAVAILABLE);
            }
            #[cfg(windows)]
            if info.is_file() {
                use std::os::windows::fs::OpenOptionsExt;
                let file = fs::OpenOptions::new()
                    .read(true)
                    .access_mode(FILE_READ_ATTRIBUTES)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&child)
                    .map_err(|_| UNAVAILABLE)?;
                single_link(&file)?;
            }
            if info.is_dir() {
                pending.push((child, depth + 1));
            }
        }
    }
    Ok(())
}

pub(super) fn identity(path: &Path, practice: Option<&Path>, member_id: &str) -> Check<String> {
    let admin = path.join(".git");
    if exact_path(path)?.as_os_str() != path.as_os_str()
        || read_member_generation(path, &admin).map_err(|_| CHANGED)? != member_id
    {
        return Err(CHANGED);
    }
    let folder = directory(path)?;
    let info = directory(&admin)?;
    if !same_volume(&folder, &info) {
        return Err(UNAVAILABLE);
    }
    absent(&admin.join("worktrees"))?;
    let mut hash = Sha256::new();
    hash.update(b"super-git.log.reader.v1\0");
    hash.update(member_id.as_bytes());
    if let Some(root) = practice {
        let (generation, stamp) = practice_stamp(root)?;
        if !same_volume(&directory(root)?, &folder) {
            return Err(PRACTICE_ERROR);
        }
        hash.update(generation.as_bytes());
        hash.update(stamp.as_bytes());
    }
    for key in ["config", "config.worktree"] {
        let data = small_file(&admin.join(key), &info, MAX_CONFIG)?;
        if key == "config" && data.is_none() {
            return Err(UNAVAILABLE);
        }
        hash.update([u8::from(data.is_some())]);
        if let Some(data) = data {
            hash.update((data.len() as u64).to_be_bytes());
            hash.update(data);
        }
    }
    for name in ["objects", "refs"] {
        guard_store(&admin.join(name), &info)?;
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_missing_or_malformed_practice_markers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("repos")).unwrap();
        assert!(practice_root(&root).is_err());
        let marker = root.join(".super-git-log-v1.json");
        for raw in ["{}", r#"{"version":1,"digest":"ab"}"#] {
            fs::write(&marker, raw).unwrap();
            assert!(practice_root(&root).is_err());
        }
        let data = serde_json::json!({"version":1, "digest":"e".repeat(64)});
        fs::write(&marker, data.to_string()).unwrap();
        assert_eq!(practice_root(&root).unwrap(), root);
        fs::write(&marker, " ".repeat(513)).unwrap();
        assert!(practice_root(&root).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reject_linked_ancestors_and_store_entries() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let data = root.join("data");
        let nested = data.join("nested");
        fs::create_dir_all(&nested).unwrap();
        symlink(&data, root.join("alias")).unwrap();
        assert!(exact_path(&root.join("alias/nested")).is_err());
        assert!(exact_path(&nested.join("../nested")).is_err());
        assert!(guard_store(&data, &directory(&root).unwrap()).is_ok());
        symlink(&root, nested.join("cycle")).unwrap();
        assert!(guard_store(&data, &directory(&root).unwrap()).is_err());
    }

    #[test]
    fn hard_links_cannot_grant_access_to_external_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let store = root.join("store");
        fs::create_dir(&store).unwrap();
        fs::write(root.join("original"), "private").unwrap();
        let alias = store.join("alias");
        fs::hard_link(root.join("original"), &alias).unwrap();
        let parent = directory(&root).unwrap();
        assert!(small_file(&alias, &parent, MAX_CONFIG).is_err());
        assert!(guard_store(&store, &parent).is_err());
    }
}
