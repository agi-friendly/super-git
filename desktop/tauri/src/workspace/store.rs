//! One private directory and one writer per profile. No automatic recovery
//! from a damaged profile, lost lock or external replacement.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
pub(super) mod legacy;

use super_git_core::git::log::read_member_generation;
use tempfile::NamedTempFile;

#[cfg(windows)]
use super::windows as platform;

pub(super) const UNSAFE: &str =
    "Choose a private local workspace profile outside any Git repository.";
const LOCKED: &str = "This workspace is already open or cannot be locked.";
const STALE: &str = "The workspace file or lock changed. Close and reopen before saving.";
const SAVE: &str = "Could not save the workspace. Your previous session was preserved.";
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(PartialEq)]
struct FileState {
    id: platform::Id,
    bytes: Vec<u8>,
}

pub(super) struct Store {
    dir: PathBuf,
    generation: String,
    lock: File,
    saved: Option<FileState>,
}

#[cfg(unix)]
impl Drop for Store {
    fn drop(&mut self) {
        // A short-lived child can still hold a duplicate between fork and
        // exec. Release our acquired lock on this exact handle, never by
        // reopening the path or deleting a different owner's lock file.
        let _ = self.lock.unlock();
    }
}

impl Store {
    #[cfg(target_os = "macos")]
    pub(super) fn verified_directory(&self) -> Result<&Path, String> {
        if self.observe()? != self.saved {
            return Err(STALE.into());
        }
        Ok(&self.dir)
    }

    pub fn open(dir: &Path) -> Result<Self, String> {
        let dir = platform::profile_path(dir)?;
        if dir
            .file_name()
            .is_none_or(|name| name.eq_ignore_ascii_case(".git"))
        {
            return Err(UNSAFE.into());
        }
        let parent = dir.parent().ok_or(UNSAFE)?;
        #[cfg(target_os = "macos")]
        let existing_copy = legacy::is_copy(parent)?;
        #[cfg(not(target_os = "macos"))]
        let existing_copy = false;
        verify_directory(parent, existing_copy)?;
        if !existing_copy && absent(&dir)? {
            let options = fs::DirBuilder::new();
            #[cfg(unix)]
            let options = {
                use std::os::unix::fs::DirBuilderExt;
                let mut options = options;
                options.mode(0o700);
                options
            };
            options.create(&dir).map_err(|_| UNSAFE)?;
        }
        let generation = verify_directory(&dir, true)?;
        let path = dir.join("workspace.lock");
        // A published copy must never reopen as a new, empty workspace
        // after a lock or state file disappears.
        let lock = guarded_file(&path, !existing_copy)?;
        if lock.metadata().map_err(|_| UNSAFE)?.len() != 0 {
            return Err(UNSAFE.into());
        }
        lock.try_lock().map_err(|_| LOCKED)?;
        let mut store = Self {
            dir,
            generation,
            lock,
            saved: None,
        };
        store.saved = store.observe()?;
        if existing_copy && store.saved.is_none() {
            return Err(STALE.into());
        }
        Ok(store)
    }

    #[cfg(any(
        feature = "fetch-practice",
        feature = "workspace-write-lab",
        feature = "manager-branches",
        feature = "organizer-changes"
    ))]
    pub(super) fn verified_generation(&self) -> Result<&str, String> {
        if self.observe()? != self.saved {
            return Err(STALE.into());
        }
        Ok(&self.generation)
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        self.saved.as_ref().map(|s| s.bytes.as_slice())
    }

    fn observe(&self) -> Result<Option<FileState>, String> {
        if verify_directory(&self.dir, true)? != self.generation {
            return Err(STALE.into());
        }
        // The advisory lock alone cannot detect a new file at the same name.
        let current_lock = guarded_file(&self.dir.join("workspace.lock"), false)?;
        if platform::id(&current_lock)? != platform::id(&self.lock)? {
            return Err(STALE.into());
        }
        let path = self.dir.join("workspace.json");
        if absent(&path)? {
            return Ok(None);
        }
        let file = guarded_file(&path, false)?;
        let id = platform::id(&file)?;
        let len = file.metadata().map_err(|_| UNSAFE)?.len();
        if len > MAX_BYTES as u64 {
            return Err(UNSAFE.into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| UNSAFE)?;
        if len != bytes.len() as u64 {
            return Err(STALE.into());
        }
        Ok(Some(FileState { id, bytes }))
    }

    pub fn save(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let _span = crate::timing::Span::start("host", "save");
        if bytes.len() > MAX_BYTES {
            return Err("This workspace exceeds the 8 MiB profile limit.".into());
        }
        if self.observe()? != self.saved {
            return Err(STALE.into());
        }
        if self.bytes() == Some(bytes.as_slice()) {
            return Ok(());
        }
        let mut tmp = NamedTempFile::new_in(&self.dir).map_err(|_| SAVE)?;
        let id = platform::id(tmp.as_file())?;
        tmp.write_all(&bytes).map_err(|_| SAVE)?;
        tmp.as_file().sync_all().map_err(|_| SAVE)?;
        if self.observe()? != self.saved || platform::id(&guarded_file(tmp.path(), false)?)? != id {
            return Err(STALE.into());
        }
        let path = self.dir.join("workspace.json");
        if self.saved.is_some() {
            tmp.persist(path).map_err(|_| SAVE)?;
        } else {
            tmp.persist_noclobber(path).map_err(|_| SAVE)?;
        }
        #[cfg(unix)]
        File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| {
                "Workspace replaced, but durability could not be confirmed. Reopen before saving."
            })?;
        self.saved = Some(FileState { id, bytes });
        Ok(())
    }
}

fn absent(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(_) => Err(UNSAFE.into()),
    }
}

fn verify_directory(dir: &Path, private: bool) -> Result<String, String> {
    #[cfg(unix)]
    platform::verify_dir(dir, private)?;
    let identity = read_member_generation(dir, dir).map_err(|_| UNSAFE)?;
    #[cfg(windows)]
    platform::verify_dir(dir, private)?;
    for parent in dir.ancestors() {
        if parent
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(".git"))
            || !absent(&parent.join(".git"))?
            || (!absent(&parent.join("HEAD"))? && !absent(&parent.join("objects"))?)
        {
            return Err(UNSAFE.into());
        }
    }
    Ok(identity)
}

fn guarded_file(path: &Path, lock: bool) -> Result<File, String> {
    let create = lock && absent(path)?;
    if !create {
        let info = fs::symlink_metadata(path).map_err(|_| UNSAFE)?;
        if !info.is_file() || (lock && info.len() != 0) {
            return Err(UNSAFE.into());
        }
        platform::ordinary(&info)?;
    }
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create_new(create);
    platform::protect(&mut options);
    let file = options.open(path).map_err(|_| UNSAFE)?;
    let info = file.metadata().map_err(|_| UNSAFE)?;
    if !info.is_file() || (lock && info.len() != 0) {
        return Err(UNSAFE.into());
    }
    platform::id(&file)?;
    Ok(file)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::fs::OFlags;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    pub type Id = (u64, u64);

    pub fn profile_path(path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute()
            || path.file_name().is_none()
            || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(UNSAFE.into());
        }
        Ok(path.to_owned())
    }

    fn private(info: &fs::Metadata) -> bool {
        info.uid() == rustix::process::geteuid().as_raw() && info.mode() & 0o077 == 0
    }

    pub fn verify_dir(dir: &Path, personal: bool) -> Result<(), String> {
        let mut cursor = PathBuf::new();
        for part in dir.components() {
            cursor.push(part);
            let info = fs::symlink_metadata(&cursor).map_err(|_| UNSAFE)?;
            if !info.is_dir() || (personal && cursor == dir && !private(&info)) {
                return Err(UNSAFE.into());
            }
        }
        if fs::canonicalize(dir).map_err(|_| UNSAFE)?.as_os_str() != dir.as_os_str() {
            return Err(UNSAFE.into());
        }
        Ok(())
    }

    pub fn protect(options: &mut OpenOptions) {
        options
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }

    pub fn ordinary(info: &fs::Metadata) -> Result<(), String> {
        if !private(info) || info.nlink() != 1 {
            return Err(UNSAFE.into());
        }
        Ok(())
    }

    pub fn id(file: &File) -> Result<Id, String> {
        let info = file.metadata().map_err(|_| UNSAFE)?;
        ordinary(&info)?;
        Ok((info.dev(), info.ino()))
    }
}

#[cfg(all(test, unix))]
#[test]
fn only_the_live_store_holds_the_profile_lock() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap().join("new-profile");
    let first = Store::open(&dir).unwrap();
    // Model the descriptor that a concurrently spawned reader holds
    // briefly between fork and exec. No second writer is permitted.
    let inherited = first.lock.try_clone().unwrap();
    assert_eq!(Store::open(&dir).err().as_deref(), Some(LOCKED));
    drop(first);
    let second = Store::open(&dir).unwrap();
    drop(inherited);
    assert_eq!(Store::open(&dir).err().as_deref(), Some(LOCKED));
    drop(second);
    assert!(Store::open(&dir).is_ok());
}
