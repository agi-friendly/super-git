//! Local fixed-volume read-only identity. Do not use this as write approval.
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{
    ffi::OsStringExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Win32::Storage::FileSystem::*;

use super::invalid;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Identity {
    pub volume: u64,
    pub id: [u8; 16],
    pub created: u64,
    pub links: u32,
    pub size: u64,
    pub directory: bool,
}

fn info(file: &File) -> io::Result<Identity> {
    let handle = file.as_raw_handle();
    let mut base = BY_HANDLE_FILE_INFORMATION::default();
    let mut id = FILE_ID_INFO::default();
    // Both output buffers are correctly sized and valid for the calls.
    if unsafe {
        GetFileInformationByHandle(handle, &mut base) == 0
            || GetFileInformationByHandleEx(
                handle,
                FileIdInfo,
                (&mut id as *mut FILE_ID_INFO).cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            ) == 0
    } {
        return Err(io::Error::last_os_error());
    }
    if base.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || id.FileId.Identifier == [0; 16]
    {
        return Err(invalid(
            "Reparse points or unverifiable file IDs are not supported.",
        ));
    }
    Ok(Identity {
        volume: id.VolumeSerialNumber,
        id: id.FileId.Identifier,
        created: (u64::from(base.ftCreationTime.dwHighDateTime) << 32)
            | u64::from(base.ftCreationTime.dwLowDateTime),
        links: base.nNumberOfLinks,
        size: (u64::from(base.nFileSizeHigh) << 32) | u64::from(base.nFileSizeLow),
        directory: base.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
    })
}

fn final_path(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let n = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            0,
        )
    };
    if n == 0 || n as usize >= buffer.len() {
        return Err(invalid("Cannot resolve the opened local path."));
    }
    buffer.truncate(n as usize);
    Ok(PathBuf::from(OsString::from_wide(&buffer)))
}

fn open(path: &Path, read: bool, share_write: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    if !read {
        options.access_mode(FILE_READ_ATTRIBUTES);
    }
    options
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT
                | FILE_FLAG_BACKUP_SEMANTICS
                | if share_write {
                    0
                } else {
                    FILE_FLAG_OPEN_NO_RECALL
                },
        )
        .share_mode(FILE_SHARE_READ | if share_write { FILE_SHARE_WRITE } else { 0 })
        .open(path)
}

fn open_component(path: &Path, read: bool, share_write: bool) -> io::Result<(File, Identity)> {
    if share_write {
        let file = open(path, read, true)?;
        let identity = info(&file)?;
        return Ok((file, identity));
    }
    // Metadata-only first, so a known offline/reparse entry is never opened
    // for data. A second actual read/list handle establishes sharing checks.
    let probe = open(path, false, true)?;
    let before = info(&probe)?;
    if probe.metadata()?.file_attributes() & FILE_ATTRIBUTE_OFFLINE != 0
        || final_path(&probe)?.as_os_str() != path.as_os_str()
    {
        return Err(invalid("Unsupported or nonexact discovery path."));
    }
    let data = open(path, true, false)?;
    let after = info(&data)?;
    if before != after
        || data.metadata()?.file_attributes() & FILE_ATTRIBUTE_OFFLINE != 0
        || final_path(&data)?.as_os_str() != path.as_os_str()
    {
        return Err(invalid("Discovery path changed during open."));
    }
    Ok((data, after))
}

// Require an absolute DOS disk spelling and walk every component while
// holding parent metadata handles (not a rename/delete lock). Reject UNC/device names,
// ADS, dot traversal, trailing dot/space, and any reparse point.
pub(super) fn checked(path: &Path, read: bool) -> io::Result<(PathBuf, File, Identity)> {
    let (name, file, identity, _) = checked_held(path, read, true)?;
    Ok((name, file, identity))
}

// Discovery retains read/listing handles and refuses sharing writes. Metadata-only
// FILE_READ_ATTRIBUTES handles are not sufficient to deny rename on Windows.
// The existing direct reader retains its original access semantics.
pub(super) fn checked_held(
    path: &Path,
    read: bool,
    share_write: bool,
) -> io::Result<(PathBuf, File, Identity, Vec<File>)> {
    let mut parts = path.components();
    let drive = match parts.next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err(invalid("Only local fixed-volume paths are supported.")),
        },
        _ => return Err(invalid("An exact absolute local path is required.")),
    };
    if parts.next() != Some(Component::RootDir) {
        return Err(invalid("An exact absolute local path is required."));
    }
    let disk = format!("{}:\\", char::from(drive));
    let drive_wide: Vec<u16> = disk.encode_utf16().chain([0]).collect();
    // DRIVE_FIXED is 3. Refuse network, removable, and unknown volumes.
    if unsafe { GetDriveTypeW(drive_wide.as_ptr()) } != 3 {
        return Err(invalid("Only local fixed-volume paths are supported."));
    }
    let mut current = PathBuf::from(format!("\\\\?\\{disk}"));
    let (root, root_id) = open_component(&current, false, share_write)?;
    // File IDs and creation times are supported on the tested NTFS volume.
    let mut fs_name = [0u16; 32];
    if unsafe {
        GetVolumeInformationByHandleW(
            root.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    } == 0
        || !fs_name.starts_with(&[78, 84, 70, 83, 0])
    {
        return Err(invalid("Only local NTFS identity is supported."));
    }
    let mut ancestors = vec![root];
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(invalid("Unsafe local path component."));
        };
        let name = name
            .to_str()
            .ok_or_else(|| invalid("Unsupported local path."))?;
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
        if reserved
            || name.is_empty()
            || name.ends_with(['.', ' '])
            || name.contains([':', '/', '\\', '\0', '\r', '\n'])
        {
            return Err(invalid("Unsafe local path component."));
        }
        current.push(name);
        let last = parts.peek().is_none();
        let (file, identity) = open_component(&current, last && read, share_write)?;
        if identity.volume != root_id.volume || (!last && !identity.directory) {
            return Err(invalid("Unexpected local volume or directory."));
        }
        if last {
            let canonical = final_path(&file)?;
            return Ok((canonical, file, identity, ancestors));
        }
        ancestors.push(file);
    }
    let file = ancestors.pop().unwrap();
    Ok((final_path(&file)?, file, root_id, ancestors))
}

pub(super) fn directory(path: &Path) -> io::Result<(PathBuf, Identity)> {
    let (path, _, id) = checked(path, false)?;
    if !id.directory {
        return Err(invalid("Expected a local directory."));
    }
    Ok((path, id))
}

pub(super) fn same_directory(a: &Path, b: &Path) -> bool {
    match (directory(a), directory(b)) {
        (Ok((a, left)), Ok((b, right))) => {
            a.as_os_str() == b.as_os_str()
                && left.volume == right.volume
                && left.id == right.id
                && left.created == right.created
        }
        _ => false,
    }
}

pub(super) fn generation(path: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let (_, id) = directory(path)?;
    let mut hash = Sha256::new();
    hash.update(b"super-git.windows-read-instance.v1\0");
    hash.update(id.volume.to_be_bytes());
    hash.update(id.id);
    hash.update(id.created.to_be_bytes());
    Ok(format!("sha256:{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_handle_identity_and_replacement() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("Original");
        std::fs::create_dir(&original).unwrap();
        let (canonical, first) = directory(&original).unwrap();
        assert!(same_directory(&original, &canonical));
        let slash = PathBuf::from(original.to_str().unwrap().replace('\\', "/"));
        assert!(same_directory(&original, &slash));
        let moved = root.path().join("Retained-original");
        std::fs::rename(&original, &moved).unwrap();
        std::fs::create_dir(&original).unwrap();
        let (_, second) = directory(&original).unwrap();
        assert_ne!(first.id, second.id);
        assert!(!same_directory(&original, &moved));
    }

    #[test]
    fn refuses_remote_device_and_unsafe_components_without_opening_them() {
        for path in [
            r"\\invalid.invalid\share\repo",
            r"\\?\UNC\invalid.invalid\share\repo",
            r"\\.\PhysicalDrive0",
            r"C:relative",
            r"C:\super-git-invalid:stream",
        ] {
            assert!(directory(Path::new(path)).is_err(), "{path}");
        }
    }
}
