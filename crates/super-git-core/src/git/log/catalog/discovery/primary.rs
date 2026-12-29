//! A missing sibling can be reported without opening its named endpoint.
//! This observation never authorizes a family read, even for the primary.
use super::{
    absent, evidence, metadata, repository_id, text, Check, Layout, CHANGED, CONFIG, HEAD, LIMIT,
    MARKER, PATH, POINTER, VOLUME,
};
use crate::git::log::read_member_generation;
use rustix::fs::{fstat, fstatfs, getpath, open, openat, Dir, Mode, OFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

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
    pub proof: String,
    pub warnings: Vec<String>,
}

struct Folder {
    path: PathBuf,
    file: File,
    device: u64,
}

impl Folder {
    fn parent(path: &Path) -> Check<Self> {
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

    fn line(&self, name: &str, proof: &mut Sha256) -> Check<String> {
        let mut value = text(&self.path.join(name), self.device)?;
        if value.pop() != Some('\n') || value.is_empty() || value.chars().any(char::is_control) {
            return Err(MARKER);
        }
        evidence(proof, name.as_bytes());
        evidence(proof, value.as_bytes());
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

// Only loose local branches are understood here. A valid-looking selected
// tip must not make a broken or redirected second branch disappear.
fn heads(common: &Folder, proof: &mut Sha256) -> Check<BTreeMap<String, String>> {
    let refs = common.child("refs")?;
    refs.bind(proof)?;
    for name in refs.names(3)? {
        match name.as_str() {
            "heads" => {}
            "tags" | "remotes" => {
                refs.child(&name)?.names(0)?;
            }
            _ => return Err(HEAD),
        }
    }
    let mut pending = vec![(refs.child("heads")?, String::new(), 0)];
    let mut remaining = 1024;
    let mut tips = BTreeMap::new();
    while let Some((folder, prefix, depth)) = pending.pop() {
        if depth > 16 {
            return Err(LIMIT);
        }
        folder.bind(proof)?;
        let names = folder.names(remaining)?;
        remaining -= names.len();
        for name in names {
            if !component(&name) {
                return Err(HEAD);
            }
            let key = format!("{prefix}{name}");
            if metadata(&folder.path.join(&name), folder.device)?
                .ok_or(HEAD)?
                .is_dir()
            {
                pending.push((folder.child(&name)?, format!("{key}/"), depth + 1));
            } else {
                let tip = folder.line(&name, proof)?;
                if !oid(&tip) || tips.len() == 512 {
                    return Err(HEAD);
                }
                tips.insert(key, tip);
            }
        }
    }
    Ok(tips)
}

// Enumerate only names from the explicit parent. No metadata lookup, realpath,
// existence check or open may ever take a path from a slot's gitdir file.
fn neighbors(parent: &Folder) -> Check<BTreeSet<String>> {
    let mut seen = BTreeSet::new();
    for name in parent.names(4096)? {
        // An ASCII endpoint can have a Unicode case alias on macOS. Hangul
        // letters cannot fold to an ASCII name; refuse other ambiguous sets.
        if !name
            .chars()
            .all(|c| matches!(c, ' '..='~' | '\u{1100}'..='\u{11ff}' | '가'..='힣'))
        {
            return Err(PATH);
        }
        let folded = name.to_ascii_lowercase();
        if folded == ".git" || !seen.insert(folded) {
            return Err(PATH);
        }
    }
    if seen.contains("head") && (seen.contains("refs") || seen.contains("objects")) {
        return Err(PATH);
    }
    Ok(seen)
}

fn slot_files(slot: &Folder) -> Check<()> {
    for name in slot.names(8)? {
        match name.as_str() {
            "HEAD" | "gitdir" | "commondir" => {}
            "index" | "ORIG_HEAD" => regular(slot, &name)?,
            "refs" => {
                slot.child(&name)?.names(0)?;
            }
            "logs" => {
                let logs = slot.child("logs")?;
                for file in logs.names(1)? {
                    if file != "HEAD" {
                        return Err(POINTER);
                    }
                    regular(&logs, "HEAD")?;
                }
            }
            _ => return Err(POINTER),
        }
    }
    Ok(())
}

fn regular(folder: &Folder, name: &str) -> Check<()> {
    metadata(&folder.path.join(name), folder.device)?
        .filter(|info| info.is_file() && info.nlink() == 1)
        .ok_or(MARKER)?;
    Ok(())
}

fn missing_slots(
    parent: &Folder,
    common: &Folder,
    tips: &BTreeMap<String, String>,
    refs: &mut BTreeSet<String>,
    proof: &mut Sha256,
) -> Check<Vec<String>> {
    let slots = common.child("worktrees")?;
    slots.bind(proof)?;
    let mut occupied = neighbors(parent)?;
    let prefix = format!("{}/", parent.path.to_str().ok_or(PATH)?);
    let mut warnings = Vec::new();
    for name in slots.names(99)? {
        if !name.is_ascii() || !component(&name) {
            return Err(POINTER);
        }
        let slot = slots.child(&name)?;
        slot.bind(proof)?;
        slot_files(&slot)?;
        if slot.line("commondir", proof)? != "../.." {
            return Err(POINTER);
        }
        let pointer = slot.line("gitdir", proof)?;
        let endpoint = pointer
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix("/.git"))
            .ok_or(POINTER)?;
        if pointer.len() >= 1024
            || endpoint.len() > 255
            || !endpoint.is_ascii()
            || !component(endpoint)
            || !occupied.insert(endpoint.to_ascii_lowercase())
        {
            return Err(POINTER);
        }
        let head = slot.line("HEAD", proof)?;
        if oid(&head) {
            refs.insert(head);
        } else if !head
            .strip_prefix("ref: refs/heads/")
            .is_some_and(|key| tips.contains_key(key))
        {
            return Err(HEAD);
        }
        warnings.push(endpoint.to_owned());
    }
    if warnings.is_empty() || refs.len() > 512 {
        return Err(POINTER);
    }
    warnings.sort_unstable();
    Ok(warnings)
}

/// Metadata only. Require the same complete observation before and after
/// private object verification and again when opening a subsequent page.
pub fn inspect_primary(path: &Path) -> Check<Primary> {
    let parent = Folder::parent(path.parent().ok_or(PATH)?)?;
    // While reading the slots an endpoint might reappear. Detect parent
    // edits within this observation without pinning unrelated names forever.
    let parent_stamp = parent.stamp()?;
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
        "packed-refs",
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
    proof.update(b"super-git.primary-only.v1\0");
    evidence(&mut proof, layout.proof.as_bytes());
    for folder in [&parent, &root, &common] {
        folder.bind(&mut proof)?;
    }
    common.child("objects")?.bind(&mut proof)?;
    let tips = heads(&common, &mut proof)?;
    if common.line("HEAD", &mut proof)? != format!("ref: refs/heads/{}", layout.branch) {
        return Err(HEAD);
    }
    let head = tips.get(&layout.branch).ok_or(HEAD)?.clone();
    let mut refs = tips.values().cloned().collect();
    let warnings = missing_slots(&parent, &common, &tips, &mut refs, &mut proof)?;
    let member_id = read_member_generation(path, &common.path).map_err(|_| MARKER)?;
    evidence(&mut proof, member_id.as_bytes());
    if Layout::inspect_mode(path, path, false)? != layout || parent.stamp()? != parent_stamp {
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
        refs: refs.into_iter().collect(),
        proof: format!("v1:{:x}", proof.finalize()),
        warnings,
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
    fn missing_slots_are_names_only_and_all_tips_must_reach_the_object_check() {
        let (_temp, path) = fixture();
        add_slot(&path, "first", "Zebra");
        fs::write(path.join(".git/refs/heads/topic"), format!("{OTHER}\n")).unwrap();
        fs::write(
            path.join(".git/worktrees/first/HEAD"),
            "ref: refs/heads/topic\n",
        )
        .unwrap();
        let first = inspect_primary(&path).unwrap();
        assert_eq!(first.warnings, ["Zebra", "absent"]);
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
    fn existing_case_alias_broken_symlink_and_duplicate_pointers_are_not_missing() {
        let (_temp, path) = fixture();
        let parent = path.parent().unwrap();
        symlink(parent.join("not-present"), parent.join("ABSENT")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let (_temp, path) = fixture();
        fs::create_dir(path.parent().unwrap().join("absent")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let (_temp, path) = fixture();
        add_slot(&path, "other", "ABSENT");
        assert!(inspect_primary(&path).is_err());
    }

    #[test]
    fn refuse_ambiguous_unicode_parent_nested_and_nonliteral_destination() {
        let (_temp, path) = fixture();
        let parent = path.parent().unwrap();
        fs::create_dir(parent.join("한글 폴더")).unwrap();
        assert!(inspect_primary(&path).is_ok());
        fs::create_dir(parent.join("βeta")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let (_temp, path) = fixture();
        let pointer = path.join(".git/worktrees/absent/gitdir");
        for value in [
            "../outside/.git",
            "/outside/.git",
            "absent/.git",
            "absent//.git",
            "absent/.git\n",
        ] {
            fs::write(&pointer, format!("{value}\n")).unwrap();
            assert!(inspect_primary(&path).is_err());
        }
        for length in [256, 1024] {
            fs::write(
                &pointer,
                format!(
                    "{}/{}/.git\n",
                    path.parent().unwrap().display(),
                    "a".repeat(length)
                ),
            )
            .unwrap();
            assert!(inspect_primary(&path).is_err());
        }
        for value in [
            "../outside",
            "./absent",
            "nested/absent",
            "absent/.",
            "Atlas",
        ] {
            fs::write(
                &pointer,
                format!("{}/{value}/.git\n", path.parent().unwrap().display()),
            )
            .unwrap();
            assert!(inspect_primary(&path).is_err());
        }
        let (_temp, path) = fixture();
        fs::create_dir(path.parent().unwrap().join(".git")).unwrap();
        assert!(inspect_primary(&path).is_err());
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
            ("worktrees/absent/HEAD", "ref: refs/heads/missing\n"),
            ("worktrees/absent/commondir", "other\n"),
            ("worktrees/absent/locked", "do not use"),
            ("worktrees/absent/config", ""),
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
    fn refuse_redirected_secondary_ref_and_slot_or_over_budget_parent() {
        let (_temp, path) = fixture();
        symlink("main", path.join(".git/refs/heads/alias")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let (_temp, path) = fixture();
        symlink("absent", path.join(".git/worktrees/other")).unwrap();
        assert!(inspect_primary(&path).is_err());
        let parent = Folder::parent(path.parent().unwrap()).unwrap();
        assert_eq!(parent.names(0), Err(LIMIT));
    }
}
