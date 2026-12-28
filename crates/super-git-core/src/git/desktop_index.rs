//! Opening a split index can change a shared base's mtime even on a read.
//! Check framing without Git, then give working-file readers a private copy.
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::SystemTime;

#[cfg(unix)]
mod format;

const BLOCKED: &str = "Status unavailable: shared index or unsupported index structure.";

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, BLOCKED)
}

pub(crate) fn shared_marker(admin: &Path) -> io::Result<bool> {
    // Directory enumeration preserves the spelling of a case-insensitive
    // alias. Never probe the resolved base with rev-parse or ls-files.
    let marker = b"sharedindex.";
    for entry in fs::read_dir(admin)? {
        if entry?
            .file_name()
            .as_encoded_bytes()
            .get(..marker.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(marker))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(PartialEq)]
pub(crate) struct Snapshot {
    bytes: Vec<u8>,
    modified: Option<SystemTime>,
    identity: (u64, u64, i64, i64),
}

impl Snapshot {
    #[cfg(not(unix))]
    pub(crate) fn capture(_: &Path) -> io::Result<Self> {
        Err(invalid())
    }

    #[cfg(unix)]
    pub(crate) fn capture(admin: &Path) -> io::Result<Self> {
        use rustix::fs::{open, openat, Mode, OFlags};
        use std::io::Read;
        use std::os::unix::fs::MetadataExt;

        if shared_marker(admin)? {
            return Err(invalid());
        }
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let dir = fs::File::from(open(admin, flags | OFlags::DIRECTORY, Mode::empty())?);
        let file = match openat(&dir, "index", flags, Mode::empty()) {
            Ok(fd) => fs::File::from(fd),
            Err(rustix::io::Errno::NOENT) => {
                return Ok(Self {
                    bytes: Vec::new(),
                    modified: None,
                    identity: (0, 0, 0, 0),
                })
            }
            Err(_) => return Err(invalid()),
        };
        let stamp = |m: &fs::Metadata| {
            (
                m.dev(),
                m.ino(),
                m.len(),
                m.nlink(),
                m.ctime(),
                m.ctime_nsec(),
                m.mtime(),
                m.mtime_nsec(),
            )
        };
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.len() > 8 * 1024 * 1024
            || meta.dev() != dir.metadata()?.dev()
        {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        (&file).take(meta.len() + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != meta.len()
            || stamp(&file.metadata()?) != stamp(&meta)
            || stamp(&fs::symlink_metadata(admin.join("index"))?) != stamp(&meta)
            || !(format::standalone(&bytes, 20) || format::standalone(&bytes, 32))
        {
            return Err(invalid());
        }
        Ok(Self {
            bytes,
            modified: Some(meta.modified()?),
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        })
    }

    // A preliminary check can run before the object format is known.
    // Require the actual checkout width before interpreting any entries.
    pub(crate) fn verify(&self, hash_len: usize, unborn: bool) -> io::Result<()> {
        #[cfg(unix)]
        if self.modified.is_some() {
            return format::standalone(&self.bytes, hash_len)
                .then_some(())
                .ok_or_else(invalid);
        }
        if unborn && matches!(hash_len, 20 | 32) && self.modified.is_none() {
            Ok(())
        } else {
            Err(invalid())
        }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn copy_to(&self, path: &Path) -> io::Result<()> {
        if let Some(time) = self.modified {
            let mut file = fs::File::create_new(path)?;
            file.write_all(&self.bytes)?;
            // Git's racily-clean guard uses the index mtime. A freshly
            // timestamped copy can make a real working edit disappear.
            file.set_modified(time)?;
            if file.metadata()?.modified()? != time {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

/// A desktop host may check a granted admin location before starting any
/// Git subprocess. This observation is never an approval for a write.
#[cfg(unix)]
pub fn fingerprint(admin: &Path) -> io::Result<Option<[u8; 32]>> {
    use sha2::{Digest, Sha256};
    let index = Snapshot::capture(admin)?;
    Ok(index.modified.map(|_| Sha256::digest(&index.bytes).into()))
}
