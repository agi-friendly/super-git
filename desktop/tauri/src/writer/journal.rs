//! Private evidence under the workspace's existing single-writer lock.
//! A recovered intent is an unresolved attempt, never permission to run it.
use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{
    fstat, fstatfs, getpath, open, openat, statat, AtFlags, FileType, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::{Uuid, Variant};

use super::{Intent, ResultRecord};

#[cfg(test)]
pub(super) mod shared;
#[cfg(test)]
mod tests;

const RECORDS: &str = "writer-v1.jsonl";
const SEALS: &str = "writer-v1.sha256";
const HEADER: &[u8] = b"{\"version\":1}\n";
const MAX_RECORD: usize = 512 * 1024;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ATTEMPTS: usize = 4096;
const MNT_LOCAL: u32 = 0x1000;
const INVALID: &str =
    "The operation record is missing, damaged or changed. Stop and inspect the workspace.";
const SAVE: &str =
    "Could not confirm the operation record on disk. Check the result before continuing.";
const FULL: &str =
    "The operation record exceeds its storage limit. No additional attempt can start.";
const STALE: &str = "This operation does not match the current unresolved attempt.";
const PENDING: &str = "Check the previous operation before starting another.";
const REFRESH: &str = "Refresh Work History and choose a recorded attempt.";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Record {
    Begin(Box<Intent>),
    Finish(ResultRecord),
}

#[derive(Clone)]
pub(super) struct Attempt {
    pub intent: Intent,
    pub outcome: Option<ResultRecord>,
}

pub(super) struct Journal {
    files: Files,
    head: [u8; 32],
}

#[derive(Default)]
struct History {
    latest: Option<Attempt>,
    ids: HashSet<String>,
    selected: Vec<Attempt>,
}

impl History {
    fn accept(&mut self, record: Record) -> Result<(), String> {
        match record {
            Record::Begin(intent) => {
                if self.latest.as_ref().is_some_and(|a| a.outcome.is_none()) {
                    return Err(PENDING.into());
                }
                let id = Uuid::parse_str(&intent.id).map_err(|_| INVALID)?;
                if id.get_version_num() != 4
                    || id.get_variant() != Variant::RFC4122
                    || id.to_string() != intent.id
                    || !self.ids.insert(intent.id.clone())
                {
                    return Err(INVALID.into());
                }
                self.latest = Some(Attempt {
                    intent: *intent,
                    outcome: None,
                });
            }
            Record::Finish(result) => {
                let attempt = self.latest.as_mut().ok_or(STALE)?;
                if attempt.outcome.is_some() || attempt.intent.id != result.id {
                    return Err(STALE.into());
                }
                attempt.outcome = Some(result);
            }
        }
        Ok(())
    }
}

impl Journal {
    pub(super) fn open(profile: &Path, fresh: bool) -> Result<Self, String> {
        let files = Files::open(profile, fresh)?;
        let (_, head) = files.read()?;
        Ok(Self { files, head })
    }

    fn verified(&self) -> Result<History, String> {
        self.verified_matching(|_, _| false)
    }

    fn verified_matching(&self, include: impl Fn(usize, usize) -> bool) -> Result<History, String> {
        let (history, head) = self.files.read_matching(include)?;
        if head != self.head {
            return Err(INVALID.into());
        }
        Ok(history)
    }

    pub(super) fn latest(&self) -> Result<Option<Attempt>, String> {
        Ok(self.verified()?.latest)
    }

    pub(super) fn page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<(usize, Vec<Attempt>, [u8; 32]), String> {
        if !(1..=50).contains(&limit) || offset >= MAX_ATTEMPTS {
            return Err(REFRESH.into());
        }
        let range = offset..offset + limit;
        let mut history = self.verified_matching(|_, newer| range.contains(&newer))?;
        let total = history.ids.len();
        if offset != 0 && offset >= total {
            return Err(REFRESH.into());
        }
        history.selected.reverse();
        Ok((total, history.selected, self.head))
    }

    pub(super) fn recorded(&self, ordinal: usize, seal: [u8; 32]) -> Result<Attempt, String> {
        if !(1..=MAX_ATTEMPTS).contains(&ordinal) || seal != self.head {
            return Err(REFRESH.into());
        }
        self.verified_matching(|number, _| number == ordinal)?
            .selected
            .pop()
            .ok_or_else(|| REFRESH.into())
    }

    pub(super) fn begin(&mut self, intent: &Intent) -> Result<(), String> {
        self.append(Record::Begin(Box::new(intent.clone())))
    }

    pub(super) fn finish(&mut self, id: &str, result: &ResultRecord) -> Result<(), String> {
        if id != result.id {
            return Err(STALE.into());
        }
        self.append(Record::Finish(result.clone()))
    }

    fn append(&mut self, record: Record) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(&record).map_err(|_| INVALID)?;
        bytes.push(b'\n');
        // Never admit an intent that could leave no space for its receipt.
        let reserve = if matches!(record, Record::Begin(_)) {
            MAX_RECORD
        } else {
            0
        };
        let mut history = self.verified()?;
        history.accept(record)?;
        if bytes.len() > MAX_RECORD
            || history.ids.len() > MAX_ATTEMPTS
            || fstat(&self.files.records).map_err(|_| INVALID)?.st_size as usize
                + bytes.len()
                + reserve
                > MAX_BYTES
        {
            return Err(FULL.into());
        }
        let head = seal(self.head, &bytes);
        self.files.persist(&bytes, &head)?;
        if self.files.read()?.1 != head {
            return Err(SAVE.into());
        }
        self.head = head;
        Ok(())
    }
}

// Separate append-only seals detect a missing final record even after a
// restart. This is an integrity check, not authentication against someone
// able to roll back the entire private profile.
fn seal(previous: [u8; 32], bytes: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(previous)
        .chain_update(bytes)
        .finalize()
        .into()
}

struct Files {
    profile: PathBuf,
    dir: File,
    records: File,
    seals: File,
}

#[derive(PartialEq)]
struct Stamp {
    len: u64,
    changed: (i64, i64),
}

impl Files {
    fn open(profile: &Path, fresh: bool) -> Result<Self, String> {
        let dir = private_directory(profile)?;
        // Only the launcher's explicit new-profile path may bootstrap
        // evidence. Deleting both files must not clear a pending attempt.
        match (entry(&dir, RECORDS)?, entry(&dir, SEALS)?) {
            (None, None) if fresh => {}
            (Some(_), Some(_)) if !fresh => {}
            _ => return Err(INVALID.into()),
        }
        let mut flags =
            OFlags::RDWR | OFlags::APPEND | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        if fresh {
            flags |= OFlags::CREATE | OFlags::EXCL;
        }
        let file = |name: &str| {
            openat(&dir, name, flags, Mode::RUSR | Mode::WUSR)
                .map(File::from)
                .map_err(|_| INVALID)
        };
        let files = Self {
            profile: profile.to_owned(),
            records: file(RECORDS)?,
            seals: file(SEALS)?,
            dir,
        };
        if fresh {
            files.persist(HEADER, &seal(files.seed()?, HEADER))?;
            files.dir.sync_all().map_err(|_| SAVE)?;
        }
        Ok(files)
    }

    fn seed(&self) -> Result<[u8; 32], String> {
        // A valid pair copied from another profile cannot resolve an
        // interrupted operation here. Volume numbers can change on restart.
        let mut digest = Sha256::new();
        for file in [&self.dir, &self.records, &self.seals] {
            let info = fstat(file).map_err(|_| INVALID)?;
            digest.update(info.st_ino.to_be_bytes());
            digest.update(info.st_birthtime.to_be_bytes());
            digest.update(info.st_birthtime_nsec.to_be_bytes());
        }
        Ok(digest.finalize().into())
    }

    fn verify_paths(&self) -> Result<[Stamp; 2], String> {
        let current = private_directory(&self.profile)?;
        if identity(&fstat(current).map_err(|_| INVALID)?)
            != identity(&fstat(&self.dir).map_err(|_| INVALID)?)
        {
            return Err(INVALID.into());
        }
        let check = |file: &File, name: &str| -> Result<Stamp, String> {
            let live = entry(&self.dir, name)?.ok_or(INVALID)?;
            if identity(&live) != identity(&fstat(file).map_err(|_| INVALID)?)
                || getpath(file).map_err(|_| INVALID)?.to_bytes()
                    != self.profile.join(name).as_os_str().as_encoded_bytes()
            {
                return Err(INVALID.into());
            }
            Ok(Stamp {
                len: live.st_size as u64,
                changed: (live.st_ctime, live.st_ctime_nsec),
            })
        };
        Ok([check(&self.records, RECORDS)?, check(&self.seals, SEALS)?])
    }

    fn read(&self) -> Result<(History, [u8; 32]), String> {
        self.read_matching(|_, _| false)
    }

    fn read_matching(
        &self,
        include: impl Fn(usize, usize) -> bool,
    ) -> Result<(History, [u8; 32]), String> {
        // Check both files across the whole read. The first can change
        // while reading the second or validating a long history.
        let before = self.verify_paths()?;
        let bytes = contents(&self.records, before[0].len, MAX_BYTES)?;
        let proofs = contents(&self.seals, before[1].len, (1 + MAX_ATTEMPTS * 2) * 32)?;
        let mut history = History::default();
        let mut head = self.seed()?;
        let mut seals = proofs.chunks(32);
        if !bytes.starts_with(HEADER) || !bytes.ends_with(b"\n") {
            return Err(INVALID.into());
        }
        for (n, line) in bytes.split_inclusive(|c| *c == b'\n').enumerate() {
            head = seal(head, line);
            if line.len() > MAX_RECORD || seals.next() != Some(head.as_slice()) {
                return Err(INVALID.into());
            }
            if n > 0 {
                history.accept(serde_json::from_slice(line).map_err(|_| INVALID)?)?;
                // Each later attempt has two seals except a possible pending tail.
                // Collect only requested rows, but verify the entire chain before returning.
                let attempt = history.latest.as_ref().ok_or(INVALID)?;
                if (attempt.outcome.is_some() || seals.len() == 0)
                    && include(history.ids.len(), seals.len().div_ceil(2))
                {
                    history.selected.push(attempt.clone());
                }
            }
        }
        if seals.next().is_some() || self.verify_paths()? != before {
            return Err(INVALID.into());
        }
        Ok((history, head))
    }

    fn persist(&self, bytes: &[u8], head: &[u8; 32]) -> Result<(), String> {
        self.verify_paths()?;
        // No repair or truncation on a partial write. An unpaired tail
        // blocks dispatch and leaves the previous records for inspection.
        for (mut file, data) in [(&self.records, bytes), (&self.seals, head.as_slice())] {
            file.write_all(data).map_err(|_| SAVE)?;
            file.sync_all().map_err(|_| SAVE)?;
        }
        Ok(())
    }
}

fn private_directory(path: &Path) -> Result<File, String> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(INVALID.into());
    }
    let flags =
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut dir = open("/", flags, Mode::empty()).map_err(|_| INVALID)?;
    for part in path.components().skip(1) {
        let Component::Normal(name) = part else {
            return Err(INVALID.into());
        };
        dir = openat(dir, name, flags, Mode::empty()).map_err(|_| INVALID)?;
        if fstatfs(&dir).map_err(|_| INVALID)?.f_flags & MNT_LOCAL == 0 {
            return Err(INVALID.into());
        }
    }
    let info = fstat(&dir).map_err(|_| INVALID)?;
    if info.st_uid != rustix::process::geteuid().as_raw()
        || info.st_mode & 0o7777 != 0o700
        || getpath(&dir).map_err(|_| INVALID)?.to_bytes() != path.as_os_str().as_encoded_bytes()
    {
        return Err(INVALID.into());
    }
    Ok(dir.into())
}

fn identity(stat: &Stat) -> (i32, u64) {
    (stat.st_dev, stat.st_ino)
}

fn entry(dir: &File, name: &str) -> Result<Option<Stat>, String> {
    let info = match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(info) => info,
        Err(Errno::NOENT) => return Ok(None),
        Err(_) => return Err(INVALID.into()),
    };
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile
        || info.st_uid != rustix::process::geteuid().as_raw()
        || info.st_mode & 0o7777 != 0o600
        || info.st_nlink != 1
        || info.st_dev != fstat(dir).map_err(|_| INVALID)?.st_dev
    {
        return Err(INVALID.into());
    }
    Ok(Some(info))
}

fn contents(file: &File, len: u64, limit: usize) -> Result<Vec<u8>, String> {
    if len > limit as u64 {
        return Err(INVALID.into());
    }
    let mut bytes = vec![0; len as usize];
    file.read_exact_at(&mut bytes, 0).map_err(|_| INVALID)?;
    Ok(bytes)
}
