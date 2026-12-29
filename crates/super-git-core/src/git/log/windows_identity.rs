//! Local fixed-volume read-only identity. Do not use this as write approval.
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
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

fn open_attributes(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
}

fn open_shared_read(path: &Path, directory: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    if directory {
        // FILE_READ_ATTRIBUTES alone does not enforce the requested share
        // restrictions. FILE_LIST_DIRECTORY is actual directory read access.
        options.access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES);
    }
    options
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
        )
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

fn offline(file: &File) -> io::Result<bool> {
    Ok(file.metadata()?.file_attributes() & FILE_ATTRIBUTE_OFFLINE != 0)
}

fn component(path: &Path, read: bool, exact: bool) -> io::Result<(PathBuf, File, Identity)> {
    component_with_probe(path, read, exact, || {})
}
fn component_with_probe(
    path: &Path,
    read: bool,
    exact: bool,
    after_probe: impl FnOnce(),
) -> io::Result<(PathBuf, File, Identity)> {
    // Do not request data access for an unverified offline or reparse item.
    let probe = open_attributes(path)?;
    let before = info(&probe)?;
    let canonical = final_path(&probe)?;
    if offline(&probe)? || (exact && canonical.as_os_str() != path.as_os_str()) {
        return Err(invalid("Unsupported or nonexact local metadata path."));
    }
    if !before.directory && !read {
        return Ok((canonical, probe, before));
    }
    if read && !before.directory && before.links != 1 {
        return Err(invalid(
            "Only ordinary single-link metadata files can be read.",
        ));
    }
    after_probe();
    let data = open_shared_read(&canonical, before.directory)?;
    let after = info(&data)?;
    if after != before || offline(&data)? || final_path(&data)? != canonical {
        return Err(invalid("Local path changed while opening it."));
    }
    Ok((canonical, data, before))
}

fn directory_component(path: &Path, exact: bool) -> io::Result<(PathBuf, File, Identity)> {
    let file = open_shared_read(path, true)?;
    let identity = info(&file)?;
    let canonical = final_path(&file)?;
    if !identity.directory
        || offline(&file)?
        || (exact && canonical.as_os_str() != path.as_os_str())
    {
        return Err(invalid("Unsupported or nonexact local directory."));
    }
    Ok((canonical, file, identity))
}

fn metadata_stamp(file: &File) -> io::Result<(i64, i64, u32)> {
    let mut details = FILE_BASIC_INFO::default();
    // SAFETY: live borrowed file handle, correctly sized output.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&mut details as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if details.FileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0 {
        return Err(invalid("Unsupported local metadata file."));
    }
    Ok((
        details.ChangeTime,
        details.LastWriteTime,
        details.FileAttributes,
    ))
}

pub(super) struct Held {
    pub canonical: PathBuf,
    pub file: File,
    pub identity: Identity,
    _ancestors: Vec<File>,
}

impl Held {
    pub(super) fn read_bounded(&self, limit: u64) -> io::Result<Vec<u8>> {
        if limit == 0
            || limit > 64 * 1024
            || self.identity.directory
            || self.identity.links != 1
            || self.identity.size > limit
        {
            return Err(invalid("Cannot verify a bounded ordinary metadata file."));
        }
        let before = metadata_stamp(&self.file)?;
        let mut content = Vec::new();
        (&self.file).take(limit + 1).read_to_end(&mut content)?;
        let (after, _, after_id) = checked(&self.canonical, false)?;
        if content.len() as u64 != self.identity.size
            || after_id != self.identity
            || after != self.canonical
            || metadata_stamp(&self.file)? != before
        {
            return Err(invalid("Local metadata changed while reading."));
        }
        Ok(content)
    }
}

/// Exact internal metadata-byte access. Do not reuse directory alias
/// normalization as authority to read another filename.
pub(super) fn read_exact(path: &Path) -> io::Result<Held> {
    let held = checked_with(path, true, true, |_, _| {})?;
    if held.identity.directory
        || held.identity.links != 1
        || held.canonical.as_os_str() != path.as_os_str()
    {
        return Err(invalid("Expected an exact ordinary metadata file."));
    }
    Ok(held)
}

// Preserve every ancestor hold until the sample has finished comparing
// its bounded set of entries. A directory handle alone cannot freeze names.
#[cfg(feature = "changes-practice")]
pub(super) fn hold_directory(path: &Path) -> io::Result<Held> {
    let held = checked_with(path, true, true, |_, _| {})?;
    if !held.identity.directory || held.canonical.as_os_str() != path.as_os_str() {
        return Err(invalid("Expected an exact practice directory."));
    }
    Ok(held)
}

// Discovery needs the same exact data/list hold as the direct byte reader,
// including for a marker file whose contents it must never read.
pub(super) fn discovery_open(path: &Path) -> io::Result<(PathBuf, File, Identity, Vec<File>)> {
    let held = checked_with(path, true, true, |_, _| {})?;
    if held.canonical.as_os_str() != path.as_os_str() {
        return Err(invalid("Expected an exact discovery path."));
    }
    Ok((held.canonical, held.file, held.identity, held._ancestors))
}

pub(super) fn checked(path: &Path, read: bool) -> io::Result<(PathBuf, File, Identity)> {
    let held = checked_with(path, read, false, |_, _| {})?;
    Ok((held.canonical, held.file, held.identity))
}

// Count actual traversals in native tests without adding release telemetry.
#[cfg(test)]
thread_local! {
    static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Read/list handles pin each verified directory during its next child open.
// The ordinary directory lookup can normalize DOS/case spellings, while
// read_exact requires the recorded canonical spelling at every component.
fn checked_with(
    path: &Path,
    read: bool,
    exact: bool,
    mut after_component: impl FnMut(&Path, &File),
) -> io::Result<Held> {
    #[cfg(test)]
    WALKS.with(|count| count.set(count.get() + 1));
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
    let (canonical, root, root_id) = directory_component(&current, exact)?;
    if !root_id.directory {
        return Err(invalid("Expected a local root directory."));
    }
    current = canonical;
    after_component(&current, &root);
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
        let (canonical, file, identity) = if last {
            component(&current, read, exact)?
        } else {
            directory_component(&current, exact)?
        };
        if identity.volume != root_id.volume || (!last && !identity.directory) {
            return Err(invalid("Unexpected local volume or directory."));
        }
        current = canonical;
        after_component(&current, &file);
        if final_path(&file)? != current {
            return Err(invalid("Local path changed after inspection."));
        }
        if last {
            return Ok(Held {
                canonical: current,
                file,
                identity,
                _ancestors: ancestors,
            });
        }
        ancestors.push(file);
    }
    let file = ancestors.pop().unwrap();
    Ok(Held {
        canonical: final_path(&file)?,
        file,
        identity: root_id,
        _ancestors: ancestors,
    })
}

/// A short ordinary DOS directory spelling suitable for Git for Windows'
/// GIT_OBJECT_DIRECTORY. Both actual spellings and the rooted native chain
/// remain held for the caller; this is not a write grant or a Git sandbox.
pub(super) struct GitDosDirectory {
    pub path: PathBuf,
    _canonical: Held,
    _raw: File,
}

pub(super) fn ordinary_dos_component(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1"
                    | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
        });
    !reserved
        && !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains([':', '/', '\\', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(char::is_control)
}

pub(super) fn git_dos_directory(path: &Path) -> io::Result<GitDosDirectory> {
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    // This is only a conversion of an already exact, canonical local path.
    // Reject device names/UNC/long paths before attempting the raw DOS open.
    let mut original = path.components();
    let drive = match original.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(letter) => letter,
            _ => return Err(invalid("Expected an exact canonical local directory.")),
        },
        _ => return Err(invalid("Expected an exact canonical local directory.")),
    };
    if original.next() != Some(Component::RootDir) {
        return Err(invalid("Expected an absolute local directory."));
    }
    for part in original {
        if !matches!(part, Component::Normal(name) if name.to_str().is_some_and(ordinary_dos_component))
        {
            return Err(invalid("Unsupported ordinary DOS directory component."));
        }
    }
    let spelling = path
        .to_str()
        .and_then(|p| p.strip_prefix(r"\\?\"))
        .ok_or_else(|| invalid("Unsupported canonical local directory spelling."))?;
    let dos = PathBuf::from(spelling);
    if !matches!(dos.components().next(), Some(Component::Prefix(prefix)) if prefix.kind()==Prefix::Disk(drive))
        || !dos.is_absolute()
        || spelling.contains('/')
    {
        return Err(invalid("Expected an ordinary absolute DOS path."));
    }
    let wide = dos.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    // The ordinary path must be representable within MAX_PATH, including
    // the terminator. Do not pretend an extended path has equivalent Git
    // behavior merely because Win32 verbatim opening would succeed.
    if wide.len() > 260 {
        return Err(invalid(
            "Blame requires a shorter local object directory on Windows.",
        ));
    }
    let held = checked_with(path, false, true, |_, _| {})?;
    if !held.identity.directory || held.canonical.as_os_str() != path.as_os_str() {
        return Err(invalid(
            "Expected an exact canonical local object directory.",
        ));
    }
    // SAFETY: actual ordinary DOS NUL-terminated UTF-16 spelling, valid
    // read/list-only flags, no inheritance and no create/truncate operation.
    // The exact canonical folder and every read/list ancestor stay held
    // while this second spelling is opened and while Git uses the result.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
            std::ptr::null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreateFileW transfers one owned handle.
    let file = unsafe { File::from_raw_handle(raw) };
    if info(&file)? != held.identity
        || offline(&file)?
        || final_path(&file)?.as_os_str() != held.canonical.as_os_str()
    {
        return Err(invalid(
            "The DOS object directory does not match the verified local path.",
        ));
    }
    Ok(GitDosDirectory {
        path: dos,
        _canonical: held,
        _raw: file,
    })
}

impl GitDosDirectory {
    pub(super) fn canonical(&self) -> &Path {
        &self._canonical.canonical
    }
}

/// Only for an app-created private directory whose recorded path is already
/// absolute, ordinary DOS or exact verbatim. Add the prefix when needed,
/// never canonicalize an unchecked alias or broaden source authority.
pub(super) fn git_dos_created_directory(path: &Path) -> io::Result<GitDosDirectory> {
    let raw = path
        .to_str()
        .ok_or_else(|| invalid("Unsupported private path."))?;
    let expected = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => PathBuf::from(format!(r"\\?\{raw}")),
            Prefix::VerbatimDisk(_) => path.to_owned(),
            _ => return Err(invalid("Unsupported private local directory.")),
        },
        _ => return Err(invalid("Expected an absolute private directory.")),
    };
    git_dos_directory(&expected)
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
    let (_, id) = directory(path)?;
    Ok(generation_from(&id))
}

// The canonical spelling and member ID must describe the same directory.
// Reopening by name would discard the first handle and walk every ancestor
// again. Retain the entire chain through the final identity and path checks.
pub(super) fn exact_generation(path: &Path) -> io::Result<String> {
    let held = checked_with(path, false, true, |_, _| {})?;
    if !held.identity.directory
        || held.canonical.as_os_str() != path.as_os_str()
        || info(&held.file)? != held.identity
        || offline(&held.file)?
        || final_path(&held.file)?.as_os_str() != path.as_os_str()
    {
        return Err(invalid("Use the verified canonical checkout path."));
    }
    Ok(generation_from(&held.identity))
}

fn generation_from(id: &Identity) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"super-git.windows-read-instance.v1\0");
    hash.update(id.volume.to_be_bytes());
    hash.update(id.id);
    hash.update(id.created.to_be_bytes());
    format!("sha256:{:x}", hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::ffi::OsStrExt;

    #[test]
    fn exact_member_uses_one_fresh_walk_per_coordinate_with_legacy_bytes() {
        use super::super::read_member_generation;
        use sha2::{Digest, Sha256};

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let folder = root.join("Garden 한글");
        let admin = root.join("Administration");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&admin).unwrap();

        // Reproduce the previous two independent lookups for each field.
        // Passing the same directory twice remains two observations, as in
        // the Manager path gate. No observation carries over to a new call.
        for second in [&admin, &folder] {
            WALKS.with(|n| n.set(0));
            let mut expected = Sha256::new();
            expected.update(b"super-git.family.member.v1");
            for path in [&folder, second] {
                let (canonical, _) = directory(path).unwrap();
                assert_eq!(canonical.as_os_str(), path.as_os_str());
                // Keep the old instance encoding independent of the new helper.
                let (_, id) = directory(path).unwrap();
                let mut instance = Sha256::new();
                instance.update(b"super-git.windows-read-instance.v1\0");
                instance.update(id.volume.to_be_bytes());
                instance.update(id.id);
                instance.update(id.created.to_be_bytes());
                let prior = format!("sha256:{:x}", instance.finalize());
                for field in [path.as_os_str().as_encoded_bytes(), prior.as_bytes()] {
                    expected.update((field.len() as u64).to_be_bytes());
                    expected.update(field);
                }
            }
            assert_eq!(WALKS.with(|n| n.replace(0)), 4);
            let expected = format!("sha256:{:x}", expected.finalize());
            for _ in 0..2 {
                assert_eq!(read_member_generation(&folder, second).unwrap(), expected);
                assert_eq!(WALKS.with(|n| n.replace(0)), 2);
            }
        }
        let original = read_member_generation(&folder, &admin).unwrap();
        let alias = root.join("garden 한글");
        assert!(read_member_generation(&alias, &admin).is_err());
        assert!(read_member_generation(&admin, &alias).is_err());
        let file = root.join("ordinary");
        std::fs::write(&file, b"fixture").unwrap();
        assert!(read_member_generation(&file, &admin).is_err());
        std::fs::rename(&admin, root.join("Retained")).unwrap();
        std::fs::create_dir(&admin).unwrap();
        assert_ne!(original, read_member_generation(&folder, &admin).unwrap());
        assert!(super::super::worktree_generation(&folder, &admin).is_err());
    }

    #[test]
    fn canonical_handle_identity_and_replacement() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("Original");
        std::fs::create_dir(&original).unwrap();
        let (canonical, first) = directory(&original).unwrap();
        assert!(same_directory(&original, &canonical));
        let slash = PathBuf::from(original.to_str().unwrap().replace('\\', "/"));
        assert!(same_directory(&original, &slash));
        assert!(exact_generation(&slash).is_err());
        let stable = exact_generation(&canonical).unwrap();
        assert_eq!(stable, generation(&canonical).unwrap());
        let moved = root.path().join("Retained-original");
        std::fs::rename(&original, &moved).unwrap();
        std::fs::create_dir(&original).unwrap();
        let (_, second) = directory(&original).unwrap();
        assert_ne!(first.id, second.id);
        assert_ne!(stable, exact_generation(&canonical).unwrap());
        assert!(!same_directory(&original, &moved));
    }

    #[test]
    fn real_metadata_probe_replacement_and_junction_refuse_before_read() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("Config");
        let retained = root.join("OriginalConfig");
        std::fs::write(&path, b"original").unwrap();
        let changed = component_with_probe(&path, true, true, || {
            // The older attribute-only handle permits this synthetic leaf
            // rename. The newly opened data object must not be read.
            std::fs::rename(&path, &retained).unwrap();
            std::fs::write(&path, b"replacement").unwrap();
        });
        assert!(changed.is_err());
        assert_eq!(std::fs::read(&retained).unwrap(), b"original");
        assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
        let parent = root.join("Parent");
        let moved = root.join("RetainedParent");
        let outside = root.join("OtherSyntheticDirectory");
        std::fs::create_dir(&parent).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("marker"), b"unrelated").unwrap();
        let result = component_with_probe(&parent, false, true, || {
            std::fs::rename(&parent, &moved).unwrap();
            let junction = std::process::Command::new("cmd.exe")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&parent)
                .arg(&outside)
                .output()
                .unwrap();
            assert!(
                junction.status.success(),
                "{}",
                String::from_utf8_lossy(&junction.stderr)
            );
        });
        assert!(result.is_err());
        assert!(read_exact(&parent.join("marker")).is_err());
        assert!(exact_generation(&parent).is_err());
        std::fs::remove_dir(&parent).unwrap(); // only the synthetic junction
        assert_eq!(std::fs::read(outside.join("marker")).unwrap(), b"unrelated");
        assert!(moved.is_dir());
        eprintln!("actual between-probe replacement and junction refused before file bytes");
    }

    #[test]
    fn held_read_ancestors_refuse_rename_and_metadata_aliases() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let parent = root.join("Parent");
        std::fs::create_dir(&parent).unwrap();
        let file = parent.join("Long Metadata Name");
        std::fs::write(&file, b"fixture").unwrap();
        let mut attempted = false;
        let held = checked_with(&file, true, true, |path, _| {
            if path == parent {
                attempted = true;
                assert!(std::fs::rename(&parent, root.join("MovedParent")).is_err());
                assert!(parent.is_dir());
            }
        })
        .unwrap();
        assert!(attempted);
        assert!(std::fs::rename(&parent, root.join("MovedParent")).is_err());
        assert!(std::fs::OpenOptions::new().write(true).open(&file).is_err());
        drop(held);
        assert!(read_exact(&parent.join("long metadata name")).is_err());
        let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        let mut short = vec![0u16; 32768];
        // SAFETY: terminated input path and sized writable output buffer.
        let size =
            unsafe { GetShortPathNameW(wide.as_ptr(), short.as_mut_ptr(), short.len() as u32) };
        if size > 0 && (size as usize) < short.len() {
            short.truncate(size as usize);
            let alias = PathBuf::from(OsString::from_wide(&short));
            if alias.as_os_str() != file.as_os_str() {
                assert!(read_exact(&alias).is_err());
                eprintln!("actual NTFS short-name alias refused");
            }
        }
        let link = parent.join("same-file");
        std::fs::hard_link(&file, &link).unwrap();
        assert!(read_exact(&file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"fixture");
        // No longer held: actual ordinary rename remains permitted.
        std::fs::rename(&parent, root.join("MovedParent")).unwrap();
        eprintln!("verified read/list ancestor blocked real rename while held");
    }

    #[test]
    fn native_bounded_exact_metadata_contract() {
        use crate::git::log::read_local_metadata_exact;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let path = root.join("Data");
        std::fs::write(&path, [1, 0, 2, 3]).unwrap();
        assert_eq!(
            read_local_metadata_exact(&path, 4).unwrap(),
            Some(vec![1, 0, 2, 3])
        );
        assert!(read_local_metadata_exact(&path, 3).is_err());
        assert!(read_local_metadata_exact(&path, 0).is_err());
        assert!(read_local_metadata_exact(&path, 65537).is_err());
        assert_eq!(
            read_local_metadata_exact(&root.join("Absent"), 4).unwrap(),
            None
        );
        assert!(read_local_metadata_exact(&root.join("data"), 4).is_err());
        let writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(read_local_metadata_exact(&path, 4).is_err());
        drop(writer);
        assert_eq!(std::fs::read(&path).unwrap(), [1, 0, 2, 3]);
    }

    #[test]
    fn git_dos_object_directory_proves_actual_native_equivalence_or_refuses() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let exact = root.join("Long Korean 객체 Garden");
        std::fs::create_dir(&exact).unwrap();
        let held = git_dos_directory(&exact).unwrap();
        assert_eq!(
            held.path.to_str().unwrap(),
            exact.to_str().unwrap().strip_prefix(r"\\?\").unwrap()
        );
        assert!(same_directory(&held.path, &exact));
        // Actual raw DOS handle and rooted chain stay alive and deny rename.
        assert!(std::fs::rename(&exact, root.join("Moved")).is_err());
        assert!(git_dos_directory(&held.path).is_err()); // source helper only exact canonical
        let created = git_dos_created_directory(&held.path).unwrap();
        assert_eq!(created.path, held.path);
        assert_eq!(created.canonical(), exact);
        drop(created);
        let extended = git_dos_created_directory(&exact).unwrap();
        assert_eq!(extended.path, held.path);
        drop(extended);
        drop(held);
        assert!(git_dos_directory(&root.join("long Korean 객체 Garden")).is_err());

        let wide: Vec<u16> = exact.as_os_str().encode_wide().chain([0]).collect();
        let mut short = vec![0u16; 32768];
        // SAFETY: terminated input, writable sized output buffer.
        let n = unsafe { GetShortPathNameW(wide.as_ptr(), short.as_mut_ptr(), short.len() as u32) };
        if n > 0 && (n as usize) < short.len() {
            short.truncate(n as usize);
            let raw = PathBuf::from(OsString::from_wide(&short));
            if raw.as_os_str() != exact.as_os_str() {
                assert!(git_dos_directory(&raw).is_err());
                eprintln!("actual NTFS short-name object directory alias refused");
            }
        }
        for raw in [
            r"\\invalid.invalid\share\objects",
            r"\\?\UNC\invalid.invalid\share\objects",
            r"\\.\PhysicalDrive0",
        ] {
            assert!(git_dos_directory(Path::new(raw)).is_err());
        }
        for name in [
            "NUL.txt",
            "CON .txt",
            "COM\u{b9}.txt",
            "LPT\u{b2}.txt",
            "trailing.",
        ] {
            assert!(!ordinary_dos_component(name));
        }

        let junction = root.join("JunctionObjects");
        let result = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&exact)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(git_dos_directory(&junction).is_err());
        std::fs::remove_dir(&junction).unwrap(); // remove only this test junction
        assert!(exact.is_dir());

        let long = root
            .join("A".repeat(120))
            .join("B".repeat(120))
            .join("objects");
        std::fs::create_dir_all(&long).unwrap();
        assert!(long.as_os_str().encode_wide().count() > 260);
        assert!(git_dos_directory(&long).is_err());
        assert!(long.is_dir());
        eprintln!(
            "native raw DOS object directory equivalent; junction, UNC, alias, long path refused"
        );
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
