//! macOS native-only destination guard and atomic no-overwrite creation.
//! All operations use a no-follow parent descriptor. The temporary artifact
//! is private and fully synced before linkat publishes the final name.
use super::{
    digest_ok, Artifact, Forbidden, NativeChoice, Saved, DESTINATION, EXISTS, SAVE_FAILED,
    UNCERTAIN,
};
use rustix::fd::OwnedFd;
use rustix::fs::{
    fstat, fstatfs, linkat, open, openat, statat, unlinkat, AtFlags, FileType, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use std::ffi::{c_int, c_void, OsString};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

const OPEN_DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);
const LOCAL: u32 = 0x1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    dev: u64,
    ino: u64,
}

fn id(stat: &Stat) -> Identity {
    Identity {
        dev: stat.st_dev as u64,
        ino: stat.st_ino,
    }
}

pub(super) struct Parent {
    fd: OwnedFd,
    pub(super) id: Identity,
    leaf: OsString,
}

fn exists(fd: &OwnedFd, name: impl rustix::path::Arg) -> Result<bool, String> {
    match statat(fd, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(Errno::NOENT) => Ok(false),
        Err(_) => Err(DESTINATION.into()),
    }
}

fn folded_inside(path: &Path, root: &Path) -> bool {
    if path.starts_with(root) {
        return true;
    }
    // Conservative spelling screen for case-insensitive volumes. Actual
    // opened directory IDs below additionally catch Unicode/case aliases.
    let mut chosen = path.components();
    root.components().all(|component| {
        chosen.next().is_some_and(|part| {
            component.as_os_str().to_string_lossy().to_lowercase()
                == part.as_os_str().to_string_lossy().to_lowercase()
        })
    })
}

fn excluded_ids(registered: &Forbidden) -> Result<Vec<Identity>, String> {
    let mut ids = Vec::new();
    'registered: for root in &registered.0 {
        // A stale ancestor might now redirect a previously registered
        // path. Do not follow it even to obtain an exclusion identity.
        let mut dir = open("/", OPEN_DIR, Mode::empty()).map_err(|_| DESTINATION)?;
        for part in root.iter().skip(1) {
            dir = match openat(&dir, part, OPEN_DIR, Mode::empty()) {
                Ok(fd) => fd,
                Err(Errno::NOENT) => continue 'registered,
                Err(_) => return Err(DESTINATION.into()),
            };
            if fstatfs(&dir).map_err(|_| DESTINATION)?.f_flags & LOCAL == 0 {
                return Err(DESTINATION.into());
            }
        }
        ids.push(id(&fstat(&dir).map_err(|_| DESTINATION)?));
    }
    Ok(ids)
}

fn marker_free(fd: &OwnedFd, identity: Identity, excluded: &[Identity]) -> Result<(), String> {
    if excluded.contains(&identity)
        || exists(fd, ".git")?
        || (exists(fd, "HEAD")? && exists(fd, "objects")?)
    {
        return Err(DESTINATION.into());
    }
    Ok(())
}

pub(super) fn validate(path: &Path, registered: &Forbidden, new: bool) -> Result<Parent, String> {
    if !path.is_absolute()
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        || path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
        || path.iter().any(|part| part.eq_ignore_ascii_case(".git"))
        || path
            .to_str()
            .is_none_or(|s| s.chars().any(char::is_control))
        || path.extension().is_none_or(|ext| ext != "patch")
        || registered.0.iter().any(|root| folded_inside(path, root))
    {
        return Err(DESTINATION.into());
    }
    let leaf = path.file_name().ok_or(DESTINATION)?.to_owned();
    let parent = path.parent().ok_or(DESTINATION)?;
    let excluded = excluded_ids(registered)?;
    let mut fd = open("/", OPEN_DIR, Mode::empty()).map_err(|_| DESTINATION)?;
    marker_free(&fd, id(&fstat(&fd).map_err(|_| DESTINATION)?), &excluded)?;
    for component in parent.iter().skip(1) {
        let next = openat(&fd, component, OPEN_DIR, Mode::empty()).map_err(|_| DESTINATION)?;
        if fstatfs(&next).map_err(|_| DESTINATION)?.f_flags & LOCAL == 0 {
            return Err(DESTINATION.into());
        }
        marker_free(
            &next,
            id(&fstat(&next).map_err(|_| DESTINATION)?),
            &excluded,
        )?;
        fd = next;
    }
    let stat = fstat(&fd).map_err(|_| DESTINATION)?;
    // No shared-writable final folder; do not create a private file where
    // another account can unconditionally replace or delete its name.
    if u64::from(stat.st_uid) != u64::from(rustix::process::getuid().as_raw())
        || stat.st_mode & 0o022 != 0
        || FileType::from_raw_mode(stat.st_mode) != FileType::Directory
    {
        return Err(DESTINATION.into());
    }
    // POSIX mode alone does not expose a macOS extended ACL that grants
    // another account write/delete rights. Be conservative at the selected
    // parent; it is not a general shared-folder export capability.
    require_no_extended_acl(&fd).map_err(|_| DESTINATION)?;
    if new && exists(&fd, &leaf)? {
        return Err(EXISTS.into());
    }
    Ok(Parent {
        fd,
        id: id(&stat),
        leaf,
    })
}

fn require_no_extended_acl(file: &impl AsRawFd) -> Result<(), String> {
    // Darwin acl_get_fd_np(ACL_TYPE_EXTENDED) returns ENOENT for no ACL.
    // Reject even an ordinary inherited ACL rather than risk granting
    // another principal access to patch bytes through inheritance.
    extern "C" {
        fn acl_get_fd_np(fd: c_int, acl_type: c_int) -> *mut c_void;
        fn acl_free(object: *mut c_void) -> c_int;
    }
    // SAFETY: live file descriptor; returned ACL handle is freed exactly once.
    unsafe {
        let acl = acl_get_fd_np(file.as_raw_fd(), 0x100);
        if !acl.is_null() {
            acl_free(acl);
            return Err(SAVE_FAILED.into());
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(Errno::NOENT.raw_os_error()) {
            return Err(SAVE_FAILED.into());
        }
    }
    Ok(())
}

fn same_file(fd: &OwnedFd, name: &OsString, expected: Identity) -> bool {
    statat(fd, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|stat| {
        id(&stat) == expected && FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
    })
}

struct TempLink<'a> {
    dir: &'a OwnedFd,
    name: OsString,
    identity: Identity,
    removed: bool,
}

impl TempLink<'_> {
    fn remove(&mut self) -> Result<(), String> {
        if !same_file(self.dir, &self.name, self.identity) {
            return Err(UNCERTAIN.into());
        }
        unlinkat(self.dir, &self.name, AtFlags::empty()).map_err(|_| UNCERTAIN)?;
        self.removed = true;
        Ok(())
    }
}

impl Drop for TempLink<'_> {
    fn drop(&mut self) {
        if !self.removed && same_file(self.dir, &self.name, self.identity) {
            let _ = unlinkat(self.dir, &self.name, AtFlags::empty());
        }
    }
}

fn bytes_equal(file: &mut File, artifact: &Artifact) -> bool {
    if file.seek(SeekFrom::Start(0)).is_err() {
        return false;
    }
    let mut bytes = Vec::new();
    file.take(artifact.bytes.len() as u64 + 1)
        .read_to_end(&mut bytes)
        .is_ok()
        && bytes == artifact.bytes
}

pub(super) fn commit(
    choice: NativeChoice,
    artifact: &Artifact,
    registered: &Forbidden,
) -> Result<Saved, String> {
    if !digest_ok(artifact) || choice.digest != artifact.sha256 {
        return Err(SAVE_FAILED.into());
    }
    let parent = validate(&choice.path, registered, true)?;
    if parent.id != choice.parent {
        return Err(UNCERTAIN.into());
    }
    let name = OsString::from(format!(".super-git-patch-{}.tmp", Uuid::new_v4()));
    let flags = OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let fd = openat(&parent.fd, &name, flags, Mode::RUSR | Mode::WUSR).map_err(|_| SAVE_FAILED)?;
    let mut file = File::from(fd);
    let before = fstat(file.as_fd()).map_err(|_| SAVE_FAILED)?;
    let expected = id(&before);
    let mut temporary = TempLink {
        dir: &parent.fd,
        name,
        identity: expected,
        removed: false,
    };
    if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile
        || before.st_nlink != 1
        || before.st_mode & 0o077 != 0
        || u64::from(before.st_uid) != u64::from(rustix::process::getuid().as_raw())
    {
        return Err(SAVE_FAILED.into());
    }
    require_no_extended_acl(&file)?;
    file.write_all(&artifact.bytes).map_err(|_| SAVE_FAILED)?;
    file.sync_all().map_err(|_| SAVE_FAILED)?;
    let after = fstat(file.as_fd()).map_err(|_| SAVE_FAILED)?;
    if id(&after) != expected
        || after.st_nlink != 1
        || after.st_size as usize != artifact.bytes.len()
        || after.st_mode & 0o077 != 0
        || !same_file(&parent.fd, &temporary.name, expected)
    {
        return Err(SAVE_FAILED.into());
    }
    require_no_extended_acl(&file)?;
    if !bytes_equal(&mut file, artifact) {
        return Err(SAVE_FAILED.into());
    }
    // Reopen the exact native choice and check known repositories again
    // before publication. A directory rename/replacement is not consent.
    let rechecked = validate(&choice.path, registered, true)?;
    if rechecked.id != parent.id {
        return Err(UNCERTAIN.into());
    }
    // Atomic no-overwrite. A link, existing file or racing creator at the
    // destination causes EEXIST. There is never a fallback partial write.
    match linkat(
        &parent.fd,
        &temporary.name,
        &parent.fd,
        &parent.leaf,
        AtFlags::empty(),
    ) {
        Ok(()) => (),
        Err(Errno::EXIST) => return Err(EXISTS.into()),
        Err(_) => return Err(SAVE_FAILED.into()),
    }
    // Publication is irreversible here without risking removal of someone
    // else's file. If the folder moved after the last check, report uncertainty,
    // never unlink the chosen destination or claim the new path was saved.
    let confirmed = validate(&choice.path, registered, false);
    if !same_file(&parent.fd, &parent.leaf, expected) || !confirmed.is_ok_and(|p| p.id == parent.id)
    {
        return Err(UNCERTAIN.into());
    }
    temporary.remove()?;
    if !same_file(&parent.fd, &parent.leaf, expected)
        || !bytes_equal(&mut file, artifact)
        || fstat(file.as_fd()).map_err(|_| UNCERTAIN)?.st_nlink != 1
    {
        return Err(UNCERTAIN.into());
    }
    Ok(Saved {
        size: artifact.bytes.len(),
        sha256: artifact.sha256.clone(),
    })
}
