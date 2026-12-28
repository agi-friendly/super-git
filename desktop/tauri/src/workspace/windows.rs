//! Use the launcher's local profile, without modifying its inherited ACL.
//! The core's directory verifier handles drive, NTFS and ancestor identity.
use std::fs::{File, Metadata, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};

use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
};

use super::store::UNSAFE;

pub(crate) mod acl;
use acl::private;

pub type Id = (u32, u32, u32);

pub fn profile_path(path: &Path) -> Result<PathBuf, String> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(UNSAFE.into());
    };
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return Err(UNSAFE.into());
    };
    if !path.is_absolute()
        || name.ends_with(['.', ' '])
        || name.contains([':', '/', '\\', '\0'])
        || name.chars().any(char::is_control)
        || name.eq_ignore_ascii_case(".git")
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
    {
        return Err(UNSAFE.into());
    }
    match prefix.kind() {
        Prefix::Disk(_) => {
            let mut raw = std::ffi::OsString::from(r"\\?\");
            raw.push(path.as_os_str());
            Ok(raw.into())
        }
        Prefix::VerbatimDisk(_) => Ok(path.to_owned()),
        _ => Err(UNSAFE.into()),
    }
}

pub fn verify_dir(dir: &Path, personal: bool) -> Result<(), String> {
    if personal {
        let handle = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
            .map_err(|_| UNSAFE)?;
        ordinary(&handle.metadata().map_err(|_| UNSAFE)?)?;
        private(&handle)?;
    }
    Ok(())
}

pub fn protect(options: &mut OpenOptions) {
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
}

pub fn ordinary(info: &Metadata) -> Result<(), String> {
    if info.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0 {
        return Err(UNSAFE.into());
    }
    Ok(())
}

pub fn id(file: &File) -> Result<Id, String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is borrowed from a live file and the result is sized by Win32.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0
    {
        return Err(UNSAFE.into());
    }
    private(file)?;
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

// Only synthetic objects in tempdir. These tests neither read nor change
// an existing profile's ACL.
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::ptr::null_mut;
    use tempfile::tempdir;
    use windows_sys::Win32::Security::*;

    fn set_test_acl(file: &File, broad: bool) {
        // GENERIC_ALL for the current owner; READ_CONTROL for Everyone only
        // on the empty disposable negative-control directory.
        let mut acl = [0_u64; 64];
        let mut sd = [0_u64; 16];
        let acl = acl.as_mut_ptr().cast::<ACL>();
        let sd = sd.as_mut_ptr().cast();
        // SAFETY: the allocated arrays are aligned, larger than both
        // descriptors, and kept alive through SetKernelObjectSecurity.
        unsafe {
            assert_ne!(InitializeAcl(acl, 512, ACL_REVISION), 0);
            let trustees = [
                (WinCreatorOwnerRightsSid, 0x10000000),
                (WinWorldSid, 0x00020000),
            ];
            for (kind, rights) in trustees.into_iter().take(if broad { 2 } else { 1 }) {
                let mut sid = [0_u64; 9];
                let mut size = SECURITY_MAX_SID_SIZE;
                assert_ne!(
                    CreateWellKnownSid(kind, null_mut(), sid.as_mut_ptr().cast(), &mut size),
                    0
                );
                assert_ne!(
                    AddAccessAllowedAce(acl, ACL_REVISION, rights, sid.as_mut_ptr().cast()),
                    0
                );
            }
            assert_ne!(InitializeSecurityDescriptor(sd, 1), 0);
            assert_ne!(SetSecurityDescriptorDacl(sd, 1, acl, 0), 0);
            assert_ne!(
                SetKernelObjectSecurity(
                    file.as_raw_handle(),
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    sd,
                ),
                0
            );
        }
    }

    #[test]
    fn owner_rights_acl_is_private_but_everyone_is_not() {
        let tmp = tempdir().unwrap();
        let dir = tmp.path().join("empty");
        fs::create_dir(&dir).unwrap();
        let handle = OpenOptions::new()
            .access_mode(0x80000000 | 0x00040000) // GENERIC_READ | WRITE_DAC
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&dir)
            .unwrap();
        set_test_acl(&handle, false);
        assert!(verify_dir(&dir, true).is_ok());
        set_test_acl(&handle, true);
        assert!(verify_dir(&dir, true).is_err());
        set_test_acl(&handle, false);
        assert!(verify_dir(&dir, true).is_ok());
    }

    #[test]
    fn same_bytes_replaced_profile_is_not_overwritten() {
        use super::super::store::Store;
        let tmp = tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap().join("profile");
        let mut store = Store::open(&dir).unwrap();
        store.save(b"original".to_vec()).unwrap();
        let state = dir.join("workspace.json");
        let kept = dir.join("kept");
        fs::rename(&state, &kept).unwrap();
        fs::write(&state, b"original").unwrap();
        assert!(store.save(b"new".to_vec()).is_err());
        assert_eq!(fs::read(state).unwrap(), b"original");
        assert_eq!(fs::read(kept).unwrap(), b"original");
    }
}
