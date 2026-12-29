//! A separately authorized primary checkout may have unavailable siblings.
//! Only the native owner verifies HEAD and the local branch grants. Give Git
//! a bounded, independent copy of the object store, never the live admin.
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::catalog::{Primary, TagTip};
use rustix::fs::{fstatfs, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod index;
pub use index::{build_index, observe, Index, Seed, Witness};
#[cfg(test)]
mod bench;
#[cfg(test)]
mod count_tests;
#[cfg(test)]
mod index_tests;
#[cfg(any(test, feature = "partial-practice"))]
mod partial;
#[cfg(feature = "partial-practice")]
pub use partial::sample;
#[cfg(test)]
mod tag_tests;

use super::{bounded_output, invalid, parse_log, LogCommit, LOG_FORMAT, PAGE_SIZE};
use crate::git::space_fetch::git_program;
use crate::Result;

const UNAVAILABLE: &str = "Cannot verify the primary checkout's local history.";
const LIMIT: &str = "The primary checkout exceeds the isolated history limits.";
const BYTES: usize = 4 * 1024 * 1024;
const RECORD: usize = 256 * 1024;
const PARENTS: usize = 128;
const MAX_FILES: usize = 16_384;
const MAX_STORED: u64 = 128 * 1024 * 1024;
const MAX_OBJECTS: usize = 200_000;
const MAX_EXPANDED: u64 = 256 * 1024 * 1024;
const MAX_OBJECT: u64 = 16 * 1024 * 1024;
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub offset: usize,
    pub total: Option<usize>,
    pub commits: Vec<LogCommit>,
    pub next: Option<usize>,
    pub next_sha: Option<String>,
    pub next_parents: Option<Vec<String>>,
}

// Bound JSON expansion before allocating the private worker reply. This also
// leaves space for framing within the existing five MiB pipe limit.
struct Budget(usize);
impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| invalid(LIMIT))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_encoded(value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(Budget(BYTES), value).map_err(|_| invalid(LIMIT))
}

fn hex(name: &str, width: usize) -> bool {
    name.len() == width
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn oid(id: &str) -> bool {
    hex(id, 40) && !id.bytes().all(|b| b == b'0')
}

fn check(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(invalid(LIMIT));
    }
    Ok(())
}

// Do not resolve an intermediate component through a symlink. The caller
// owns the canonical checkout grant and repeats its identity check after us.
fn directory(path: &Path) -> io::Result<File> {
    if !path.is_absolute() || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
    {
        return Err(invalid(UNAVAILABLE));
    }
    let flags = READ | OFlags::DIRECTORY;
    let mut dir = open("/", flags, Mode::empty())?;
    for component in path.components().skip(1) {
        let Component::Normal(name) = component else {
            return Err(invalid(UNAVAILABLE));
        };
        dir = openat(dir, name, flags, Mode::empty())?;
        if fstatfs(&dir)?.f_flags & 0x1000 == 0 {
            return Err(invalid(UNAVAILABLE));
        }
    }
    Ok(File::from(dir))
}

fn absent(dir: &File, name: &str) -> io::Result<()> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => Ok(()),
        _ => Err(invalid(UNAVAILABLE)),
    }
}

fn child(dir: &File, name: &str, device: u64, folder: bool) -> io::Result<File> {
    let before = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    let kind = FileType::from_raw_mode(before.st_mode);
    if (folder && kind != FileType::Directory) || (!folder && kind != FileType::RegularFile) {
        return Err(invalid(UNAVAILABLE));
    }
    let flags = if folder {
        READ | OFlags::DIRECTORY
    } else {
        READ
    };
    let file = File::from(openat(dir, name, flags, Mode::empty())?);
    let meta = file.metadata()?;
    if meta.dev() != device
        || meta.ino() != before.st_ino
        || !(if folder {
            meta.is_dir()
        } else {
            meta.is_file() && meta.nlink() == 1
        })
    {
        return Err(invalid(UNAVAILABLE));
    }
    Ok(file)
}

#[derive(Eq, PartialEq)]
struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    content: Option<[u8; 32]>,
}

fn stamp(file: &File) -> io::Result<Stamp> {
    let m = file.metadata()?;
    Ok(Stamp {
        dev: m.dev(),
        ino: m.ino(),
        size: m.len(),
        mtime: (m.mtime(), m.mtime_nsec()),
        ctime: (m.ctime(), m.ctime_nsec()),
        content: None,
    })
}

fn names(dir: &File, budget: &mut usize) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .to_str()
            .map_err(|_| invalid(UNAVAILABLE))?;
        if matches!(name, "." | "..") {
            continue;
        }
        *budget = budget.checked_sub(1).ok_or_else(|| invalid(LIMIT))?;
        names.push(name.to_owned());
    }
    Ok(names)
}

// Accept a flat loose store and matched ordinary pack/index pairs. No
// alternates, promisor, commit graph or acceleration sidecar reaches Git.
fn capture(
    root: &Path,
    dest: Option<&Path>,
    deadline: Instant,
) -> io::Result<BTreeMap<PathBuf, Stamp>> {
    let checkout = directory(root)?;
    let dev = checkout.metadata()?.dev();
    let admin = child(&checkout, ".git", dev, true)?;
    for name in ["commondir", "shallow", "packed-refs.lock"] {
        absent(&admin, name)?;
    }
    let refs = child(&admin, "refs", dev, true)?;
    absent(&refs, "replace")?;
    match child(&admin, "info", dev, true) {
        Ok(info) => absent(&info, "grafts")?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let objects = child(&admin, "objects", dev, true)?;
    let mut observed = BTreeMap::new();
    observed.insert(PathBuf::from(".git"), stamp(&admin)?);
    observed.insert(PathBuf::from("objects"), stamp(&objects)?);
    let mut entries = MAX_FILES;
    let mut bytes = MAX_STORED;
    let mut packs = BTreeMap::new();
    for dir in names(&objects, &mut entries)? {
        check(deadline)?;
        if !hex(&dir, 2) && !matches!(dir.as_str(), "info" | "pack") {
            return Err(invalid(UNAVAILABLE));
        }
        let source = child(&objects, &dir, dev, true)?;
        observed.insert(PathBuf::from(&dir), stamp(&source)?);
        if let Some(dest) = dest {
            fs::create_dir(dest.join(&dir))?;
        }
        for name in names(&source, &mut entries)? {
            check(deadline)?;
            let include = match dir.as_str() {
                "info" if matches!(name.as_str(), "packs" | "commit-graph") => false,
                "pack" => {
                    let (id, kind) = name
                        .strip_prefix("pack-")
                        .and_then(|name| name.split_once('.'))
                        .filter(|(id, _)| hex(id, 40))
                        .ok_or_else(|| invalid(UNAVAILABLE))?;
                    let bits = packs.entry(id.to_owned()).or_insert(0u8);
                    match kind {
                        "pack" => *bits |= 1,
                        "idx" => *bits |= 2,
                        "rev" | "bitmap" => {}
                        _ => return Err(invalid(UNAVAILABLE)),
                    }
                    matches!(kind, "pack" | "idx")
                }
                other if hex(other, 2) && hex(&name, 38) => true,
                _ => return Err(invalid(UNAVAILABLE)),
            };
            let path = Path::new(&dir).join(&name);
            let mut file = child(&source, &name, dev, false)?;
            let before = stamp(&file)?;
            bytes = bytes
                .checked_sub(before.size)
                .ok_or_else(|| invalid(LIMIT))?;
            // Hash the actual bytes Git will consume, also when verifying
            // a warm read without copying them. Ignored sidecars are still
            // bound by their names and stamps and are never given to Git.
            let mut observed_file = before;
            if include {
                let mut copy = dest
                    .map(|dir| File::create_new(dir.join(&path)))
                    .transpose()?;
                let mut hash = Sha256::new();
                let mut remaining = observed_file.size;
                let mut block = [0; 32 * 1024];
                while remaining > 0 {
                    check(deadline)?;
                    let n = remaining.min(block.len() as u64) as usize;
                    file.read_exact(&mut block[..n])?;
                    hash.update(&block[..n]);
                    if let Some(out) = &mut copy {
                        out.write_all(&block[..n])?;
                    }
                    remaining -= n as u64;
                }
                if file.read(&mut block[..1])? != 0 || stamp(&file)? != observed_file {
                    return Err(invalid(UNAVAILABLE));
                }
                observed_file.content = Some(hash.finalize().into());
            }
            observed.insert(path, observed_file);
        }
    }
    if packs.values().any(|bits| *bits != 3) {
        return Err(invalid(UNAVAILABLE));
    }
    Ok(observed)
}

// The entire process tree and its private home have a separate hard worker
// deadline. Inside it, also bound each output and refuse any warning text.
fn git(admin: &Path, args: &[&str], limit: u64, deadline: Instant) -> Result<Vec<u8>> {
    git_with_input(admin, args, None, limit, deadline)
}

fn git_with_input(
    admin: &Path,
    args: &[&str],
    input: Option<Vec<u8>>,
    limit: u64,
    deadline: Instant,
) -> Result<Vec<u8>> {
    check(deadline)?;
    let mut command = Command::new(git_program());
    command
        .env_clear()
        .current_dir(admin)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("HOME", admin)
        .env("TMPDIR", admin)
        .env("XDG_CONFIG_HOME", admin)
        .env("GIT_DIR", admin)
        .env("GIT_OBJECT_DIRECTORY", admin.join("objects"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TRACE2", "0")
        .env("GIT_TRACE2_EVENT", "0")
        .env("GIT_TRACE2_PERF", "0")
        .args([
            "--no-pager",
            "--no-lazy-fetch",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args);
    #[cfg(test)]
    tests::assert_isolated(&command, input.as_deref());
    let bytes = bounded_output(command, input, limit)?;
    check(deadline)?;
    Ok(bytes)
}

// Heads and remote-tracking refs must name commits directly. A tag object
// must itself pass the full integrity check before we ask Git to peel it.
// These limits are not an OS memory limit on Git decoding a malformed pack.
fn verify_objects(
    admin: &Path,
    head: &str,
    refs: &[String],
    tags: &[TagTip],
    deadline: Instant,
) -> Result<()> {
    let data = git(
        admin,
        &["cat-file", "--batch-all-objects", "--batch-check"],
        16 * 1024 * 1024,
        deadline,
    )?;
    let listing = std::str::from_utf8(&data).map_err(|_| invalid(UNAVAILABLE))?;
    let mut required = HashSet::from([head]);
    required.extend(refs.iter().map(String::as_str));
    let mut tag_tips: HashSet<_> = tags.iter().map(|tag| tag.oid.as_str()).collect();
    let mut remaining = MAX_EXPANDED;
    for (index, row) in listing.lines().enumerate() {
        let mut fields = row.split(' ');
        let id = fields
            .next()
            .filter(|id| oid(id))
            .ok_or_else(|| invalid(UNAVAILABLE))?;
        let kind = fields.next().ok_or_else(|| invalid(UNAVAILABLE))?;
        let size = fields
            .next()
            .and_then(|n| n.parse::<u64>().ok())
            .ok_or_else(|| invalid(UNAVAILABLE))?;
        if index >= MAX_OBJECTS || size > MAX_OBJECT {
            return Err(invalid(LIMIT).into());
        }
        remaining = remaining.checked_sub(size).ok_or_else(|| invalid(LIMIT))?;
        if fields.next().is_some()
            || !matches!(kind, "commit" | "tree" | "blob" | "tag")
            || (required.remove(id) && kind != "commit")
            || (tag_tips.remove(id) && !matches!(kind, "commit" | "tag"))
        {
            return Err(invalid(UNAVAILABLE).into());
        }
    }
    if !required.is_empty() || !tag_tips.is_empty() {
        return Err(invalid(UNAVAILABLE).into());
    }
    let mut args = vec![
        "fsck",
        "--full",
        "--strict",
        "--no-progress",
        "--no-dangling",
        "--no-reflogs",
        head,
    ];
    args.extend(refs.iter().map(String::as_str));
    args.extend(tags.iter().map(|tag| tag.oid.as_str()));
    git(admin, &args, 0, deadline)?;
    if !tags.is_empty() {
        verify_peels(admin, tags, deadline)?;
    }
    Ok(())
}

fn verify_peels(admin: &Path, tags: &[TagTip], deadline: Instant) -> Result<()> {
    // Only validated full object IDs and this literal peel operator enter
    // the private store. Never resolve a live ref name or use a tag as HEAD.
    let mut input = Vec::new();
    for tag in tags {
        input.extend_from_slice(tag.oid.as_bytes());
        input.extend_from_slice(b"^{}\n");
    }
    const COMMIT_ROW_BYTES: u64 = 40 + " commit\n".len() as u64;
    let data = git_with_input(
        admin,
        &["cat-file", "--batch-check=%(objectname) %(objecttype)"],
        Some(input),
        tags.len() as u64 * COMMIT_ROW_BYTES,
        deadline,
    )?;
    let mut rows = std::str::from_utf8(&data)
        .map_err(|_| invalid(UNAVAILABLE))?
        .split_inclusive('\n');
    for tag in tags {
        let commit = rows
            .next()
            .and_then(|row| row.strip_suffix(" commit\n"))
            .filter(|id| oid(id))
            .ok_or_else(|| invalid(UNAVAILABLE))?;
        // In a fully peeled packed store only annotated tags carry a
        // declaration. Loose tag files never carry one, even for nested tags.
        let expected = (tag.packed && commit != tag.oid).then_some(commit);
        if tag.peeled.as_deref() != expected {
            return Err(invalid(UNAVAILABLE).into());
        }
    }
    if rows.next().is_some() {
        return Err(invalid(UNAVAILABLE).into());
    }
    Ok(())
}

// The slower path may have more rows, never larger rows. Limit the
// lookahead record too, before parsing any untrusted parent list.
fn check_page_records(bytes: &[u8]) -> io::Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| invalid(UNAVAILABLE))?;
    let mut size = 0;
    for (n, field) in text.split_terminator('\0').enumerate() {
        size += field.len() + 1;
        if n >= (PAGE_SIZE + 1) * 9
            || size > RECORD
            || (n % 9 == 1 && field.split_ascii_whitespace().count() > PARENTS)
        {
            return Err(invalid(LIMIT));
        }
        if n % 9 == 8 {
            size = 0;
        }
    }
    if size != 0 || !bytes.ends_with(b"\0") {
        return Err(invalid(UNAVAILABLE));
    }
    Ok(())
}

fn parse_count(bytes: &[u8]) -> io::Result<usize> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.strip_suffix('\n'))
        .filter(|text| !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|text| text.parse::<usize>().ok())
        .filter(|count| (1..=MAX_OBJECTS).contains(count))
        .ok_or_else(|| invalid(UNAVAILABLE))
}

fn private_count(admin: &Path, head: &str, deadline: Instant) -> Result<usize> {
    let result = git(admin, &["rev-list", "--count", head, "--"], 32, deadline)?;
    Ok(parse_count(&result)?)
}

/// Only an exact count of the approved HEAD can justify offering a longer
/// walk. Failure to build an index may instead signal corruption or drift.
pub fn count(grant: &Primary) -> Result<usize> {
    verify(grant)?;
    let total = with_private(
        &grant.path,
        &grant.head,
        &grant.refs,
        &grant.tags,
        |admin, _, deadline| private_count(admin, &grant.head, deadline),
    )?;
    verify(grant)?;
    Ok(total)
}

fn page(admin: &Path, head: &str, offset: usize, oldest: bool, deadline: Instant) -> Result<Page> {
    let (offset, total) = if oldest {
        let total = private_count(admin, head, deadline)?;
        ((total - 1) / PAGE_SIZE * PAGE_SIZE, Some(total))
    } else {
        (offset, None)
    };
    let bytes = git(
        admin,
        &[
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-notes",
            "--no-color",
            "--no-decorate",
            "--no-patch",
            "--no-ext-diff",
            "--no-textconv",
            "--encoding=UTF-8",
            "-z",
            LOG_FORMAT,
            &format!("--skip={offset}"),
            &format!("--max-count={}", PAGE_SIZE + 1),
            head,
            "--",
        ],
        BYTES as u64,
        deadline,
    )?;
    check_page_records(&bytes)?;
    let mut commits = parse_log(&bytes)?;
    let mut seen = HashSet::new();
    if commits.is_empty()
        || commits.len() > PAGE_SIZE + 1
        || (offset == 0 && commits[0].sha != head)
        || total.is_some_and(|count| offset + commits.len() != count)
        || commits.iter().any(|row| {
            !oid(&row.sha)
                || !seen.insert(&row.sha)
                || row.parents.iter().any(|id| !oid(id) || seen.contains(id))
        })
    {
        return Err(invalid(UNAVAILABLE).into());
    }
    // Retain the very same ordered parent seam as a full-family page.
    let (next, next_sha, next_parents) = if commits.len() > PAGE_SIZE {
        let witness = commits.remove(PAGE_SIZE);
        (
            Some(offset + PAGE_SIZE),
            Some(witness.sha),
            Some(witness.parents),
        )
    } else {
        (None, None, None)
    };
    let result = Page {
        offset,
        total,
        commits,
        next,
        next_sha,
        next_parents,
    };
    // Git's NUL-delimited output can fit while the JSON-escaped page
    // (including the continuation witness) would overflow its budget.
    check_encoded(&result)?;
    Ok(result)
}

/// Require the exact primary observation on both sides of the isolated read.
/// No public entry point can substitute a revision, wider family or object path.
pub fn read(grant: &Primary, offset: usize, oldest: bool) -> Result<Page> {
    verify(grant)?;
    let page = read_objects(
        &grant.path,
        &grant.head,
        &grant.refs,
        &grant.tags,
        offset,
        oldest,
    )?;
    verify(grant)?;
    Ok(page)
}

fn verify(grant: &Primary) -> Result<()> {
    let fresh = super::catalog::inspect_primary(&grant.path).map_err(|_| invalid(UNAVAILABLE))?;
    if fresh != *grant
        || fresh.path.as_os_str() != grant.path.as_os_str()
        || fresh.git_dir.as_os_str() != grant.git_dir.as_os_str()
    {
        return Err(invalid(UNAVAILABLE).into());
    }
    Ok(())
}

fn read_objects(
    root: &Path,
    head: &str,
    refs: &[String],
    tags: &[TagTip],
    offset: usize,
    oldest: bool,
) -> Result<Page> {
    if offset >= MAX_OBJECTS || !offset.is_multiple_of(PAGE_SIZE) || (oldest && offset != 0) {
        return Err(invalid(UNAVAILABLE).into());
    }
    with_private(root, head, refs, tags, |admin, _, deadline| {
        page(admin, head, offset, oldest, deadline)
    })
}

fn with_private<T>(
    root: &Path,
    head: &str,
    refs: &[String],
    tags: &[TagTip],
    read: impl FnOnce(&Path, &BTreeMap<PathBuf, Stamp>, Instant) -> Result<T>,
) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(20);
    if !oid(head)
        || refs.len().saturating_add(tags.len()) > 512
        || refs.iter().any(|id| !oid(id))
        || tags.iter().any(|tag| {
            !oid(&tag.oid)
                || tag
                    .peeled
                    .as_deref()
                    .is_some_and(|id| !tag.packed || !oid(id))
        })
    {
        return Err(invalid(UNAVAILABLE).into());
    }
    let temp = std::env::temp_dir().canonicalize()?;
    if temp.starts_with(root) {
        return Err(invalid(UNAVAILABLE).into());
    }
    directory(&temp)?;
    for parent in temp.ancestors() {
        if parent
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        match fs::symlink_metadata(parent.join(".git")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(invalid(UNAVAILABLE).into()),
        }
    }
    let private = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(temp)?;
    let admin = private.path();
    let objects = admin.join("objects");
    fs::create_dir(&objects)?;
    fs::create_dir(admin.join("refs"))?;
    fs::write(admin.join("HEAD"), format!("{head}\n"))?;
    fs::write(
        admin.join("config"),
        b"[core]\nrepositoryformatversion=0\nbare=true\n",
    )?;
    let observed = capture(root, Some(&objects), deadline)?;
    verify_objects(admin, head, refs, tags, deadline)?;
    let result = read(admin, &observed, deadline)?;
    if observed != capture(root, None, deadline)? {
        return Err(invalid(UNAVAILABLE).into());
    }
    check(deadline)?;
    private.close()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::fs::symlink;

    thread_local! {
        pub(super) static STORE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
        static VERBS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    // Observe only the command about to spawn. The observer is excluded
    // from every production build and retains only the fixed verb names.
    pub(super) fn assert_isolated(command: &Command, input: Option<&[u8]>) {
        assert_eq!(command.get_program(), git_program());
        let dir = command.get_current_dir().unwrap();
        STORE.with_borrow_mut(|last| *last = Some(dir.to_path_buf()));
        assert_eq!(
            dir.parent().unwrap(),
            std::env::temp_dir().canonicalize().unwrap()
        );
        assert!(dir.join("refs").read_dir().unwrap().next().is_none());
        assert!(!dir.join("worktrees").exists());
        assert!(!dir.join("index").exists());
        let env: BTreeMap<_, _> = command
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.unwrap().to_str().unwrap()))
            .collect();
        let here = dir.to_str().unwrap();
        let objects = dir.join("objects");
        assert_eq!(
            env,
            BTreeMap::from([
                ("GIT_ALLOW_PROTOCOL", ""),
                ("GIT_ATTR_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_SYSTEM", "/dev/null"),
                ("GIT_DIR", here),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_NO_REPLACE_OBJECTS", "1"),
                ("GIT_OBJECT_DIRECTORY", objects.to_str().unwrap()),
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("GIT_TRACE2", "0"),
                ("GIT_TRACE2_EVENT", "0"),
                ("GIT_TRACE2_PERF", "0"),
                ("HOME", here),
                ("LC_ALL", "C"),
                ("PATH", "/usr/bin:/bin"),
                ("TMPDIR", here),
                ("XDG_CONFIG_HOME", here),
            ])
        );
        let args: Vec<_> = command.get_args().map(|s| s.to_str().unwrap()).collect();
        let prefix = [
            "--no-pager",
            "--no-lazy-fetch",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ];
        let invocation = args.strip_prefix(prefix.as_slice()).unwrap();
        if let Some(input) = input {
            assert_eq!(
                invocation,
                ["cat-file", "--batch-check=%(objectname) %(objecttype)"]
            );
            let data = std::str::from_utf8(input).unwrap();
            assert!((1..=512).contains(&data.lines().count()));
            assert!(data
                .split_inclusive('\n')
                .all(|line| line.strip_suffix("^{}\n").is_some_and(oid)));
        }
        let (verb, params) = invocation.split_first().unwrap();
        assert!(matches!(*verb, "cat-file" | "fsck" | "rev-list" | "log"));
        assert!(params.iter().all(|arg| oid(arg)
            || (*verb == "log" && *arg == "-z")
            || (arg.starts_with("--") && !arg.contains('/'))));
        VERBS.with_borrow_mut(|calls| calls.push(verb.to_string()));
    }

    pub(super) fn take_calls() -> Vec<String> {
        VERBS.with_borrow_mut(std::mem::take)
    }

    pub(super) fn fixture_git(root: &Path, args: &[&str], input: Option<Vec<u8>>) -> String {
        let mut cmd = Command::new(git_program());
        cmd.current_dir(root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(args);
        let data = bounded_output(cmd, input, 16 * 1024).unwrap();
        String::from_utf8(data).unwrap().trim_end().to_owned()
    }

    pub(super) fn fixture(count: usize) -> (tempfile::TempDir, PathBuf, String) {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().canonicalize().unwrap().join("한글 main");
        fs::create_dir(&root).unwrap();
        fixture_git(
            &root,
            &[
                "init",
                "-q",
                "--template=",
                "-b",
                "main",
                "--object-format=sha1",
            ],
            None,
        );
        let mut input = String::new();
        for n in 0..count {
            let subject = format!("row {n}");
            input.push_str(&format!(
                "commit refs/heads/main\ncommitter Test <test@example.invalid> {} +0000\ndata {}\n{subject}\n\n",
                1_700_000_000 + n, subject.len()
            ));
        }
        input.push_str("done\n");
        fixture_git(
            &root,
            &["fast-import", "--quiet", "--done"],
            Some(input.into_bytes()),
        );
        let head = fixture_git(&root, &["rev-parse", "HEAD"], None);
        (sandbox, root, head)
    }

    #[test]
    fn private_packed_walk_preserves_topo_order_and_root_seam() {
        let (_home, root, head) = fixture(101);
        fixture_git(&root, &["repack", "-adq"], None);
        let expected = fixture_git(&root, &["rev-list", "--topo-order", "HEAD", "--"], None);
        // A synthetic trap at the live checkout would reject Git invocation
        // there. The object reader neither reads this config nor calls Git on it.
        fs::write(root.join(".git/config"), b"[invalid\n").unwrap();
        let refs = std::slice::from_ref(&head);
        drop(take_calls());
        let first = read_objects(&root, &head, refs, &[], 0, false).unwrap();
        assert_eq!(take_calls(), ["cat-file", "fsck", "log"]);
        assert_eq!(first.next, Some(100));
        assert_eq!(first.commits.len(), 100);
        assert_eq!(first.commits[0].subject, "row 100");
        let last = read_objects(&root, &head, refs, &[], 100, false).unwrap();
        assert_eq!(take_calls(), ["cat-file", "fsck", "log"]);
        assert_eq!(last.commits.len(), 1);
        assert_eq!(first.next_sha.as_ref(), Some(&last.commits[0].sha));
        assert_eq!(first.next_parents.as_ref(), Some(&last.commits[0].parents));
        assert_eq!(last.next, None);
        let jump = read_objects(&root, &head, refs, &[], 0, true).unwrap();
        assert_eq!(take_calls(), ["cat-file", "fsck", "rev-list", "log"]);
        assert_eq!((jump.offset, jump.total), (100, Some(101)));
        assert_eq!(jump.commits[0].sha, last.commits[0].sha);
        assert!(first
            .commits
            .iter()
            .chain(&last.commits)
            .map(|row| row.sha.as_str())
            .eq(expected.lines()));
    }

    #[test]
    fn repeated_reads_copy_fresh_objects_and_drop_private_stores() {
        // These synthetic histories contain tiny, identical trees. Measure
        // copy work separately from a full read, without caching any proof.
        for count in [1_000, 10_000] {
            let (_tmp, root, head) = fixture(count);
            fixture_git(&root, &["pack-refs", "--all", "--prune"], None);
            let end = count - 100;
            let expected = fixture_git(
                &root,
                &[
                    "rev-list",
                    "--topo-order",
                    &format!("--skip={end}"),
                    &head,
                    "--",
                ],
                None,
            );
            let slot = root.join(".git/worktrees/record");
            fs::create_dir_all(&slot).unwrap();
            for marker in ["gitdir", "commondir", "HEAD"] {
                fs::write(slot.join(marker), b"opaque\0never resolved").unwrap();
            }
            let grant = super::super::catalog::inspect_primary(&root).unwrap();
            assert_eq!(super::count(&grant).unwrap(), count);
            let sample = tempfile::tempdir().unwrap();
            let start = Instant::now();
            let copied =
                capture(&root, Some(sample.path()), start + Duration::from_secs(20)).unwrap();
            let copy = start.elapsed();
            let bytes: u64 = copied
                .iter()
                .filter(|(p, _)| sample.path().join(p).is_file())
                .map(|(_, stamp)| stamp.size)
                .sum();
            assert!(bytes > 0 && bytes <= MAX_STORED);
            sample.close().unwrap();

            let mut times = Vec::new();
            for (offset, oldest) in [(0, false), (100, false), (0, true)] {
                drop(take_calls());
                let start = Instant::now();
                let actual = read(&grant, offset, oldest).unwrap();
                times.push(start.elapsed().as_micros());
                assert_eq!(actual.commits.len(), 100);
                if oldest {
                    assert_eq!(take_calls(), ["cat-file", "fsck", "rev-list", "log"]);
                    assert_eq!(actual.total, Some(count));
                    assert!(actual
                        .commits
                        .iter()
                        .map(|c| c.sha.as_str())
                        .eq(expected.lines()));
                } else {
                    assert_eq!(take_calls(), ["cat-file", "fsck", "log"]);
                    assert_eq!(actual.offset, offset);
                }
                STORE.with_borrow_mut(|last| assert!(!last.take().unwrap().exists()));
            }
            eprintln!("primary benchmark commits={count} copied_bytes={bytes} isolated_copy_us={} first_next_oldest_us={times:?}",copy.as_micros());
        }
    }

    #[test]
    fn oversized_store_stops_before_git_and_cannot_return_an_earlier_page() {
        let (_tmp, root, head) = fixture(2);
        read_objects(&root, &head, &[], &[], 0, false).unwrap();
        drop(take_calls());
        let bucket = root.join(".git/objects/ff");
        fs::create_dir_all(&bucket).unwrap();
        let file = File::create_new(bucket.join("f".repeat(38))).unwrap();
        file.set_len(MAX_STORED + 1).unwrap();
        assert!(read_objects(&root, &head, &[], &[], 0, false).is_err());
        assert!(take_calls().is_empty());
    }

    #[test]
    fn pack_index_body_corruption_blocks_rows() {
        let (_home, root, head) = fixture(101);
        fixture_git(&root, &["repack", "-adq"], None);
        let path = fs::read_dir(root.join(".git/objects/pack"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "idx"))
            .unwrap();
        let mut bytes = fs::read(&path).unwrap();
        // Flip a v2 entry CRC without touching the header, the OID table or
        // the stored checksum. Looking up HEAD alone cannot prove integrity.
        assert_eq!(&bytes[..8], b"\xfftOc\0\0\0\x02");
        let count = u32::from_be_bytes(bytes[1028..1032].try_into().unwrap()) as usize;
        bytes[1032 + count * 20] ^= 1;
        // Git creates pack indexes read-only. Install the deliberately
        // corrupt test bytes as a separate file in this disposable store.
        let damaged = root.join("damaged.idx");
        fs::write(&damaged, bytes).unwrap();
        fs::rename(damaged, path).unwrap();
        drop(take_calls());
        assert!(read_objects(&root, &head, &[], &[], 0, false).is_err());
        assert!(!take_calls().iter().any(|verb| verb == "log"));
    }

    #[test]
    fn rejects_unknown_boundary_and_non_commit_or_missing_tips() {
        let (_home, root, head) = fixture(1);
        let tree = fixture_git(&root, &["rev-parse", "HEAD^{tree}"], None);
        assert_eq!(
            read_objects(&root, &head, &[], &[], 0, true).unwrap().total,
            Some(1)
        );
        for bad in [tree, "f".repeat(40), "HEAD".to_owned(), "--all".to_owned()] {
            assert!(read_objects(&root, &head, &[bad], &[], 0, false).is_err());
        }
        for (offset, oldest) in [(1, false), (100, true), (100, false), (MAX_OBJECTS, false)] {
            assert!(read_objects(&root, &head, &[], &[], offset, oldest).is_err());
        }
        fs::write(root.join(".git/shallow"), format!("{head}\n")).unwrap();
        assert!(read_objects(&root, &head, &[], &[], 0, false).is_err());
    }

    #[test]
    fn rejects_redirected_duplicate_or_damaged_storage() {
        let (_home, root, head) = fixture(2);
        let objects = root.join(".git/objects");
        let invalid = || assert!(read_objects(&root, &head, &[], &[], 0, false).is_err());
        for marker in [
            "info/alternates",
            "info/http-alternates",
            "pack/invalid.promisor",
        ] {
            let path = objects.join(marker);
            fs::write(&path, b"disabled\n").unwrap();
            invalid();
            fs::remove_file(path).unwrap();
        }
        let parent = fixture_git(&root, &["rev-parse", "HEAD^"], None);
        let path = objects.join(&head[..2]).join(&head[2..]);
        let elsewhere = root.join("held");
        fs::hard_link(&path, &elsewhere).unwrap();
        invalid();
        fs::remove_file(&path).unwrap();
        symlink(&elsewhere, &path).unwrap();
        invalid();
        fs::remove_file(&path).unwrap();
        // A valid object stored under the wrong name must not produce rows.
        fs::copy(objects.join(&parent[..2]).join(&parent[2..]), path).unwrap();
        invalid();
    }
}
