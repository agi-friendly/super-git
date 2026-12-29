//! Only the selected main checkout is authoritative. A linked admin record
//! is an opaque warning, never evidence about the folder it might describe.
//! This observation never authorizes a family read, even for the primary.
use super::{
    absent, evidence, metadata, repository_id, text, Check, Layout, CHANGED, CONFIG, FILE_LIMIT,
    HEAD, LIMIT, MARKER, PATH, POINTER, VOLUME,
};
use crate::git::log::read_member_generation;
use rustix::fs::{
    fstat, fstatfs, getpath, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags,
};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

mod packed;
#[cfg(any(test, feature = "partial-practice"))]
mod partial;
#[cfg(any(test, feature = "partial-practice"))]
pub(crate) use partial::{inspect_partial, Partial};

const MNT_LOCAL: u32 = 0x1000;
const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK)
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW);

/// Only the main branch is browsable. The other object IDs are inputs to
/// integrity verification in a private object store, not selectable refs.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Primary {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub name: String,
    pub branch: String,
    pub head: String,
    pub refs: Vec<String>,
    pub tags: Vec<TagTip>,
    pub proof: String,
    pub slots: Vec<QuarantinedSlot>,
}

/// A fully peeled packed record carries a stronger claim than a loose tag.
/// Keep both claims for private verification even when the object IDs match.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagTip {
    pub oid: String,
    pub peeled: Option<String>,
    pub packed: bool,
}

/// The label is a local admin name. Never use it as a path or expose the
/// destination, lock reason, linked HEAD or a claim about removability.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuarantinedSlot {
    pub name: String,
    pub locked: bool,
}

// Observe the native metadata boundary in the synthetic reader. Fixture
// preparation and the independent filesystem oracle run outside this scope.
#[cfg(test)]
thread_local! {
    static PATHS: std::cell::RefCell<Option<BTreeSet<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn observe_path(path: &Path) {
    PATHS.with_borrow_mut(|trace| {
        if let Some(paths) = trace {
            paths.insert(path.to_owned());
        }
    });
}

#[cfg(test)]
pub(crate) fn audit_paths<T>(read: impl FnOnce() -> T) -> (T, BTreeSet<PathBuf>) {
    assert!(PATHS.replace(Some(BTreeSet::new())).is_none());
    let result = read();
    (result, PATHS.replace(None).unwrap())
}

struct Folder {
    path: PathBuf,
    file: File,
    device: u64,
}

impl Folder {
    fn parent(path: &Path) -> Check<Self> {
        #[cfg(test)]
        observe_path(path);
        let literal = path.to_str().ok_or(PATH)?;
        if literal.len() >= 1024
            || !path.is_absolute()
            || path.parent().is_none()
            || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
            || literal.contains(':')
            || literal.chars().any(char::is_control)
        {
            return Err(PATH);
        }
        let mut file = File::from(open("/", DIRECTORY, Mode::empty()).map_err(|_| PATH)?);
        for component in path.iter().skip(1) {
            if component == ".." || component.eq_ignore_ascii_case(".git") {
                return Err(PATH);
            }
            file = local_child(&file, component)?;
        }
        let device = file.metadata().map_err(|_| PATH)?.dev();
        let parent = Self {
            path: path.to_owned(),
            file,
            device,
        };
        parent.exact()?;
        Ok(parent)
    }

    fn child(&self, name: &str) -> Check<Self> {
        #[cfg(test)]
        observe_path(&self.path.join(name));
        if name.contains('/') || matches!(name, "" | "." | "..") {
            return Err(PATH);
        }
        let file = local_child(&self.file, name.as_ref())?;
        let child = Self {
            path: self.path.join(name),
            file,
            device: self.device,
        };
        child.exact()?;
        Ok(child)
    }

    fn exact(&self) -> Check<()> {
        if getpath(&self.file).map_err(|_| PATH)?.to_bytes()
            != self.path.as_os_str().as_encoded_bytes()
            || self.file.metadata().map_err(|_| PATH)?.dev() != self.device
        {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn bind(&self, proof: &mut Sha256) -> Check<()> {
        let info = fstat(&self.file).map_err(|_| MARKER)?;
        evidence(proof, self.path.as_os_str().as_encoded_bytes());
        proof.update(info.st_dev.to_be_bytes());
        proof.update(info.st_ino.to_be_bytes());
        proof.update(info.st_birthtime.to_be_bytes());
        proof.update(info.st_birthtime_nsec.to_be_bytes());
        Ok(())
    }

    fn stamp(&self) -> Check<(i64, i64)> {
        let info = fstat(&self.file).map_err(|_| MARKER)?;
        Ok((info.st_ctime, info.st_ctime_nsec))
    }

    fn names(&self, limit: usize) -> Check<Vec<String>> {
        #[cfg(test)]
        observe_path(&self.path);
        // This helper must never become a way to discover endpoint names.
        if !self.path.iter().any(|v| v == ".git") {
            return Err(PATH);
        }
        let before = self.stamp()?;
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.file).map_err(|_| MARKER)? {
            let entry = entry.map_err(|_| MARKER)?;
            let name = entry.file_name().to_str().map_err(|_| PATH)?;
            if !matches!(name, "." | "..") {
                if names.len() >= limit {
                    return Err(LIMIT);
                }
                names.push(name.to_owned());
            }
        }
        if before != self.stamp()? {
            return Err(CHANGED);
        }
        names.sort_unstable();
        Ok(names)
    }

    // The only inputs are literal markers and exact child names from names().
    // Neither packed names nor symbolic targets may be passed to openat.
    fn read(&self, name: &str) -> Check<Option<String>> {
        #[cfg(test)]
        observe_path(&self.path.join(name));
        if name.contains('/') || matches!(name, "" | "." | "..") {
            return Err(PATH);
        }
        let stamp = self.stamp()?;
        let before = match statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(info) => info,
            Err(Errno::NOENT) => return Ok(None),
            Err(_) => return Err(MARKER),
        };
        if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile
            || before.st_dev as u64 != self.device
            || before.st_nlink != 1
        {
            return Err(MARKER);
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(openat(&self.file, name, flags, Mode::empty()).map_err(|_| MARKER)?);
        let info = file.metadata().map_err(|_| MARKER)?;
        if !info.is_file()
            || info.nlink() != 1
            || info.dev() != self.device
            || info.ino() != before.st_ino
            || getpath(&file).map_err(|_| CHANGED)?.to_bytes()
                != self.path.join(name).as_os_str().as_encoded_bytes()
        {
            return Err(CHANGED);
        }
        if info.len() > FILE_LIMIT {
            return Err(LIMIT);
        }
        let mut bytes = String::new();
        (&file)
            .take(FILE_LIMIT + 1)
            .read_to_string(&mut bytes)
            .map_err(|_| MARKER)?;
        let after = file.metadata().map_err(|_| CHANGED)?;
        if bytes.len() as u64 != info.len()
            || after.len() != info.len()
            || after.ctime() != info.ctime()
            || after.ctime_nsec() != info.ctime_nsec()
            || self.stamp()? != stamp
        {
            return Err(CHANGED);
        }
        Ok(Some(bytes))
    }

    fn line(&self, name: &str, proof: &mut Sha256) -> Check<String> {
        let mut value = self.read(name)?.ok_or(MARKER)?;
        evidence(proof, name.as_bytes());
        evidence(proof, value.as_bytes());
        if value.pop() != Some('\n') || value.is_empty() || value.chars().any(char::is_control) {
            return Err(MARKER);
        }
        Ok(value)
    }
}

fn local_child(parent: &File, name: &std::ffi::OsStr) -> Check<File> {
    let file = File::from(openat(parent, name, DIRECTORY, Mode::empty()).map_err(|_| PATH)?);
    if fstatfs(&file).map_err(|_| VOLUME)?.f_flags & MNT_LOCAL == 0 {
        return Err(VOLUME);
    }
    Ok(file)
}

fn oid(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && value.bytes().any(|b| b != b'0')
}

fn component(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.to_ascii_lowercase().ends_with(".lock")
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "._-+#;@".contains(c))
}

const REF_LIMIT: usize = 512;

#[derive(Default)]
struct Loose {
    values: BTreeMap<String, String>,
    directories: BTreeSet<String>,
}

// Include empty directories in the spelling check. A loose directory can
// conflict with a packed leaf even if it contributes no loose branch tips.
fn loose_refs(common: &Folder, proof: &mut Sha256) -> Check<Loose> {
    let refs = common.child("refs")?;
    let before = refs.stamp()?;
    refs.bind(proof)?;
    let mut pending = Vec::new();
    for name in refs.names(3)? {
        if !matches!(name.as_str(), "heads" | "tags" | "remotes") {
            return Err(HEAD);
        }
        pending.push((refs.child(&name)?, format!("refs/{name}"), 0));
    }
    let mut remaining = 1024;
    let mut loose = Loose::default();
    while let Some((folder, prefix, depth)) = pending.pop() {
        if depth > 16 {
            return Err(LIMIT);
        }
        let stamp = folder.stamp()?;
        folder.bind(proof)?;
        loose.directories.insert(prefix.clone());
        let names = folder.names(remaining)?;
        remaining -= names.len();
        for name in names {
            if !component(&name) {
                return Err(HEAD);
            }
            let key = format!("{prefix}/{name}");
            let info = statat(&folder.file, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|_| MARKER)?;
            if FileType::from_raw_mode(info.st_mode) == FileType::Directory {
                pending.push((folder.child(&name)?, key, depth + 1));
            } else {
                if loose.values.len() >= REF_LIMIT {
                    return Err(LIMIT);
                }
                let value = folder.line(&name, proof)?;
                if value.len() > "ref: refs/remotes/".len() + 512
                    || loose.values.insert(key, value).is_some()
                {
                    return Err(HEAD);
                }
            }
        }
        if stamp != folder.stamp()? {
            return Err(CHANGED);
        }
        folder.exact()?;
    }
    if !loose.directories.contains("refs/heads") || refs.stamp()? != before {
        return Err(HEAD);
    }
    refs.exact()?;
    Ok(loose)
}

// Bind the marker's local identity, not its contents. In particular, no
// Git path from a linked record may participate in any filesystem operation.
fn marker(slot: &Folder, name: &str, proof: &mut Sha256) -> Check<bool> {
    #[cfg(test)]
    observe_path(&slot.path.join(name));
    evidence(proof, name.as_bytes());
    let info = match statat(&slot.file, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(info) => info,
        Err(Errno::NOENT) if name == "locked" => {
            proof.update([0]);
            return Ok(false);
        }
        Err(_) => return Err(POINTER),
    };
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile
        || info.st_dev as u64 != slot.device
        || info.st_nlink != 1
        || !(0..=65_536).contains(&info.st_size)
    {
        return Err(POINTER);
    }
    proof.update([1]);
    proof.update(info.st_ino.to_be_bytes());
    proof.update(info.st_size.to_be_bytes());
    proof.update(info.st_ctime.to_be_bytes());
    proof.update(info.st_ctime_nsec.to_be_bytes());
    Ok(true)
}

fn quarantine(common: &Folder, proof: &mut Sha256) -> Check<Vec<QuarantinedSlot>> {
    let slots = common.child("worktrees")?;
    let before = slots.stamp()?;
    slots.bind(proof)?;
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for name in slots.names(99)? {
        if !name.is_ascii() || !component(&name) || !seen.insert(name.to_ascii_lowercase()) {
            return Err(POINTER);
        }
        let slot = slots.child(&name)?;
        let stamp = slot.stamp()?;
        slot.bind(proof)?;
        for key in ["HEAD", "commondir", "gitdir"] {
            marker(&slot, key, proof)?;
        }
        let locked = marker(&slot, "locked", proof)?;
        if stamp != slot.stamp()? {
            return Err(CHANGED);
        }
        slot.exact()?;
        result.push(QuarantinedSlot { name, locked });
    }
    if result.is_empty() || slots.stamp()? != before {
        return Err(POINTER);
    }
    slots.exact()?;
    Ok(result)
}

/// Metadata only. Require the same complete observation before and after
/// private object verification and again when opening a subsequent page.
pub fn inspect_primary(path: &Path) -> Check<Primary> {
    let parent = Folder::parent(path.parent().ok_or(PATH)?)?;
    // Retain the fixed nested/bare boundary checks. Never list the parent,
    // or bind the grant to the changing set of directories beside the root.
    absent(&parent.path.join(".git"), parent.device)?;
    if metadata(&parent.path.join("HEAD"), parent.device)?.is_some() {
        for marker in ["objects", "refs"] {
            absent(&parent.path.join(marker), parent.device)?;
        }
    }
    let name = path.file_name().and_then(|s| s.to_str()).ok_or(PATH)?;
    if name.eq_ignore_ascii_case(".git") {
        return Err(PATH);
    }
    let root = parent.child(name)?;
    if root.path.as_os_str() != path.as_os_str() {
        return Err(PATH);
    }
    let common = root.child(".git")?;
    let layout = Layout::inspect_mode(path, path, false)?;
    if layout.review || layout.common != common.path || layout.admin != common.path {
        return Err(CONFIG);
    }
    for marker in [
        "packed-refs.lock",
        "shallow",
        "shallow.lock",
        "HEAD.lock",
        "config.lock",
        "config.worktree.lock",
        "index.lock",
    ] {
        absent(&common.path.join(marker), common.device)?;
    }
    let config = text(&common.path.join("config"), common.device)?;
    if config.lines().any(|line| {
        line.split_once('=')
            .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("objectformat"))
    }) {
        return Err(CONFIG);
    }
    let mut proof = Sha256::new();
    proof.update(b"super-git.primary-quarantine.v3\0");
    evidence(&mut proof, layout.proof.as_bytes());
    for folder in [&parent, &root, &common] {
        folder.bind(&mut proof)?;
    }
    common.child("objects")?.bind(&mut proof)?;
    let loose = loose_refs(&common, &mut proof)?;
    let tips = packed::resolve(&common, &loose, &layout.branch, &mut proof)?;
    if common.line("HEAD", &mut proof)? != format!("ref: refs/heads/{}", layout.branch) {
        return Err(HEAD);
    }
    let packed::Tips { head, refs, tags } = tips;
    let slots = quarantine(&common, &mut proof)?;
    let member_id = read_member_generation(path, &common.path).map_err(|_| MARKER)?;
    evidence(&mut proof, member_id.as_bytes());
    if Layout::inspect_mode(path, path, false)? != layout {
        return Err(CHANGED);
    }
    parent.exact()?;
    root.exact()?;
    common.exact()?;
    Ok(Primary {
        path: path.to_owned(),
        git_dir: common.path.clone(),
        family: repository_id(&common.path),
        instance: layout.instance,
        member_id,
        name: name.to_owned(),
        branch: layout.branch,
        head,
        refs,
        tags,
        proof: format!("v3:{:x}", proof.finalize()),
        slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    const CONFIG_TEXT: &str = "[core]\nrepositoryformatversion = 0\nbare = false\n";
    const TIP: &str = "1111111111111111111111111111111111111111";
    const OTHER: &str = "2222222222222222222222222222222222222222";

    // Deliberately no object content or Git invocation. These tests exercise
    // only the evidence required before the private store may be prepared.
    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("Atlas");
        let git = root.join(".git");
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        fs::create_dir_all(git.join("objects/info")).unwrap();
        fs::write(git.join("config"), CONFIG_TEXT).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(git.join("refs/heads/main"), format!("{TIP}\n")).unwrap();
        add_slot(&root, "absent", "absent");
        (temp, root)
    }

    fn add_slot(root: &Path, slot: &str, endpoint: &str) {
        let admin = root.join(".git/worktrees").join(slot);
        fs::create_dir_all(&admin).unwrap();
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        let pointer = format!("{}/{endpoint}/.git\n", root.parent().unwrap().display());
        fs::write(admin.join("gitdir"), pointer).unwrap();
        fs::write(admin.join("HEAD"), format!("{OTHER}\n")).unwrap();
    }

    #[test]
    fn loose_overrides_select_only_main_and_preserve_both_integrity_inputs() {
        let (_temp, path) = fixture();
        let git = path.join(".git");
        let remote = git.join("refs/remotes/origin");
        fs::create_dir_all(&remote).unwrap();
        fs::create_dir(git.join("refs/tags")).unwrap();
        fs::write(remote.join("HEAD"), "ref: refs/remotes/origin/main\n").unwrap();
        fs::write(git.join("refs/tags/v1"), format!("{TIP}\n")).unwrap();
        let tag = "3333333333333333333333333333333333333333";
        let old = "4444444444444444444444444444444444444444";
        let packed = format!(
            "# pack-refs with: peeled fully-peeled sorted \n\
             {OTHER} refs/heads/main\n\
             {old} refs/remotes/origin/main\n\
             {tag} refs/tags/v1\n^{OTHER}\n\
             {TIP} refs/tags/v2\n"
        );
        fs::write(git.join("packed-refs"), &packed).unwrap();
        let first = inspect_primary(&path).unwrap();
        assert!(first.proof.starts_with("v3:"));
        assert_eq!(first.head, TIP);
        assert_eq!(first.refs, [TIP, OTHER, old]);
        assert_eq!(
            first.tags,
            [
                TagTip {
                    oid: TIP.into(),
                    packed: false,
                    peeled: None
                },
                TagTip {
                    oid: TIP.into(),
                    packed: true,
                    peeled: None
                },
                TagTip {
                    oid: tag.into(),
                    packed: true,
                    peeled: Some(OTHER.into())
                },
            ]
        );
        fs::write(remote.join("main"), format!("{TIP}\n")).unwrap();
        let shadowed = inspect_primary(&path).unwrap();
        assert_eq!(first.refs, shadowed.refs);
        assert_ne!(first.proof, shadowed.proof);
        fs::write(git.join("packed-refs"), packed.replace(old, OTHER)).unwrap();
        let rotated = inspect_primary(&path).unwrap();
        assert_eq!(rotated.head, TIP);
        assert_eq!(rotated.refs, [TIP, OTHER]);
        assert_ne!(shadowed.proof, rotated.proof);
        fs::remove_file(git.join("refs/heads/main")).unwrap();
        assert_eq!(inspect_primary(&path).unwrap().head, OTHER);
        fs::write(git.join("refs/heads/main"), "broken\n").unwrap();
        assert!(inspect_primary(&path).is_err());
    }

    #[test]
    fn only_a_loose_same_remote_head_can_name_an_existing_direct_tracking_ref() {
        let (_temp, path) = fixture();
        let refs = path.join(".git/refs");
        let remote = refs.join("remotes/origin");
        fs::create_dir_all(remote.join("topic")).unwrap();
        fs::create_dir(refs.join("remotes/other")).unwrap();
        fs::write(refs.join("remotes/other/main"), format!("{TIP}\n")).unwrap();
        fs::write(remote.join("topic/main"), format!("{OTHER}\n")).unwrap();
        let alias = remote.join("HEAD");
        for target in [
            TIP,
            "ref: refs/heads/main",
            "ref: refs/remotes/other/main",
            "ref: refs/remotes/origin/HEAD",
            "ref: refs/remotes/origin/topic",
            "ref: refs/remotes/origin/Topic/main",
            "ref: refs/remotes/origin/absent",
            "ref: refs/remotes/origin/../other/main",
            "ref: refs/remotes/origin/topic/main\nextra",
        ] {
            fs::write(&alias, format!("{target}\n")).unwrap();
            assert!(inspect_primary(&path).is_err(), "{target}");
        }
        let value = "ref: refs/remotes/origin/topic/main\n";
        fs::write(&alias, value).unwrap();
        assert_eq!(inspect_primary(&path).unwrap().refs, [TIP, OTHER]);
        fs::write(remote.join("indirect"), value).unwrap();
        assert!(inspect_primary(&path).is_err());
    }

    #[test]
    fn loose_tags_and_remotes_cannot_redirect_or_cross_file_boundaries() {
        let (_temp, path) = fixture();
        let refs = path.join(".git/refs");
        fs::create_dir_all(refs.join("tags")).unwrap();
        let target = refs.join("heads/main");
        let tag = refs.join("tags/v1");
        symlink(&target, &tag).unwrap();
        assert!(inspect_primary(&path).is_err());
        fs::remove_file(&tag).unwrap();
        fs::write(&tag, "ref: refs/heads/main\n").unwrap();
        assert!(inspect_primary(&path).is_err());
        fs::remove_file(&tag).unwrap();
        let other = path.join("unrelated");
        fs::write(&other, format!("{TIP}\n")).unwrap();
        fs::hard_link(&other, &tag).unwrap();
        assert!(inspect_primary(&path).is_err());
        fs::remove_file(&tag).unwrap();
        symlink(refs.join("heads"), refs.join("remotes")).unwrap();
        assert!(inspect_primary(&path).is_err());
    }

    #[test]
    fn quarantined_slots_do_not_supply_tips_or_endpoint_labels() {
        let (_temp, path) = fixture();
        add_slot(&path, "first", "Zebra");
        fs::write(path.join(".git/refs/heads/topic"), format!("{OTHER}\n")).unwrap();
        fs::write(
            path.join(".git/worktrees/first/HEAD"),
            "ref: refs/heads/topic\n",
        )
        .unwrap();
        let first = inspect_primary(&path).unwrap();
        assert_eq!(
            first
                .slots
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["absent", "first"]
        );
        assert!(first.slots.iter().all(|slot| !slot.locked));
        assert_eq!(first.refs, [TIP, OTHER]);
        assert_eq!(first.branch, "main");
        assert_eq!(first.head, TIP);
        assert_eq!(
            first.member_id,
            read_member_generation(&path, &path.join(".git")).unwrap()
        );
        assert_eq!(first, inspect_primary(&path).unwrap());
        fs::write(path.join(".git/worktrees/first/HEAD"), format!("{OTHER}\n")).unwrap();
        let changed = inspect_primary(&path).unwrap();
        assert_eq!(changed.refs, first.refs);
        assert_ne!(changed.proof, first.proof);
        fs::write(
            path.join(".git/config"),
            format!("{CONFIG_TEXT}[push]\nautoSetupRemote = true\n"),
        )
        .unwrap();
        assert_ne!(inspect_primary(&path).unwrap().proof, changed.proof);
    }

    #[test]
    fn parent_is_never_enumerated_and_restored_endpoints_do_not_inherit_grants() {
        let (_temp, path) = fixture();
        let parent = path.parent().unwrap();
        let original = inspect_primary(&path).unwrap();
        assert_eq!(Folder::parent(parent).unwrap().names(4096), Err(PATH));
        fs::create_dir(parent.join("βeta")).unwrap();
        symlink(parent.join("not-present"), parent.join("unrelated")).unwrap();
        let endpoint = parent.join("absent");
        fs::create_dir(&endpoint).unwrap();
        fs::write(endpoint.join(".git"), b"not a grant").unwrap();
        assert_eq!(inspect_primary(&path).unwrap(), original);
        fs::rename(&endpoint, parent.join("moved")).unwrap();
        symlink(parent.join("moved"), &endpoint).unwrap();
        assert_eq!(inspect_primary(&path).unwrap(), original);
        fs::create_dir(parent.join(".git")).unwrap();
        assert!(inspect_primary(&path).is_err());
    }

    #[test]
    fn malformed_destinations_are_opaque_and_lock_drift_rotates_the_proof() {
        let (_temp, path) = fixture();
        let slot = path.join(".git/worktrees/absent");
        let before = inspect_primary(&path).unwrap();
        for value in [
            "../outside/.git",
            "outside\0other",
            "nested//.git",
            "invalid\nsecret\n",
            &"x".repeat(1024),
        ] {
            fs::write(slot.join("gitdir"), value).unwrap();
            let checked = inspect_primary(&path).unwrap();
            assert_eq!(checked.slots, before.slots);
            assert!(!serde_json::to_string(&checked).unwrap().contains("secret"));
        }
        fs::write(slot.join("HEAD"), b"not a commit\n").unwrap();
        fs::write(slot.join("commondir"), b"do not follow").unwrap();
        let unverified = inspect_primary(&path).unwrap();
        assert_eq!(unverified.refs, [TIP]);
        fs::write(slot.join("locked"), b"private reason").unwrap();
        let locked = inspect_primary(&path).unwrap();
        assert!(locked.slots[0].locked);
        assert_ne!(unverified.proof, locked.proof);
        assert!(!serde_json::to_string(&locked)
            .unwrap()
            .contains("private reason"));
        fs::remove_file(slot.join("locked")).unwrap();
        assert!(!inspect_primary(&path).unwrap().slots[0].locked);
    }

    #[test]
    fn unsafe_settings_or_broken_shared_records_never_downgrade_to_warnings() {
        for (name, bytes) in [
            ("HEAD", "ref: refs/heads/elsewhere\n"),
            ("refs/heads/main", "ref: refs/heads/main\n"),
            ("refs/heads/second", "invalid\n"),
            ("packed-refs", ""),
            ("shallow", ""),
            ("objects/info/alternates", "other\n"),
            ("commondir", "../..\n"),
            ("packed-refs.lock", "busy"),
        ] {
            let (_temp, path) = fixture();
            fs::write(path.join(".git").join(name), bytes).unwrap();
            assert!(inspect_primary(&path).is_err(), "{name}");
        }
        let (_temp, path) = fixture();
        for extra in [
            "[include]\npath = elsewhere\n",
            "[project]\nlabel = example\n",
            "[core]\nhooksPath = external\n",
            "[extensions]\nobjectFormat = sha256\n",
        ] {
            fs::write(path.join(".git/config"), format!("{CONFIG_TEXT}{extra}")).unwrap();
            assert!(inspect_primary(&path).is_err());
        }
    }

    #[test]
    fn refuse_redirected_shared_ref_slot_lock_and_oversize_inventory() {
        let (_temp, path) = fixture();
        symlink("main", path.join(".git/refs/heads/alias")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let (_temp, path) = fixture();
        symlink("absent", path.join(".git/worktrees/other")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let (_temp, path) = fixture();
        let common = Folder::parent(path.parent().unwrap())
            .unwrap()
            .child("Atlas")
            .unwrap()
            .child(".git")
            .unwrap();
        assert_eq!(common.names(0), Err(LIMIT));
        let slot = path.join(".git/worktrees/absent");
        symlink("gitdir", slot.join("locked")).unwrap();
        assert!(inspect_primary(&path).is_err());
    }
}
