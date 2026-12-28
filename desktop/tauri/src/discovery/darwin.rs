//! A bounded descriptor-relative walk. Treat .git as a boundary, not an
//! instruction to follow pointers. The scoped core verifier owns that step.
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rustix::fs::{
    fstat, fstatfs, getpath, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use sha2::{Digest, Sha256};

use super::Issue;

#[path = "approval.rs"]
mod approval;
pub use approval::approval_witness;

pub(super) const CHANGED: &str = "Search folders changed. Restart the search.";
pub(super) const TIMEOUT: &str = "Time limit reached. Search a narrower folder.";
const INVALID: &str = "Choose an exact local project folder without aliases or hidden components.";
const INSIDE: &str = "Select a parent folder outside a checkout or Git administrative directory.";
const ACCESS: &str = "Cannot inspect this folder. Check read permissions.";
const LINK: &str = "Symbolic links are not followed.";
const VOLUME: &str = "Search cannot cross a volume boundary.";
const ENTRIES: usize = 20_000;
const DIRECTORIES: usize = 2_000;
const DEPTH: usize = 5;
const ISSUES: usize = 100;

// Darwin statfs and stat bit masks. The filesystem adapter is macOS-only.
const MNT_LOCAL: u32 = 0x1000;
const UF_HIDDEN: u32 = 0x8000;

type Check<T> = Result<T, &'static str>;

fn skip(name: &str, info: &Stat) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.')
        || info.st_flags & UF_HIDDEN != 0
        || [".app", ".xcodeproj", ".xcworkspace"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
        || matches!(
            lower.as_str(),
            "build"
                | "target"
                | "out"
                | "dist"
                | "deriveddata"
                | "bin"
                | "obj"
                | "coverage"
                | "artifacts"
                | "cache"
                | "caches"
                | "__pycache__"
                | "node_modules"
                | "bower_components"
                | "vendor"
                | "pods"
                | "carthage"
                | "venv"
                | "site-packages"
                | "packages"
                | "dependencies"
                | "third_party"
        )
}

fn literal(name: &str) -> bool {
    !name.is_empty() && !name.contains(':') && !name.chars().any(char::is_control)
}

fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK
}

fn metadata(fd: &OwnedFd, name: &str) -> Check<Option<Stat>> {
    match statat(fd, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(info) => Ok(Some(info)),
        Err(Errno::NOENT) => Ok(None),
        Err(_) => Err(ACCESS),
    }
}

fn identity(info: &Stat) -> (i32, u64, i64, i64) {
    (
        info.st_dev,
        info.st_ino,
        info.st_birthtime,
        info.st_birthtime_nsec,
    )
}

fn stamp(hash: &mut Sha256, info: &Stat) {
    hash.update(info.st_dev.to_be_bytes());
    hash.update(info.st_ino.to_be_bytes());
    hash.update(info.st_birthtime.to_be_bytes());
    hash.update(info.st_birthtime_nsec.to_be_bytes());
    hash.update(info.st_ctime.to_be_bytes());
    hash.update(info.st_ctime_nsec.to_be_bytes());
    hash.update(info.st_size.to_be_bytes());
}

struct Folder {
    path: PathBuf,
    fd: OwnedFd,
    info: Stat,
}

impl Folder {
    fn root(path: &Path) -> Check<Self> {
        let raw = path.to_str().filter(|raw| literal(raw)).ok_or(INVALID)?;
        let parts = raw
            .strip_prefix('/')
            .ok_or(INVALID)?
            .split('/')
            .collect::<Vec<_>>();
        if raw.len() >= 1024
            || parts.iter().any(|name| matches!(*name, "" | "." | ".."))
            || matches!(
                raw,
                "/Users"
                    | "/Volumes"
                    | "/private"
                    | "/private/tmp"
                    | "/Library"
                    | "/System"
                    | "/Applications"
            )
            || (parts.len() == 2
                && matches!(parts[0].to_ascii_lowercase().as_str(), "users" | "volumes"))
        {
            return Err(INVALID);
        }
        let fd = open("/", directory_flags(), Mode::empty()).map_err(|_| ACCESS)?;
        let mut directory = Self {
            path: PathBuf::from("/"),
            info: fstat(&fd).map_err(|_| ACCESS)?,
            fd,
        };
        for name in parts {
            let info = metadata(&directory.fd, name)?.ok_or(ACCESS)?;
            if skip(name, &info) {
                return Err(INVALID);
            }
            directory = directory.child(name, &info)?;
            if directory.marker()?.is_some() {
                return Err(INSIDE);
            }
        }
        if directory.path.as_os_str() != path.as_os_str() {
            return Err(INVALID);
        }
        Ok(directory)
    }

    fn child(&self, name: &str, before: &Stat) -> Check<Self> {
        let child = self.open_child(name, before)?;
        let actual = child
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(INVALID)?;
        if skip(actual, &child.info) {
            return Err(INVALID);
        }
        Ok(child)
    }

    fn open_child(&self, name: &str, before: &Stat) -> Check<Self> {
        if matches!(name, "." | "..")
            || name.contains('/')
            || !literal(name)
            || FileType::from_raw_mode(before.st_mode) != FileType::Directory
        {
            return Err(INVALID);
        }
        // Every call gets exactly one component, including when rechecking
        // a prior search. NOFOLLOW alone would not protect ancestors.
        let fd = openat(&self.fd, name, directory_flags(), Mode::empty()).map_err(|_| ACCESS)?;
        let info = fstat(&fd).map_err(|_| ACCESS)?;
        if identity(before) != identity(&info) {
            return Err(CHANGED);
        }
        if fstatfs(&fd).map_err(|_| ACCESS)?.f_flags & MNT_LOCAL == 0 {
            return Err("Choose a locally mounted folder.");
        }
        let actual = getpath(&fd).map_err(|_| INVALID)?;
        let path = PathBuf::from(actual.to_str().map_err(|_| INVALID)?);
        // readdir and F_GETPATH can disagree on Unicode normalization.
        // Accept the kernel's spelling only for that same directory entry.
        let leaf = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| literal(s))
            .ok_or(INVALID)?;
        if path.parent() != Some(&self.path)
            || identity(&metadata(&self.fd, name)?.ok_or(CHANGED)?) != identity(&info)
            || identity(&metadata(&self.fd, leaf)?.ok_or(CHANGED)?) != identity(&info)
        {
            return Err(CHANGED);
        }
        Ok(Self { path, fd, info })
    }

    fn marker(&self) -> Check<Option<Stat>> {
        if let Some(marker) = metadata(&self.fd, ".git")? {
            if marker.st_dev != self.info.st_dev {
                return Err(VOLUME);
            }
            return match FileType::from_raw_mode(marker.st_mode) {
                FileType::RegularFile | FileType::Directory => Ok(Some(marker)),
                FileType::Symlink => Err(LINK),
                _ => Err("Unsupported Git marker."),
            };
        }
        if metadata(&self.fd, "HEAD")?.is_some() {
            for name in ["objects", "refs", "packed-refs", "commondir"] {
                if metadata(&self.fd, name)?.is_some() {
                    return Err("Bare repositories and Git administrative folders are skipped.");
                }
            }
        }
        Ok(None)
    }

    fn root_id(&self) -> String {
        // Saving a root grants an explicit rescan even after new entries are
        // created. Only a continuation depends on the directory revision.
        let mut hash = Sha256::new();
        hash.update(b"super-git.discovery.root.v1");
        hash.update(self.path.as_os_str().as_encoded_bytes());
        hash.update(self.info.st_dev.to_be_bytes());
        hash.update(self.info.st_ino.to_be_bytes());
        hash.update(self.info.st_birthtime.to_be_bytes());
        hash.update(self.info.st_birthtime_nsec.to_be_bytes());
        format!("{:x}", hash.finalize())
    }

    fn witness(&self) -> Check<Record> {
        let mut hash = Sha256::new();
        hash.update(self.path.as_os_str().as_encoded_bytes());
        stamp(&mut hash, &self.info);
        let marker = self.marker()?;
        if let Some(info) = marker.as_ref() {
            stamp(&mut hash, info);
        }
        Ok(Record {
            path: self.path.clone(),
            checkout: marker.is_some(),
            revision: hash.finalize().into(),
        })
    }
}

pub fn verify_root(root: &Path, root_id: &str) -> Result<(), String> {
    if Folder::root(root)?.root_id() != root_id {
        return Err(CHANGED.into());
    }
    Ok(())
}

#[derive(Clone, Default)]
pub(super) struct Issues {
    pub rows: Vec<Issue>,
    pub count: usize,
}

impl Issues {
    pub fn add(&mut self, path: &Path, reason: impl Into<String>) {
        self.count += 1;
        if self.rows.len() < ISSUES {
            self.rows.push(Issue {
                path: path.to_owned(),
                reason: reason.into(),
            });
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Record {
    pub path: PathBuf,
    checkout: bool,
    revision: [u8; 32],
}

#[derive(Default)]
pub(super) struct Walk {
    pub root_id: String,
    pub directories: usize,
    pub markers: Vec<Record>,
    pub issues: Issues,
    pub partial: Option<&'static str>,
    folders: Vec<Record>,
    listed: usize,
}

impl Walk {
    pub fn collect(root: &Path, expected: Option<&str>, deadline: Instant) -> Check<Self> {
        let parent = Folder::root(root)?;
        let root_id = parent.root_id();
        if expected.is_some_and(|id| id != root_id) {
            return Err(CHANGED);
        }
        let mut walk = Self {
            root_id,
            ..Self::default()
        };
        walk.descend(parent, 0, deadline)?;
        walk.markers
            .sort_by(|a, b| a.path.as_os_str().cmp(b.path.as_os_str()));
        Ok(walk)
    }

    pub fn digest(&self) -> String {
        // Only this compact witness crosses back into a future worker. No
        // caller can supply a filesystem queue or reposition the search.
        let mut hash = Sha256::new();
        hash.update(b"super-git.discovery.walk.v1");
        for item in self.folders.iter().chain(&self.markers) {
            hash.update([u8::from(item.checkout)]);
            hash.update(item.revision);
        }
        format!("{:x}", hash.finalize())
    }

    pub fn recheck(&self, record: &Record) -> Check<()> {
        let folder = if record.checkout {
            let parent = Folder::root(record.path.parent().ok_or(CHANGED)?)?;
            let name = record
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(CHANGED)?;
            let info = metadata(&parent.fd, name)?.ok_or(CHANGED)?;
            parent.child(name, &info)?
        } else {
            Folder::root(&record.path)?
        };
        if folder.witness()? != *record {
            return Err(CHANGED);
        }
        Ok(())
    }

    pub fn recheck_all(&self, deadline: Instant) -> Check<()> {
        for record in self.folders.iter().chain(&self.markers) {
            if Instant::now() >= deadline {
                return Err(TIMEOUT);
            }
            self.recheck(record)?;
        }
        Ok(())
    }

    fn descend(&mut self, folder: Folder, depth: usize, deadline: Instant) -> Check<()> {
        self.directories += 1;
        let record = match folder.witness() {
            Err(reason) => {
                self.issues.add(&folder.path, reason);
                return Ok(());
            }
            Ok(record) => record,
        };
        if record.checkout {
            self.markers.push(record);
            return Ok(());
        }
        self.folders.push(record);
        let Ok(stream) = Dir::read_from(&folder.fd) else {
            self.issues.add(&folder.path, ACCESS);
            return Ok(());
        };

        // Enumeration order is filesystem-specific. Sort before descending
        // so the same bounded walk always reviews the same 100 markers.
        let mut names = Vec::new();
        for item in stream {
            if Instant::now() >= deadline {
                return Err(TIMEOUT);
            }
            let Ok(item) = item else {
                self.issues.add(&folder.path, ACCESS);
                return Ok(());
            };
            let bytes = item.file_name().to_bytes();
            if matches!(bytes, b"." | b"..") {
                continue;
            }
            if self.listed == ENTRIES {
                self.partial = Some("Stopped at the 20,000 entry limit.");
                return Ok(());
            }
            self.listed += 1;
            match item.file_name().to_str() {
                Ok(name) if literal(name) => names.push(name.to_owned()),
                _ => self
                    .issues
                    .add(&folder.path, "Skipped an unsupported filename."),
            }
        }
        names.sort_unstable();
        for name in names {
            if Instant::now() >= deadline {
                return Err(TIMEOUT);
            }
            let path = folder.path.join(&name);
            let Ok(Some(info)) = metadata(&folder.fd, &name) else {
                self.issues.add(&path, ACCESS);
                continue;
            };
            match FileType::from_raw_mode(info.st_mode) {
                FileType::Symlink => self.issues.add(&path, LINK),
                FileType::Directory if !skip(&name, &info) => {
                    if info.st_dev != folder.info.st_dev {
                        self.issues.add(&path, VOLUME);
                    } else if depth == DEPTH {
                        self.issues
                            .add(&path, "Skipped beyond the depth limit of 5.");
                    } else if self.directories == DIRECTORIES {
                        self.partial = Some("Stopped at the 2,000 folder limit.");
                        break;
                    } else {
                        match folder.child(&name, &info) {
                            Ok(child) => self.descend(child, depth + 1, deadline)?,
                            Err(reason) => self.issues.add(&path, reason),
                        }
                        if self.partial.is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
