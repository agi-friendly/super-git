//! Windows parent discovery: metadata-only proposals, NEVER a checkout grant.
//! No Git process or linked pointer resolution is permitted here.
use super::super::{Assessment, Layout, REVIEW};
use super::{windows_identity, Check, Identity, BARE, CHANGED, LINK, MARKER, NESTED, PATH};
use super::{Metadata, FILE_LIMIT, LIMIT, VOLUME};
use crate::git::log::catalog::Catalog;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::*;

const STEP: usize = 100;
const DEPTH: usize = 5;
const ENTRIES: usize = 20_000;
const DIRECTORIES: usize = 2_000;
const ISSUES: usize = 100;
const BRANCH_LONG: &str = "Branch label exceeds preview limit. Review this checkout directly.";
const TIMEOUT: &str = "Time limit reached. Search a narrower folder.";
const FAMILY: &str = "Windows parent search cannot follow linked worktrees or family records. Choose the checkout directly.";
const INVALID: &str =
    "Choose an exact local project folder without aliases, hidden or device components.";

fn skip(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.')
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
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|s| {
            matches!(
                s,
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
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains([':', '/', '\\', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !reserved
}

// Only add the verbatim prefix; never normalize aliases, case or traversal.
fn exact(path: &Path) -> Check<PathBuf> {
    let raw = path.to_str().ok_or(INVALID)?;
    if raw.len() >= 1024 || raw.contains('/') {
        return Err(INVALID);
    }
    let mut parts = path.components();
    let prefix = match parts.next() {
        Some(Component::Prefix(p)) => p.kind(),
        _ => return Err(INVALID),
    };
    let drive = match prefix {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        _ => return Err(INVALID),
    };
    if parts.next() != Some(Component::RootDir) {
        return Err(INVALID);
    }
    let mut result = PathBuf::from(format!(r"\\?\{}:\", char::from(drive)));
    for part in parts {
        let Component::Normal(n) = part else {
            return Err(INVALID);
        };
        if !n.to_str().is_some_and(literal) {
            return Err(INVALID);
        }
        result.push(n);
    }
    let expected = match prefix {
        Prefix::Disk(_) => format!(r"\\?\{raw}"),
        Prefix::VerbatimDisk(_) => raw.to_owned(),
        _ => return Err(INVALID),
    };
    if result.as_os_str() != expected.as_str() {
        return Err(INVALID);
    }
    Ok(result)
}

fn basic(file: &File) -> Check<FILE_BASIC_INFO> {
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: borrowed live handle and correctly sized output buffer.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&mut info as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    } == 0
        || info.FileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0
    {
        return Err(LINK);
    }
    Ok(info)
}

fn insensitive(file: &File) -> Check<()> {
    let mut info = FILE_CASE_SENSITIVE_INFO::default();
    // SAFETY: borrowed live handle and correctly sized output buffer.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileCaseSensitiveInfo,
            (&mut info as *mut FILE_CASE_SENSITIVE_INFO).cast(),
            std::mem::size_of::<FILE_CASE_SENSITIVE_INFO>() as u32,
        )
    } == 0
        || info.Flags != 0
    {
        return Err(INVALID);
    }
    Ok(())
}

struct Held {
    path: PathBuf,
    file: File,
    id: Identity,
    _ancestors: Vec<File>,
}
impl Held {
    fn open(path: &Path) -> Check<Option<Self>> {
        let path = exact(path)?;
        let (canonical, file, id, ancestors) = match windows_identity::discovery_open(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(LINK),
        };
        if path.as_os_str() != canonical.as_os_str() {
            return Err(INVALID);
        }
        for parent in &ancestors {
            basic(parent)?;
            insensitive(parent)?;
        }
        basic(&file)?;
        if id.directory {
            insensitive(&file)?;
        } else if id.links != 1 {
            return Err(LINK);
        }
        Ok(Some(Self {
            path,
            file,
            id,
            _ancestors: ancestors,
        }))
    }
    fn folder(path: &Path) -> Check<Self> {
        let held = Self::open(path)?.ok_or(PATH)?;
        if !held.id.directory || basic(&held.file)?.FileAttributes & FILE_ATTRIBUTE_HIDDEN != 0 {
            return Err(INVALID);
        }
        Ok(held)
    }
    fn child(&self, name: &str) -> Check<Option<Self>> {
        if !literal(name) {
            return Err(INVALID);
        }
        let child = Self::open(&self.path.join(name))?;
        if child
            .as_ref()
            .is_some_and(|c| c.id.volume != self.id.volume)
        {
            return Err(LINK);
        }
        Ok(child)
    }
    fn stamp(&self, hash: &mut Sha256, revision: bool) -> Check<()> {
        hash.update((self.path.as_os_str().as_encoded_bytes().len() as u64).to_be_bytes());
        hash.update(self.path.as_os_str().as_encoded_bytes());
        hash.update(self.id.volume.to_be_bytes());
        hash.update(self.id.id);
        hash.update(self.id.created.to_be_bytes());
        if revision {
            let info = basic(&self.file)?;
            hash.update(info.ChangeTime.to_be_bytes());
            hash.update(info.LastWriteTime.to_be_bytes());
            hash.update(info.FileAttributes.to_be_bytes());
            hash.update(self.id.size.to_be_bytes());
        }
        Ok(())
    }
    fn root_id(&self) -> Check<String> {
        let mut hash = Sha256::new();
        hash.update(b"super-git.windows.discovery.root.v1");
        self.stamp(&mut hash, false)?;
        Ok(format!("{:x}", hash.finalize()))
    }
    fn marker(&self) -> Check<Option<Self>> {
        if let Some(marker) = self.child(".git")? {
            return Ok(Some(marker));
        }
        if self.child("HEAD")?.is_some() {
            for name in ["objects", "refs", "packed-refs", "commondir"] {
                if self.child(name)?.is_some() {
                    return Err(BARE);
                }
            }
        }
        Ok(None)
    }
}

// Strict standalone metadata policy: no alias, offline hydration, hardlink
// or reparse. The ordinary direct reader keeps its original helpers.
pub(in crate::git::log::catalog::discovery) fn strict_metadata(
    path: &Path,
    device: u64,
) -> Check<Option<Metadata>> {
    match Held::open(path)? {
        Some(held) if held.id.volume == device => Ok(Some(Metadata(held.id))),
        Some(_) => Err(VOLUME),
        None => Ok(None),
    }
}
pub(in crate::git::log::catalog::discovery) fn strict_text(
    path: &Path,
    device: u64,
) -> Check<String> {
    let held = Held::open(path)?.ok_or(MARKER)?;
    if held.id.volume != device || held.id.directory || held.id.links != 1 {
        return Err(MARKER);
    }
    if held.id.size > FILE_LIMIT {
        return Err(LIMIT);
    }
    let before = basic(&held.file)?;
    let mut bytes = String::new();
    (&held.file)
        .take(FILE_LIMIT + 1)
        .read_to_string(&mut bytes)
        .map_err(|_| MARKER)?;
    let after = basic(&held.file)?;
    if bytes.len() as u64 != held.id.size
        || bytes.contains('\0')
        || before.ChangeTime != after.ChangeTime
        || before.LastWriteTime != after.LastWriteTime
        || before.FileAttributes != after.FileAttributes
    {
        return Err(CHANGED);
    }
    Ok(bytes)
}

fn root(path: &Path) -> Check<Held> {
    let path = exact(path)?;
    let names = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>();
    if names.len() < 2
        || (names.len() < 3 && names[0].eq_ignore_ascii_case("Users"))
        || [
            "Windows",
            "Program Files",
            "Program Files (x86)",
            "ProgramData",
            "System Volume Information",
            "$Recycle.Bin",
        ]
        .iter()
        .any(|name| names[0].eq_ignore_ascii_case(name))
        || names.iter().any(|name| skip(name))
    {
        return Err(INVALID);
    }
    let held = Held::folder(&path)?;
    // Only ancestor marker stat, no enumeration or pointer read outside root.
    for ancestor in path.ancestors().take_while(|p| p.file_name().is_some()) {
        if Held::folder(ancestor)?.marker()?.is_some() {
            return Err(NESTED);
        }
    }
    Ok(held)
}

/// This metadata-only proposal is not authority to open a log or register.
pub fn standalone_assess(root_path: &Path, path: &Path) -> Check<Assessment> {
    let parent = root(root_path)?;
    assess(&parent, path, true)
}
fn member(parent: &Held, path: &Path) -> Check<(Held, Held)> {
    let path = exact(path)?;
    let suffix = path.strip_prefix(&parent.path).map_err(|_| PATH)?;
    if !(1..=DEPTH).contains(&suffix.components().count())
        || suffix
            .iter()
            .any(|n| !n.to_str().is_some_and(|s| literal(s) && !skip(s)))
    {
        return Err(PATH);
    }
    let folder = Held::folder(&path)?;
    if folder.id.volume != parent.id.volume {
        return Err(LINK);
    }
    for current in path.ancestors().skip(1).take_while(|p| *p != parent.path) {
        if Held::folder(current)?.marker()?.is_some() {
            return Err(NESTED);
        }
    }
    let marker = folder.marker()?.ok_or(MARKER)?;
    Ok((folder, marker))
}
fn assess(parent: &Held, path: &Path, double_check: bool) -> Check<Assessment> {
    let (folder, marker) = member(parent, path)?;
    let path = folder.path.clone();
    if !marker.id.directory || marker.child("worktrees")?.is_some() {
        return Err(FAMILY);
    }
    // Hold exact .git before Layout; linked interpretation explicitly disabled.
    let layout = Layout::inspect_mode(&parent.path, &path, false)?;
    if layout.admin != marker.path || layout.common != marker.path || layout.review {
        return Err(REVIEW);
    }
    let entry = layout.entry(&path)?;
    if (double_check && Layout::inspect_mode(&parent.path, &path, false)? != layout)
        || marker.child("worktrees")?.is_some()
        || folder.marker()?.is_none_or(|after| after.id != marker.id)
    {
        return Err(CHANGED);
    }
    Ok(Assessment {
        catalog: Catalog {
            selected: path,
            entries: vec![entry],
        },
        proof: layout.proof,
        needs_review: false,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandaloneCursor {
    root_id: String,
    walk_id: String,
    checked: usize,
}
#[derive(Debug, Serialize)]
pub struct StandaloneIssue {
    pub path: PathBuf,
    pub reason: &'static str,
}
#[derive(Debug, Serialize)]
pub struct StandaloneBatch {
    pub root: PathBuf,
    pub root_id: String,
    pub entries: Vec<Assessment>,
    pub issues: Vec<StandaloneIssue>,
    pub issue_count: usize,
    pub directories: usize,
    pub checked: usize,
    pub remaining: usize,
    pub partial: Option<&'static str>,
    pub next: Option<StandaloneCursor>,
    // A separate native Finder projection, never serialized as selectable
    // standalone assessment rows.
    #[serde(skip)]
    direct_candidates: Vec<DirectCandidate>,
}

/// An observed ordinary marker, not a registered Checkout or direct grant.
/// Internal witness fields never appear in the renderer DTO.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectCandidate {
    pub path: PathBuf,
    pub name: String,
    pub branch: Option<String>,
    pub linked_marker: bool,
    pub reason: Option<String>,
    witness: [u8; 32],
    metadata_proof: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinderIssue {
    pub path: PathBuf,
    pub reason: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinderBatch {
    pub root: PathBuf,
    pub root_id: String,
    pub candidates: Vec<DirectCandidate>,
    pub issues: Vec<FinderIssue>,
    pub issue_count: usize,
    pub directories: usize,
    pub checked: usize,
    pub remaining: usize,
    pub partial: Option<String>,
    pub next: Option<StandaloneCursor>,
}
#[derive(Clone, PartialEq, Eq)]
struct Record {
    path: PathBuf,
    marker: bool,
    linked_marker: bool,
    revision: [u8; 32],
}
fn record(folder: &Held) -> Check<Record> {
    let marker = folder.marker()?;
    record_parts(folder, marker.as_ref())
}
fn record_parts(folder: &Held, marker: Option<&Held>) -> Check<Record> {
    let mut hash = Sha256::new();
    folder.stamp(&mut hash, true)?;
    if let Some(marker) = marker {
        marker.stamp(&mut hash, true)?;
    }
    Ok(Record {
        path: folder.path.clone(),
        marker: marker.is_some(),
        linked_marker: marker.is_some_and(|m| !m.id.directory),
        revision: hash.finalize().into(),
    })
}
#[derive(Default)]
struct Walk {
    folders: Vec<Record>,
    markers: Vec<Record>,
    issues: Vec<StandaloneIssue>,
    issue_count: usize,
    listed: usize,
    directories: usize,
    partial: Option<&'static str>,
}
impl Walk {
    fn issue(&mut self, path: &Path, reason: &'static str) {
        self.issue_count += 1;
        if self.issues.len() < ISSUES {
            self.issues.push(StandaloneIssue {
                path: path.to_owned(),
                reason,
            });
        }
    }
    fn names(&mut self, folder: &Held, deadline: Instant) -> Check<Vec<(String, [u8; 16])>> {
        // Enumerate the opened native directory rather than reopening a
        // pathname. Compare each returned ID to the subsequently opened child.
        let (canonical, listing, id, _chain) =
            windows_identity::discovery_open(&folder.path).map_err(|_| PATH)?;
        if canonical != folder.path || id != folder.id {
            return Err(CHANGED);
        }
        let mut names = Vec::new();
        let mut buffer = vec![0u64; 8192];
        let mut restart = true;
        loop {
            if Instant::now() >= deadline {
                return Err(TIMEOUT);
            }
            buffer.fill(0);
            let class = if restart {
                FileIdExtdDirectoryRestartInfo
            } else {
                FileIdExtdDirectoryInfo
            };
            restart = false;
            let length = std::mem::size_of_val(buffer.as_slice());
            // SAFETY: borrowed live handle; aligned initialized writable buffer.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    listing.as_raw_handle(),
                    class,
                    buffer.as_mut_ptr().cast(),
                    length as u32,
                )
            };
            if ok == 0 {
                if std::io::Error::last_os_error().raw_os_error()
                    == Some(windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES as i32)
                {
                    break;
                }
                return Err(PATH);
            }
            // SAFETY: initialized buffer; length is its exact allocated byte size.
            let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length) };
            let mut offset = 0usize;
            let header = std::mem::offset_of!(FILE_ID_EXTD_DIR_INFO, FileName);
            loop {
                if Instant::now() >= deadline {
                    return Err(TIMEOUT);
                }
                let tail = bytes.get(offset..).ok_or(CHANGED)?;
                if tail.len() < std::mem::size_of::<FILE_ID_EXTD_DIR_INFO>() {
                    return Err(CHANGED);
                }
                // SAFETY: size checked; integer-only C struct, unaligned read.
                let info = unsafe {
                    tail.as_ptr()
                        .cast::<FILE_ID_EXTD_DIR_INFO>()
                        .read_unaligned()
                };
                let name_len = info.FileNameLength as usize;
                if name_len == 0 || name_len > 510 || !name_len.is_multiple_of(2) {
                    return Err(CHANGED);
                }
                let end = header.checked_add(name_len).ok_or(CHANGED)?;
                let wide = tail
                    .get(header..end)
                    .ok_or(CHANGED)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes(*b))
                    .collect::<Vec<_>>();
                if !matches!(wide.as_slice(), [46] | [46, 46]) {
                    if self.listed == ENTRIES {
                        self.partial = Some("Stopped at the 20,000 entry limit.");
                        return Ok(Vec::new());
                    }
                    self.listed += 1;
                    match String::from_utf16(&wide) {
                        Ok(name) if literal(&name) => {
                            let flags = info.FileAttributes;
                            if flags & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) != 0
                            {
                                self.issue(&folder.path.join(&name), LINK);
                            } else if flags & FILE_ATTRIBUTE_DIRECTORY != 0
                                && flags & FILE_ATTRIBUTE_HIDDEN == 0
                                && !skip(&name)
                            {
                                names.push((name, info.FileId.Identifier));
                            }
                        }
                        _ => self.issue(&folder.path, INVALID),
                    }
                }
                let next = info.NextEntryOffset as usize;
                if next == 0 {
                    break;
                }
                if next < end || next >= tail.len() || !next.is_multiple_of(8) {
                    return Err(CHANGED);
                }
                offset = offset.checked_add(next).ok_or(CHANGED)?;
            }
        }
        names.sort_unstable();
        Ok(names)
    }
    fn descend(&mut self, folder: &Held, depth: usize, deadline: Instant) -> Check<()> {
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        self.directories += 1;
        let entry = match record(folder) {
            Ok(entry) => entry,
            Err(reason) => {
                self.issue(&folder.path, reason);
                return Ok(());
            }
        };
        if entry.marker {
            self.markers.push(entry);
            return Ok(());
        }
        self.folders.push(entry);
        let names = self.names(folder, deadline)?;
        for (name, expected_id) in names {
            if Instant::now() >= deadline {
                return Err(TIMEOUT);
            }
            let path = folder.path.join(&name);
            if depth == DEPTH {
                self.issue(&path, "Skipped beyond the depth limit of 5.");
            } else if self.directories == DIRECTORIES {
                self.partial = Some("Stopped at the 2,000 folder limit.");
                break;
            } else {
                match folder.child(&name) {
                    Ok(Some(child))
                        if child.id.directory
                            && child.id.id == expected_id
                            && basic(&child.file)?.FileAttributes & FILE_ATTRIBUTE_HIDDEN == 0 =>
                    {
                        self.descend(&child, depth + 1, deadline)?
                    }
                    Ok(_) => self.issue(&path, CHANGED),
                    Err(reason) => self.issue(&path, reason),
                }
                if self.partial.is_some() {
                    break;
                }
            }
        }
        Ok(())
    }
    fn digest(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(b"super-git.windows.discovery.walk.v1");
        for item in self.folders.iter().chain(&self.markers) {
            hash.update([u8::from(item.marker)]);
            hash.update(item.revision);
        }
        format!("{:x}", hash.finalize())
    }
    fn recheck(&self, entry: &Record) -> Check<()> {
        if record(&Held::folder(&entry.path)?)? != *entry {
            return Err(CHANGED);
        }
        Ok(())
    }
}

/// Preview only; no renderer authority and no Git subprocess.
pub fn standalone_scan(
    root_path: &Path,
    prior: Option<&StandaloneCursor>,
    expected: Option<&str>,
) -> Check<StandaloneBatch> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let parent = root(root_path)?;
    let root_id = parent.root_id()?;
    if expected.is_some_and(|id| id != root_id) {
        return Err(CHANGED);
    }
    let mut walk = Walk::default();
    walk.descend(&parent, 0, deadline)?;
    walk.markers
        .sort_by(|a, b| a.path.as_os_str().cmp(b.path.as_os_str()));
    let walk_id = walk.digest();
    let start = match prior {
        Some(cursor)
            if cursor.root_id == root_id
                && cursor.walk_id == walk_id
                && cursor.checked > 0
                && cursor.checked.is_multiple_of(STEP)
                && cursor.checked < walk.markers.len() =>
        {
            cursor.checked
        }
        Some(_) => return Err(CHANGED),
        None => 0,
    };
    if prior.is_some() {
        walk.issues.clear();
        walk.issue_count = 0;
    }
    let mut entries = Vec::new();
    let mut direct_candidates = Vec::new();
    let mut checked = start;
    let selected = walk
        .markers
        .iter()
        .skip(start)
        .take(STEP)
        .cloned()
        .collect::<Vec<_>>();
    for item in selected {
        let path = &item.path;
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        let mut candidate = DirectCandidate {
            path: path.clone(),
            name: path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(PATH)?
                .to_owned(),
            branch: None,
            linked_marker: item.linked_marker,
            reason: None,
            witness: item.revision,
            metadata_proof: None,
        };
        match assess(&parent, path, false) {
            Ok(entry) => {
                let branch = &entry.catalog.entries[0].branch;
                if branch.len() > 1024 {
                    candidate.reason = Some(BRANCH_LONG.to_owned());
                    walk.issue(path, BRANCH_LONG);
                } else {
                    candidate.branch = Some(branch.clone());
                }
                candidate.metadata_proof = Some(entry.proof.clone());
                entries.push(entry);
            }
            Err(reason) => {
                candidate.reason = Some(reason.to_owned());
                walk.issue(path, reason);
            }
        }
        direct_candidates.push(candidate);
        checked += 1;
    }
    for item in walk.folders.iter().chain(&walk.markers) {
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        walk.recheck(item)?;
    }
    for entry in &entries {
        if Instant::now() >= deadline {
            return Err(TIMEOUT);
        }
        let after = assess(&parent, &entry.catalog.selected, false)?;
        if after.proof != entry.proof || after.catalog.entries != entry.catalog.entries {
            return Err(CHANGED);
        }
    }
    if parent.root_id()? != root_id {
        return Err(CHANGED);
    }
    let remaining = walk.markers.len() - checked;
    let next = (remaining != 0).then(|| StandaloneCursor {
        root_id: root_id.clone(),
        walk_id,
        checked,
    });
    Ok(StandaloneBatch {
        root: parent.path.clone(),
        root_id,
        entries,
        issues: walk.issues,
        issue_count: walk.issue_count,
        directories: walk.directories,
        checked,
        remaining,
        partial: walk
            .partial
            .or((remaining != 0).then_some("Continue to check more worktrees.")),
        next,
        direct_candidates,
    })
}

/// Native marker search. It does not resolve a gitfile, inspect sibling
/// endpoints or invoke Git, even for rows which need a direct review.
pub fn scan_direct_candidates(
    root_path: &Path,
    prior: Option<&StandaloneCursor>,
    expected: Option<&str>,
) -> Check<FinderBatch> {
    let report = standalone_scan(root_path, prior, expected)?;
    let reviewed_issues = report
        .direct_candidates
        .iter()
        .filter(|item| item.reason.is_some())
        .count();
    let issues = report
        .issues
        .into_iter()
        .filter(|issue| {
            !report
                .direct_candidates
                .iter()
                .any(|item| item.path == issue.path)
        })
        .map(|issue| FinderIssue {
            path: issue.path,
            reason: issue.reason.to_owned(),
        })
        .collect();
    Ok(FinderBatch {
        root: report.root,
        root_id: report.root_id,
        candidates: report.direct_candidates,
        issues,
        issue_count: report
            .issue_count
            .checked_sub(reviewed_issues)
            .ok_or(CHANGED)?,
        directories: report.directories,
        checked: report.checked,
        remaining: report.remaining,
        partial: report.partial.map(str::to_owned),
        next: report.next,
    })
}

fn verify_candidate(parent: &Held, item: &DirectCandidate) -> Check<(Held, Held)> {
    let (folder, marker) = member(parent, &item.path)?;
    let observed = record_parts(&folder, Some(&marker))?;
    if observed.path.as_os_str() != item.path.as_os_str()
        || observed.revision != item.witness
        || observed.linked_marker != item.linked_marker
        || folder.path.file_name().and_then(|s| s.to_str()) != Some(item.name.as_str())
    {
        return Err(CHANGED);
    }
    match assess(parent, &item.path, false) {
        Ok(assessment) => {
            let branch = assessment.catalog.entries[0].branch.as_str();
            let (expected_branch, expected_reason) = if branch.len() > 1024 {
                (None, Some(BRANCH_LONG))
            } else {
                (Some(branch), None)
            };
            if item.metadata_proof.as_deref() != Some(assessment.proof.as_str())
                || item.branch.as_deref() != expected_branch
                || item.reason.as_deref() != expected_reason
            {
                return Err(CHANGED);
            }
        }
        Err(reason)
            if item.metadata_proof.is_none()
                && item.branch.is_none()
                && item.reason.as_deref() == Some(reason) => {}
        _ => return Err(CHANGED),
    }
    Ok((folder, marker))
}

/// Execute an EXPLICITLY consented direct-family review while the original
/// exact marker and native directories stay held. Caller owns the separate
/// native consent; this witness itself is NOT permission to inspect a family.
/// The family callback may now inspect its distinct direct scope. No result
/// from a replaced/stale observation is published.
pub fn with_direct_candidate<T>(
    root_path: &Path,
    root_id: &str,
    item: &DirectCandidate,
    review: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    let parent = root(root_path).map_err(String::from)?;
    if parent.root_id().map_err(String::from)? != root_id {
        return Err(CHANGED.into());
    }
    let (_folder, _marker) = verify_candidate(&parent, item).map_err(String::from)?;
    let result = review(&item.path)?;
    if parent.root_id().map_err(String::from)? != root_id {
        return Err(CHANGED.into());
    }
    verify_candidate(&parent, item).map_err(String::from)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::log::catalog::{register, CatalogRequest};
    use std::{fs, os::windows::fs::MetadataExt};
    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::Builder::new()
            .prefix("sg-native-search-")
            .tempdir()
            .unwrap();
        let root = temp.path().canonicalize().unwrap().join("projects");
        fs::create_dir(&root).unwrap();
        (temp, root)
    }
    fn repo(path: &Path) {
        let git = path.join(".git");
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            git.join("config"),
            "[core]\n repositoryformatversion=0\n bare=false\n",
        )
        .unwrap();
    }
    fn digest_tree(root: &Path) -> [u8; 32] {
        fn walk(path: &Path, hash: &mut Sha256) {
            let mut entries = fs::read_dir(path)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect::<Vec<_>>();
            entries.sort();
            for path in entries {
                hash.update(path.as_os_str().as_encoded_bytes());
                let metadata = fs::symlink_metadata(&path).unwrap();
                if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
                if metadata.is_dir() {
                    walk(&path, hash);
                } else {
                    hash.update(fs::read(path).unwrap());
                }
            }
        }
        let mut hash = Sha256::new();
        walk(root, &mut hash);
        hash.finalize().into()
    }
    #[test]
    fn native_108_continue_direct_identity_and_unchanged() {
        let (_temp, root) = fixture();
        for n in 0..108 {
            repo(&root.join(format!("Repo-{n:03}")));
        }
        let before = digest_tree(&root);
        let start = Instant::now();
        let first = standalone_scan(&root, None, None).unwrap();
        eprintln!("first 100 preview elapsed {:?}", start.elapsed());
        assert_eq!(
            (
                first.entries.len(),
                first.checked,
                first.remaining,
                first.issue_count
            ),
            (100, 100, 8, 0)
        );
        let start = Instant::now();
        let second = standalone_scan(&root, first.next.as_ref(), None).unwrap();
        eprintln!("next eight preview elapsed {:?}", start.elapsed());
        assert_eq!(
            (second.entries.len(), second.checked, second.remaining),
            (8, 108, 0)
        );
        assert!(second.next.is_none());
        for item in [&first.entries[0], &second.entries[7]] {
            let direct = register(CatalogRequest {
                path: item.catalog.selected.clone(),
            })
            .unwrap();
            assert_eq!(item.catalog.entries, direct.entries);
        }
        assert_eq!(before, digest_tree(&root));
        repo(&root.join("Repo-108"));
        assert!(standalone_scan(&root, first.next.as_ref(), None).is_err());
        assert_eq!(
            standalone_scan(&root, None, Some(&first.root_id))
                .unwrap()
                .remaining,
            9
        );
        fs::rename(&root, root.with_file_name("retired-projects")).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(standalone_scan(&root, None, Some(&first.root_id)).is_err());
    }
    #[test]
    fn linked_marker_and_family_records_never_become_candidates() {
        let (_temp, root) = fixture();
        repo(&root.join("Good"));
        let outside = root.parent().unwrap().join("outside");
        repo(&outside);
        let linked = root.join("Linked");
        fs::create_dir(&linked).unwrap();
        fs::write(
            linked.join(".git"),
            format!("gitdir: {}\n", outside.join(".git").display()),
        )
        .unwrap();
        repo(&root.join("Family"));
        let slot = root.join("Family/.git/worktrees/side");
        fs::create_dir_all(&slot).unwrap();
        fs::write(
            slot.join("gitdir"),
            format!("{}\n", outside.join(".git").display()),
        )
        .unwrap();
        repo(&root.join("Good/nested"));
        repo(&root.join("node_modules/skip"));
        repo(&root.join(".private/skip"));
        let before = digest_tree(root.parent().unwrap());
        let report = standalone_scan(&root, None, None).unwrap();
        assert_eq!(
            (report.entries.len(), report.checked, report.issue_count),
            (1, 3, 2)
        );
        assert_eq!(report.entries[0].catalog.entries[0].name, "Good");
        assert!(report.issues.iter().all(|i| i.reason == FAMILY));
        assert_eq!(standalone_assess(&root, &linked).unwrap_err(), FAMILY);
        assert!(standalone_assess(&root, &outside).is_err());
        assert!(standalone_assess(&root, &root.join("Good/nested")).is_err());
        assert_eq!(before, digest_tree(root.parent().unwrap()));
    }
    #[test]
    fn exact_alias_replacement_and_metadata_drift_denials() {
        let (_temp, root) = fixture();
        let path = root.join("Garden");
        repo(&path);
        let before = standalone_assess(&root, &path).unwrap();
        assert!(standalone_assess(&root, &root.join("garden")).is_err());
        for invalid in [
            r"\\invalid.invalid\share\work",
            r"\\?\UNC\invalid.invalid\share\work",
            r"\\.\PhysicalDrive0",
            r"C:\Users",
            r"C:\Users\someone",
            r"C:\Windows\System32",
            r"C:\project\..\other",
            r"C:\project\NUL.txt",
            r"C:\project\COM쨔.txt",
        ] {
            assert!(
                standalone_scan(Path::new(invalid), None, None).is_err(),
                "{invalid}"
            );
        }
        fs::write(
            path.join(".git/config"),
            "[core]\n repositoryformatversion=0\n bare=false\n[include]\n path=missing\n",
        )
        .unwrap();
        assert!(standalone_assess(&root, &path).is_err());
        fs::write(
            path.join(".git/config"),
            "[core]\n repositoryformatversion=0\n bare=false\n",
        )
        .unwrap();
        fs::write(path.join(".git/HEAD"), "ref: refs/heads/next\n").unwrap();
        assert_ne!(standalone_assess(&root, &path).unwrap().proof, before.proof);
        let alias = root.join("Alias");
        fs::create_dir(&alias).unwrap();
        fs::create_dir(alias.join(".GIT")).unwrap();
        assert!(standalone_assess(&root, &alias).is_err());
        fs::rename(&path, root.join("Retired")).unwrap();
        repo(&path);
        let replaced = standalone_assess(&root, &path).unwrap();
        assert_ne!(
            replaced.catalog.entries[0].member_id,
            before.catalog.entries[0].member_id
        );
        assert_ne!(replaced.proof, before.proof);
    }
    fn synthetic_git(path: &Path, args: &[&str]) {
        let reply = std::process::Command::new("git")
            .current_dir(path)
            .args([
                "-c",
                "user.name=Discovery Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(
            reply.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&reply.stderr)
        );
    }

    #[test]
    fn actual_committed_git_scope_and_family_exclusion() {
        let (_temp, root) = fixture();
        let path = root.join("Actual Garden");
        fs::create_dir(&path).unwrap();
        synthetic_git(&path, &["init", "-b", "main", "--template="]);
        synthetic_git(
            &path,
            &["commit", "--allow-empty", "--no-gpg-sign", "-m", "fixture"],
        );
        let before = digest_tree(root.parent().unwrap());
        let head = path.join(".git/HEAD");
        let writer = fs::OpenOptions::new().write(true).open(&head).unwrap();
        assert!(standalone_assess(&root, &path).is_err());
        drop(writer);
        let scoped = standalone_scan(&root, None, None).unwrap();
        assert_eq!(scoped.entries.len(), 1);
        let direct = register(CatalogRequest { path: path.clone() }).unwrap();
        assert_eq!(scoped.entries[0].catalog.entries, direct.entries);
        assert_eq!(before, digest_tree(root.parent().unwrap()));
        // Real Git-created linked checkout outside the selected parent. No
        // direct family lookup is used by this scoped scan.
        let sibling = root.parent().unwrap().join("Outside Linked");
        synthetic_git(
            &path,
            &[
                "worktree",
                "add",
                "-b",
                "side",
                sibling.to_str().unwrap().strip_prefix(r"\\?\").unwrap(),
            ],
        );
        let before_family = digest_tree(root.parent().unwrap());
        let report = standalone_scan(&root, None, None).unwrap();
        assert!(report.entries.is_empty());
        assert_eq!(report.checked, 1);
        assert_eq!(report.issues[0].reason, FAMILY);
        assert_eq!(before_family, digest_tree(root.parent().unwrap()));
    }

    #[test]
    fn held_native_namespace_and_bound_controls() {
        let (_temp, root) = fixture();
        let holder = root.join("Held");
        fs::create_dir(&holder).unwrap();
        // The integrated public guard now opens actual read/list access
        // for directories, unlike the original metadata-only diagnostic.
        let (_, direct_hold, _) = windows_identity::checked(&holder, false).unwrap();
        assert!(fs::rename(&holder, root.join("DirectMoved")).is_err());
        drop(direct_hold);
        let held = Held::folder(&holder).unwrap();
        assert!(fs::rename(&holder, root.join("Moved")).is_err());
        assert!(fs::rename(&root, root.with_file_name("RootMoved")).is_err());
        eprintln!("read/list held directory and ancestor rename refused");
        // Child creation is a distinct operation: a directory handle cannot
        // be assumed to prevent creation of a new family slot or config.
        let before = record(&held).unwrap();
        let inserted = fs::create_dir(holder.join("Inserted")).is_ok();
        eprintln!("child insertion while read/list handle held: {inserted}");
        if inserted {
            assert!(record(&held).unwrap() != before);
        }

        drop(held);
        fs::rename(&holder, root.join("Moved")).unwrap();
        fs::create_dir_all(root.join("a/b/c/d/e/f")).unwrap();
        let folder = Held::folder(&root).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut depth = Walk::default();
        depth.descend(&folder, 0, deadline).unwrap();
        assert!(depth
            .issues
            .iter()
            .any(|p| p.reason.contains("depth limit")));
        let mut full = Walk {
            directories: DIRECTORIES - 1,
            ..Default::default()
        };
        full.descend(&folder, 0, deadline).unwrap();
        assert_eq!(full.directories, DIRECTORIES);
        assert!(full.partial.unwrap().contains("2,000"));
        let mut crowded = Walk {
            listed: ENTRIES,
            ..Default::default()
        };
        crowded.descend(&folder, 0, deadline).unwrap();
        assert!(crowded.partial.unwrap().contains("20,000"));
        assert_eq!(
            Walk::default().descend(&folder, 0, Instant::now()),
            Err(TIMEOUT)
        );
    }

    #[test]
    fn finder_108_pages_have_only_explicit_direct_review_candidates() {
        let (_temp, root) = fixture();
        for n in 0..106 {
            repo(&root.join(format!("Repo-{n:03}")));
        }
        repo(&root.join("Family"));
        fs::create_dir_all(root.join("Family/.git/worktrees/side")).unwrap();
        let linked = root.join("LinkedMarker");
        fs::create_dir(&linked).unwrap();
        // No pointer bytes may be interpreted by the scanner: even a
        // nonsensical/remote pointer remains a marker-only direct-review row.
        fs::write(
            linked.join(".git"),
            r"gitdir: \\not-a-real-host.invalid\share\somewhere",
        )
        .unwrap();
        let before = digest_tree(&root);
        let first = scan_direct_candidates(&root, None, None).unwrap();
        let second = scan_direct_candidates(&root, first.next.as_ref(), None).unwrap();
        assert_eq!(
            (first.candidates.len(), first.checked, first.remaining),
            (100, 100, 8)
        );
        assert_eq!(
            (second.candidates.len(), second.checked, second.remaining),
            (8, 108, 0)
        );
        let items = first
            .candidates
            .iter()
            .chain(&second.candidates)
            .collect::<Vec<_>>();
        assert_eq!(items.iter().filter(|i| i.branch.is_some()).count(), 106);
        assert_eq!(
            items
                .iter()
                .filter(|i| i.reason.as_deref() == Some(FAMILY))
                .count(),
            2
        );
        assert_eq!(items.iter().filter(|i| i.linked_marker).count(), 1);
        assert_eq!(first.issue_count + second.issue_count, 0);
        assert_eq!(
            items
                .iter()
                .map(|i| &i.path)
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            108
        );
        assert_eq!(before, digest_tree(&root));
    }

    #[test]
    fn explicit_direct_callback_rejects_stale_marker_and_scope_before_callback() {
        let (_temp, root) = fixture();
        let good = root.join("Good");
        repo(&good);
        let linked = root.join("Linked");
        fs::create_dir(&linked).unwrap();
        fs::write(linked.join(".git"), "malformed marker").unwrap();
        let report = scan_direct_candidates(&root, None, None).unwrap();
        let good_item = report.candidates.iter().find(|i| i.name == "Good").unwrap();
        let linked_item = report.candidates.iter().find(|i| i.linked_marker).unwrap();
        assert!(good_item.branch.is_some() && linked_item.branch.is_none());
        // Native caller may now explicitly review this exact observation.
        let mut callbacks = 0;
        let direct = with_direct_candidate(&root, &report.root_id, good_item, |path| {
            callbacks += 1;
            register(CatalogRequest {
                path: path.to_owned(),
            })
            .map_err(|e| e.to_owned())
        })
        .unwrap();
        assert_eq!(callbacks, 1);
        assert_eq!(direct.entries.len(), 1);
        let forged = DirectCandidate {
            path: root.join("Different"),
            ..good_item.clone()
        };
        let never = |_: &Path| -> Result<(), String> {
            panic!("stale/outside marker invoked direct callback")
        };
        assert!(with_direct_candidate(&root, &report.root_id, &forged, never).is_err());
        fs::write(good.join(".git/HEAD"), "ref: refs/heads/changed\n").unwrap();
        assert!(with_direct_candidate(&root, &report.root_id, good_item, never).is_err());
        fs::write(linked.join(".git"), "different marker").unwrap();
        assert!(with_direct_candidate(&root, &report.root_id, linked_item, never).is_err());
        let refreshed = scan_direct_candidates(&root, None, Some(&report.root_id)).unwrap();
        let selected = refreshed
            .candidates
            .iter()
            .find(|i| i.name == "Good")
            .unwrap();
        // Inserting a family slot while a read/list directory handle is held
        // is possible; the callback result must still be discarded on drift.
        let changed = with_direct_candidate(&root, &refreshed.root_id, selected, |_| {
            fs::create_dir(good.join(".git/worktrees")).unwrap();
            Ok(())
        });
        assert!(changed.is_err());
        fs::rename(&root, root.with_file_name("retired-root")).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(with_direct_candidate(&root, &report.root_id, good_item, never).is_err());
    }

    #[test]
    fn real_linked_marker_requires_new_direct_review_before_outside_family_read() {
        let (_temp, root) = fixture();
        let outside = root.parent().unwrap().join("MainOutside");
        fs::create_dir(&outside).unwrap();
        synthetic_git(&outside, &["init", "-b", "main", "--template="]);
        synthetic_git(
            &outside,
            &["commit", "--allow-empty", "--no-gpg-sign", "-m", "fixture"],
        );
        let side = root.join("Side");
        synthetic_git(
            &outside,
            &[
                "worktree",
                "add",
                "-b",
                "side",
                side.to_str().unwrap().strip_prefix(r"\\?\").unwrap(),
            ],
        );
        let before = digest_tree(root.parent().unwrap());
        let report = scan_direct_candidates(&root, None, None).unwrap();
        assert_eq!(report.candidates.len(), 1);
        let item = &report.candidates[0];
        assert!(item.linked_marker && item.branch.is_none());
        assert_eq!(item.reason.as_deref(), Some(FAMILY));
        assert_eq!(before, digest_tree(root.parent().unwrap()));
        // Explicit native review after consent is a separate scope. Only
        // here may the direct reader consult the outside main sibling.
        let direct = with_direct_candidate(&root, &report.root_id, item, |path| {
            register(CatalogRequest {
                path: path.to_owned(),
            })
            .map_err(|e| e.to_owned())
        })
        .unwrap();
        assert_eq!(direct.entries.len(), 2);
        assert!(direct.entries.iter().any(|e| e.path == outside));
        assert!(direct.entries.iter().any(|e| e.path == side));
        assert_eq!(before, digest_tree(root.parent().unwrap()));
    }

    #[test]
    fn native_reparse_and_hardlink_controls() {
        let (_temp, root) = fixture();
        let outside = root.parent().unwrap().join("outside");
        repo(&outside);
        let shortcut = root.join("Junction");
        // Only this disposable synthetic junction; no admin or host settings.
        let reply = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&shortcut)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(
            reply.status.success(),
            "{}",
            String::from_utf8_lossy(&reply.stderr)
        );
        let linked = root.join("FileMarker");
        fs::create_dir(&linked).unwrap();
        fs::hard_link(outside.join(".git/HEAD"), linked.join(".git")).unwrap();
        let before = digest_tree(root.parent().unwrap());
        let result = standalone_scan(&root, None, None).unwrap();
        assert!(result.entries.is_empty());
        assert_eq!(result.issue_count, 2);
        assert!(standalone_assess(&root, &shortcut).is_err());
        assert_eq!(before, digest_tree(root.parent().unwrap()));
        fs::remove_dir(shortcut).unwrap(); // remove junction entry, never target
        assert!(outside.join(".git/HEAD").is_file());
    }
}
