//! Additional admission checks for local writes. An ordinary read grant
//! can cover more layouts than the writer can safely publish into.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use rustix::fs::{
    fstat, fstatfs, getpath, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags, Stat,
};
use rustix::process::geteuid;
use sha2::{Digest, Sha256};

use crate::reader::Checkout;

mod stage_sample;
pub(super) use stage_sample::stage_sample;

#[cfg(test)]
mod tests;

const UNSAFE: &str = "Writes require an owned local checkout without links or shared write access.";
const LAYOUT: &str = "Choose a direct, standalone checkout with a single loose local branch and ordinary Git metadata.";
const CONFIG: &str =
    "Writes require simple local Git settings and an explicit local user name and email.";
const BUSY: &str =
    "A Git lock or unfinished operation needs attention. Check the checkout before continuing.";
const STALE: &str = "The checkout or its Git metadata changed. Review again.";
const LIMIT: &str = "This checkout exceeds the local write inspection limit.";
const MNT_LOCAL: u32 = 0x1000;
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

type Check<T> = Result<T, &'static str>;

// Holding the directories prevents inode reuse. It does not exclude a
// second writer. The executor still needs its own index and ref locks.
pub(super) struct Guard {
    held: BTreeMap<PathBuf, File>,
    branch: String,
    config: Option<[u8; 32]>,
    entries: usize,
    tip: Option<String>,
    index_present: bool,
    sample: Option<stage_sample::Seal>,
}

pub(super) fn capture(checkout: &Checkout) -> Result<Guard, String> {
    Guard::inspect(checkout).map_err(String::from)
}

fn identity(s: &Stat) -> (i32, u64, i64, i64) {
    (s.st_dev, s.st_ino, s.st_birthtime, s.st_birthtime_nsec)
}

fn stamp(s: &Stat) -> (i64, i64, i64) {
    (s.st_ctime, s.st_ctime_nsec, s.st_size)
}

fn local_directory(fd: &File, device: i32, ancestor: bool) -> Check<()> {
    let s = fstat(fd).map_err(|_| UNSAFE)?;
    // A root-owned sticky temp area cannot let other users replace our
    // private directory. Never allow this exception inside the checkout.
    let trusted_parent = ancestor && s.st_uid == 0;
    if s.st_dev != device
        || fstatfs(fd).map_err(|_| UNSAFE)?.f_flags & MNT_LOCAL == 0
        || (s.st_uid != geteuid().as_raw() && !trusted_parent)
        || (s.st_mode & 0o022 != 0 && !(trusted_parent && s.st_mode & 0o1000 != 0))
    {
        return Err(UNSAFE);
    }
    Ok(())
}

fn opened(parent: &File, name: &str, before: &Stat, flags: OFlags) -> Check<File> {
    let fd = File::from(openat(parent, name, READ | flags, Mode::empty()).map_err(|_| UNSAFE)?);
    let now = fstat(&fd).map_err(|_| UNSAFE)?;
    // Other checkouts may legitimately add siblings under a shared
    // ancestor. Only the selected tree requires a stable directory scan.
    if identity(&now) != identity(before)
        || (!flags.contains(OFlags::DIRECTORY) && stamp(&now) != stamp(before))
    {
        return Err(STALE);
    }
    Ok(fd)
}

fn child(parent: &File, name: &str) -> Check<Stat> {
    statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| STALE)
}

impl Guard {
    fn inspect(checkout: &Checkout) -> Check<Self> {
        if !checkout.main || checkout.scope.is_some() {
            return Err(LAYOUT);
        }
        Self::inspect_layout(&checkout.path, &checkout.git_dir, &checkout.branch)
    }

    // A sealed fixture needs the same physical proof before any Git query
    // can produce a catalog entry. Never fabricate a Checkout to get it.
    fn inspect_layout(root: &Path, git_dir: &Path, branch: &str) -> Check<Self> {
        if !root.is_absolute()
            || root.components().collect::<PathBuf>().as_os_str() != root.as_os_str()
            || git_dir.as_os_str() != root.join(".git").as_os_str()
            || !simple_name(branch)
        {
            return Err(LAYOUT);
        }
        let mut held = BTreeMap::new();
        let mut dir =
            File::from(open("/", READ | OFlags::DIRECTORY, Mode::empty()).map_err(|_| UNSAFE)?);
        let device = fstat(&dir).map_err(|_| UNSAFE)?.st_dev;
        let mut path = PathBuf::from("/");
        for part in root.iter().skip(1) {
            let name = part.to_str().ok_or(UNSAFE)?;
            if held.len() >= 32 || !literal(name) || name.eq_ignore_ascii_case(".git") {
                return Err(UNSAFE);
            }
            let before = child(&dir, name)?;
            let next = opened(&dir, name, &before, OFlags::DIRECTORY)?;
            held.insert(path.clone(), dir);
            path.push(name);
            local_directory(&next, device, path != root)?;
            dir = next;
        }
        if held.is_empty() {
            return Err(UNSAFE);
        }
        let mut guard = Self {
            held,
            branch: branch.to_owned(),
            config: None,
            entries: 0,
            tip: None,
            index_present: false,
            sample: None,
        };
        guard.inspect_dir(git_dir, dir, root, 0)?;
        if guard.config.is_none()
            || !guard.held.contains_key(&git_dir.join("HEAD"))
            || !guard.held.contains_key(&git_dir.join("objects"))
            || !guard.index_present
            || guard.tip.is_none()
        {
            return Err(LAYOUT);
        }
        guard.exact_paths()?;
        Ok(guard)
    }

    fn exact_paths(&self) -> Check<()> {
        for (path, fd) in &self.held {
            if getpath(fd).map_err(|_| STALE)?.to_bytes() != path.as_os_str().as_encoded_bytes() {
                return Err(STALE);
            }
        }
        Ok(())
    }

    // Bind the policy without sending settings or identities to the peer.
    pub(super) fn config_digest(&self) -> Result<[u8; 32], String> {
        self.config.ok_or_else(|| CONFIG.to_owned())
    }

    pub(super) fn tip(&self) -> Option<&str> {
        self.tip.as_deref()
    }

    pub(super) fn recheck(&self, checkout: &Checkout) -> Result<(), String> {
        let fresh = match &self.sample {
            Some(sample) => {
                if !checkout.main
                    || checkout.scope.is_some()
                    || checkout.branch != self.branch
                    || !self.held.contains_key(&checkout.path)
                    || !self.held.contains_key(&checkout.git_dir)
                    || checkout.git_dir.as_os_str() != checkout.path.join(".git").as_os_str()
                {
                    return Err(STALE.into());
                }
                stage_sample(&checkout.path, sample.atlas)?
            }
            None => capture(checkout)?,
        };
        self.exact_paths()?;
        if self.sample != fresh.sample
            || self.branch != fresh.branch
            || self.tip != fresh.tip
            || self.config != fresh.config
            || self.held.len() != fresh.held.len()
        {
            return Err(STALE.into());
        }
        for (path, original) in &self.held {
            let current = fresh.held.get(path).ok_or(STALE)?;
            if identity(&fstat(original).map_err(|_| STALE)?)
                != identity(&fstat(current).map_err(|_| STALE)?)
            {
                return Err(STALE.into());
            }
        }
        Ok(())
    }

    fn inspect_dir(&mut self, git_dir: &Path, dir: File, path: &Path, depth: usize) -> Check<()> {
        if depth > 16 || self.held.len() + depth >= 96 {
            return Err(LIMIT);
        }
        let before = fstat(&dir).map_err(|_| STALE)?;
        for item in Dir::read_from(&dir).map_err(|_| UNSAFE)? {
            let item = item.map_err(|_| UNSAFE)?;
            let name = item.file_name().to_str().map_err(|_| UNSAFE)?;
            if matches!(name, "." | "..") {
                continue;
            }
            self.entries += 1;
            if self.entries > 4096 {
                return Err(LIMIT);
            }
            let full = path.join(name);
            let info = child(&dir, name)?;
            if !literal(name)
                || info.st_dev != before.st_dev
                || info.st_uid != geteuid().as_raw()
                || info.st_mode & 0o022 != 0
            {
                return Err(UNSAFE);
            }
            let folder = match FileType::from_raw_mode(info.st_mode) {
                FileType::Directory => true,
                FileType::RegularFile if info.st_nlink == 1 => false,
                _ => return Err(UNSAFE),
            };
            if let Ok(relative) = full.strip_prefix(git_dir) {
                let admin = relative.to_str().ok_or(LAYOUT)?;
                if folder {
                    if !allowed_directory(admin) {
                        return Err(LAYOUT);
                    }
                } else {
                    self.inspect_file(&dir, &full, admin, &info)?;
                }
            } else if matches!(
                name.to_ascii_lowercase().as_str(),
                ".git" | ".gitmodules" | ".gitattributes"
            ) {
                return Err(LAYOUT);
            }
            if folder {
                let nested = opened(&dir, name, &info, OFlags::DIRECTORY)?;
                local_directory(&nested, before.st_dev, false)?;
                self.inspect_dir(git_dir, nested, &full, depth + 1)?;
            }
        }
        if stamp(&fstat(&dir).map_err(|_| STALE)?) != stamp(&before) {
            return Err(STALE);
        }
        self.held.insert(path.to_owned(), dir);
        Ok(())
    }

    fn inspect_file(&mut self, dir: &File, path: &Path, admin: &str, info: &Stat) -> Check<()> {
        let name = path.file_name().and_then(|s| s.to_str()).ok_or(LAYOUT)?;
        if name.ends_with(".lock") || name == "pending.json" {
            return Err(BUSY);
        }
        let branch = &self.branch;
        match admin {
            "index" => self.index_present = true,
            "logs/HEAD" | "COMMIT_EDITMSG" => (),
            s if s.strip_prefix("logs/refs/heads/") == Some(branch) => (),
            s if known_record(s) || loose_object(s) => (),
            s if matches!(s, "HEAD" | "config")
                || s.strip_prefix("refs/heads/") == Some(branch) =>
            {
                let file = opened(dir, name, info, OFlags::empty())?;
                let mut bytes = Vec::new();
                (&file)
                    .take(65537)
                    .read_to_end(&mut bytes)
                    .map_err(|_| STALE)?;
                if bytes.len() > 65536 || stamp(&fstat(&file).map_err(|_| STALE)?) != stamp(info) {
                    return Err(STALE);
                }
                let text = std::str::from_utf8(&bytes).map_err(|_| LAYOUT)?;
                match admin {
                    "config" => {
                        plain_config(text)?;
                        self.config = Some(Sha256::digest(&bytes).into());
                    }
                    "HEAD" if text == format!("ref: refs/heads/{branch}\n") => (),
                    "HEAD" => return Err(LAYOUT),
                    _ => {
                        // update-ref follows symbolic refs by default. A
                        // second pointer must never redirect publication.
                        let tip = text.strip_suffix('\n').ok_or(LAYOUT)?;
                        if !hex(tip, 40) {
                            return Err(LAYOUT);
                        }
                        self.tip = Some(tip.to_owned());
                        return Ok(());
                    }
                }
                self.held.insert(path.to_owned(), file);
            }
            _ => return Err(LAYOUT),
        }
        Ok(())
    }
}

fn literal(value: &str) -> bool {
    !matches!(value, "" | "." | "..")
        && !value.contains(':')
        && !value.chars().any(char::is_control)
}

fn simple_name(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn hex(value: &str, width: usize) -> bool {
    value.len() == width
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Opt in only known destinations. This also excludes fresh lock files,
// incomplete operations, alternate object stores and worktree config.
fn allowed_directory(relative: &str) -> bool {
    matches!(
        relative,
        "" | "refs"
            | "refs/heads"
            | "refs/tags"
            | "objects"
            | "objects/info"
            | "objects/pack"
            | "logs"
            | "logs/refs"
            | "logs/refs/heads"
            | "super-git-stage"
            | "super-git-commits"
    ) || relative
        .strip_prefix("objects/")
        .is_some_and(|name| hex(name, 2))
}

fn loose_object(relative: &str) -> bool {
    relative
        .strip_prefix("objects/")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(bucket, name)| hex(bucket, 2) && hex(name, 38))
}

fn known_record(relative: &str) -> bool {
    let Some((stem, ext)) = relative.rsplit_once('.') else {
        return false;
    };
    if let Some(id) = stem.strip_prefix("super-git-commits/") {
        return hex(id, 64) && matches!(ext, "json" | "binding");
    }
    if let Some(id) = stem.strip_prefix("super-git-stage/attempt-") {
        return matches!(ext, "issued" | "json")
            && uuid::Uuid::parse_str(id).is_ok_and(|uuid| {
                uuid.get_version_num() == 4
                    && uuid.get_variant() == uuid::Variant::RFC4122
                    && uuid.to_string() == id
            });
    }
    stem.strip_prefix("super-git-stage/before-")
        .is_some_and(|id| {
            !id.is_empty() && id.len() <= 32 && id.bytes().all(|c| c.is_ascii_alphanumeric())
        })
        && matches!(ext, "json" | "index")
}

fn plain_config(text: &str) -> Check<()> {
    // Accept only literal Git-generated assignments. No continuation,
    // quoting, include, subsection or command has a place in this grammar.
    let mut section = "";
    let mut keys = BTreeSet::new();
    for raw in text.split('\n') {
        let line = raw.trim_matches([' ', '\t']);
        if matches!(line, "[core]" | "[user]") {
            section = line;
        } else if !line.is_empty() {
            let (key, value) = line.split_once('=').ok_or(CONFIG)?;
            let key = key.trim_end_matches([' ', '\t']);
            let value = value.trim_start_matches([' ', '\t']);
            let supported = match (section, key) {
                ("[core]", "repositoryformatversion") => value == "0",
                ("[core]", "bare") => value == "false",
                ("[core]", "logallrefupdates") => value == "true",
                ("[core]", "filemode" | "ignorecase" | "precomposeunicode") => {
                    matches!(value, "true" | "false")
                }
                ("[user]", "name" | "email") => {
                    !value.is_empty()
                        && value
                            .chars()
                            .all(|c| c.is_alphanumeric() || " @.-_+".contains(c))
                }
                _ => false,
            };
            if !supported || !keys.insert(key) {
                return Err(CONFIG);
            }
        }
    }
    [
        "repositoryformatversion",
        "filemode",
        "bare",
        "logallrefupdates",
        "name",
        "email",
    ]
    .into_iter()
    .all(|key| keys.contains(key))
    .then_some(())
    .ok_or(CONFIG)
}
