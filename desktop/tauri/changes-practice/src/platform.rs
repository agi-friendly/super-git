//! Exact, small file handles. The caller retains all parent directories until
//! the snapshot is compared, and never derives path components from Git.
use std::io;
use std::path::PathBuf;

pub fn require(ok: bool) -> io::Result<()> {
    ok.then_some(())
        .ok_or_else(|| io::Error::other("Changes Practice cannot verify this sample."))
}

pub fn location() -> io::Result<PathBuf> {
    // The trusted launcher always starts in the sibling empty home. Do
    // not use the example worktree as a process or DLL search directory.
    let cwd = std::env::current_dir()?;
    require(cwd.ends_with("home"))?;
    let base = cwd
        .parent()
        .ok_or_else(|| io::Error::other("Missing sample root."))?;
    #[cfg(feature = "organizer-changes")]
    let prefix = "work-changes-";
    #[cfg(not(feature = "organizer-changes"))]
    let prefix = "changes-sample-";
    require(
        base.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with(prefix)),
    )?;
    let path = native::exact(base)?;
    let _parent = Entry::open(&path, true)?;
    let _home = Entry::open(&path.join("home"), true)?;
    #[cfg(feature = "organizer-changes")]
    let folder = "checkout-root";
    #[cfg(not(feature = "organizer-changes"))]
    let folder = "checkout";
    Ok(path.join(folder))
}

pub use native::Entry;

#[cfg(windows)]
const UNSAFE: &str = "Changes Practice requires private files and folders.";

#[cfg(windows)]
#[path = "../../src/workspace/windows/acl.rs"]
mod acl;

#[cfg(windows)]
mod native {
    use super::{acl, require};
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Component, Path, PathBuf, Prefix};
    use super_git_core::git::log::sample_handle::SampleHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ,
    };

    pub fn exact(base: &Path) -> io::Result<PathBuf> {
        require(
            base.is_absolute()
                && base.components().collect::<PathBuf>().as_os_str() == base.as_os_str(),
        )?;
        match base.components().next() {
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::VerbatimDisk(_)) => {
                Ok(base.to_owned())
            }
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)) => {
                let mut path = std::ffi::OsString::from(r"\\?\");
                path.push(base);
                Ok(path.into())
            }
            _ => Err(io::Error::other("Expected a local disk.")),
        }
    }

    pub struct Entry(SampleHandle);

    impl Entry {
        pub fn open(path: &Path, directory: bool) -> io::Result<Self> {
            let held = SampleHandle::open(path, directory)?;
            // The verified directory listing handle alone need not include
            // READ_CONTROL. Hold it throughout the separate ACL observation.
            if directory {
                let file = OpenOptions::new()
                    .read(true)
                    .custom_flags(
                        FILE_FLAG_BACKUP_SEMANTICS
                            | FILE_FLAG_OPEN_REPARSE_POINT
                            | FILE_FLAG_OPEN_NO_RECALL,
                    )
                    .share_mode(FILE_SHARE_READ)
                    .open(path)?;
                require(acl::private(&file).is_ok())?;
            } else {
                require(acl::private(held.file()).is_ok())?;
            }
            Ok(Self(held))
        }

        pub fn stamp(&self) -> [u8; 32] {
            self.0.stamp()
        }
        pub fn bytes(&self) -> io::Result<Vec<u8>> {
            self.0.bytes()
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::require;
    use rustix::fs::{fstatfs, open, openat, Mode, OFlags};
    use rustix::process::getuid;
    use sha2::{Digest, Sha256};
    use std::fs::{self, File};
    use std::io::{self, Read};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Component, Path, PathBuf};

    pub fn exact(path: &Path) -> io::Result<PathBuf> {
        require(
            path.is_absolute()
                && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str(),
        )?;
        Ok(path.to_owned())
    }

    pub struct Entry {
        file: File,
        stamp: [u8; 32],
    }

    fn identity(info: &fs::Metadata) -> [u8; 32] {
        Sha256::new()
            .chain_update(info.dev().to_be_bytes())
            .chain_update(info.ino().to_be_bytes())
            .chain_update(info.ctime().to_be_bytes())
            .chain_update(info.ctime_nsec().to_be_bytes())
            .chain_update(info.len().to_be_bytes())
            .finalize()
            .into()
    }

    impl Entry {
        pub fn open(path: &Path, directory: bool) -> io::Result<Self> {
            const MNT_LOCAL: u32 = 0x1000;
            let read = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
            let mut fd = open("/", read | OFlags::DIRECTORY, Mode::empty())?;
            let mut parts = path.components().skip(1).peekable();
            while let Some(part) = parts.next() {
                let Component::Normal(name) = part else {
                    return Err(io::Error::other("Unsafe component."));
                };
                let flags = if directory || parts.peek().is_some() {
                    read | OFlags::DIRECTORY
                } else {
                    read
                };
                fd = openat(&fd, name, flags, Mode::empty())?;
                require(fstatfs(&fd)?.f_flags & MNT_LOCAL != 0)?;
            }
            let file = File::from(fd);
            let info = file.metadata()?;
            require(info.uid() == getuid().as_raw() && info.mode() & 0o077 == 0)?;
            if directory {
                require(info.is_dir())?;
            } else {
                require(info.is_file() && info.nlink() == 1 && info.len() <= 4096)?;
            }
            Ok(Self {
                stamp: identity(&info),
                file,
            })
        }

        pub fn stamp(&self) -> [u8; 32] {
            self.stamp
        }
        pub fn bytes(&self) -> io::Result<Vec<u8>> {
            let mut data = Vec::new();
            (&self.file).take(4097).read_to_end(&mut data)?;
            let after = self.file.metadata()?;
            require(
                data.len() <= 4096
                    && data.len() as u64 == after.len()
                    && self.stamp == identity(&after),
            )?;
            Ok(data)
        }
    }
}
