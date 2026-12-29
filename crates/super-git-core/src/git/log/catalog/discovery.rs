//! Verify one existing checkout. Discovery never walks sibling pointers,
//! including those Git itself would consult for a full worktree list.
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io::{ErrorKind, Read};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::path::Component;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::{Command, Stdio};

use super::Catalog;
use super::{full_id, repository_instance, Entry};
use sha2::{Digest, Sha256};

#[cfg(unix)]
mod family;
#[cfg(all(target_os = "macos", feature = "primary-logs"))]
mod primary;
mod registration;
mod settings;
#[cfg(windows)]
mod windows;
use crate::config::store::repository_id;
#[cfg(unix)]
use crate::git::command::trace::TraceCommand;
#[cfg(unix)]
use crate::git::space_fetch::git_program;
#[cfg(unix)]
pub use family::{inspect_family, FamilyQuery, FamilyResult};
#[cfg(all(test, target_os = "macos", feature = "primary-logs"))]
pub(crate) use primary::audit_paths;
#[cfg(all(
    target_os = "macos",
    feature = "primary-logs",
    any(test, feature = "partial-practice")
))]
pub(crate) use primary::{inspect_partial, Partial};
#[cfg(all(target_os = "macos", feature = "primary-logs"))]
pub use primary::{inspect_primary, Primary, QuarantinedSlot, TagTip};
pub use registration::register;
#[cfg(windows)]
pub use windows::{
    scan_direct_candidates, standalone_assess, standalone_scan, with_direct_candidate,
    DirectCandidate, FinderBatch, StandaloneBatch, StandaloneCursor,
};

type Check<T> = Result<T, &'static str>;
#[cfg(unix)]
type Metadata = fs::Metadata;
#[cfg(windows)]
use windows::{checkout_path, non_link_metadata, resolve, text, Metadata};

#[cfg(windows)]
pub(super) fn windows_preflight(path: &Path) -> Check<(PathBuf, PathBuf, String)> {
    let root = registration::direct_root(path)?;
    let layout = Layout::inspect(&root, path)?;
    if layout.review {
        return Err(REVIEW);
    }
    windows::verify_family_records(&layout.common)?;
    Ok((layout.common, layout.admin, layout.proof))
}

const PATH: &str = "Choose an exact checkout inside the discovery root.";
const VOLUME: &str = "Discovery cannot cross a volume boundary. Choose the checkout directly.";
const LINK: &str = "Symbolic links are not followed during discovery.";
const NESTED: &str = "Nested checkouts are skipped. Choose the checkout directly.";
const BARE: &str = "Bare repositories and Git administrative folders are skipped.";
const OUTSIDE: &str =
    "Linked worktree metadata is outside the discovery root. Select a parent containing both worktrees.";
const POINTER: &str =
    "Invalid linked gitfile. Check its pointer and the original worktree location.";
const MISSING_ADMIN: &str = "Linked worktree metadata is missing. Reconnect the original folder or check its gitfile in Git.";
const REVIEW: &str = "Unknown local metadata settings. Review this checkout before registering it.";
const MISMATCH: &str =
    "Linked worktree gitfile and return path disagree. Check the exact folder spelling and Git metadata.";
#[cfg(unix)]
const SUBMODULE: &str = "Submodules are skipped during discovery.";
const MARKER: &str = "Missing or invalid Git metadata. Choose a working checkout.";
const CONFIG: &str =
    "Unsupported or invalid Git settings. Check the local configuration in a trusted tool.";
const PRIVATE_CONFIG: &str =
    "Unsupported per-worktree Git settings. Discovery accepts only local user names and email addresses.";
const INCLUDE: &str =
    "Git settings include another file. Check the configuration in a trusted tool.";
const EXEC: &str =
    "Git settings can run hooks, helpers or external commands. Check the configuration in a trusted tool.";
const CHANGED: &str = "The checkout or Git settings changed. Restart Search and review again.";
const HEAD: &str = "Cannot verify this checkout's HEAD.";
const GIT: &str = "Git could not verify this exact checkout. Choose the checkout directly.";
const LIMIT: &str =
    "Git metadata exceeds the 64 KiB discovery limit. Choose the checkout directly.";
const FILE_LIMIT: u64 = 64 * 1024;

#[derive(PartialEq, Eq)]
pub(super) struct Layout {
    common: PathBuf,
    admin: PathBuf,
    instance: String,
    branch: String,
    proof: String,
    review: bool,
}

#[cfg(any(unix, windows))]
#[derive(Debug, serde::Serialize)]
pub struct Assessment {
    #[serde(flatten)]
    pub catalog: Catalog,
    pub proof: String,
    pub needs_review: bool,
}

#[cfg(unix)]
pub fn discover(root: &Path, path: &Path) -> Check<Catalog> {
    let result = assess(root, path, None)?;
    if result.needs_review {
        return Err(REVIEW);
    }
    Ok(result.catalog)
}

#[cfg(unix)]
pub fn assess(root: &Path, path: &Path, approval: Option<&str>) -> Check<Assessment> {
    assess_with(root, path, approval, Layout::verify_git)
}

#[cfg(unix)]
fn assess_with(
    root: &Path,
    path: &Path,
    approval: Option<&str>,
    verify: impl FnOnce(&Layout, &Path) -> Check<()>,
) -> Check<Assessment> {
    let layout = Layout::inspect(root, path)?;
    if approval.is_some_and(|token| token != layout.proof) {
        return Err(CHANGED);
    }
    // An unreviewed directory can supply arbitrary settings. It receives
    // no Git process, no registered identity and no selectable siblings.
    let needs_review = layout.review && approval.is_none();
    let mut catalog = Catalog {
        selected: path.to_owned(),
        entries: vec![],
    };
    if !needs_review {
        verify(&layout, path)?;
        if Layout::inspect(root, path)? != layout {
            return Err(CHANGED);
        }
        catalog.entries.push(layout.entry(path)?);
    }
    Ok(Assessment {
        catalog,
        proof: layout.proof,
        needs_review,
    })
}

// Bind a decision to exact paths, filesystem identities and configuration
// bytes. Never return even part of a remote URL or a config value.
fn evidence(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

impl Layout {
    fn entry(&self, path: &Path) -> Check<Entry> {
        let name = self
            .common
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .ok_or(PATH)?;
        Ok(Entry {
            member_id: crate::git::log::read_member_generation(path, &self.admin)
                .map_err(|_| MARKER)?,
            path: path.to_owned(),
            main: self.admin == self.common,
            family: repository_id(&self.common),
            instance: self.instance.clone(),
            git_dir: self.admin.clone(),
            name: name.to_owned(),
            branch: self.branch.clone(),
            available: true,
        })
    }

    fn inspect(root: &Path, path: &Path) -> Check<Self> {
        Self::inspect_mode(root, path, true)
    }

    fn inspect_mode(root: &Path, path: &Path, allow_linked: bool) -> Check<Self> {
        let device = checkout_path(root, path)?;
        let meta = |path: &Path, device| metadata_mode(path, device, allow_linked);
        let contents = |path: &Path, device| text_mode(path, device, allow_linked);
        let missing = |path: &Path, device| absent_mode(path, device, allow_linked);
        let marker = path.join(".git");
        let (common, admin) = match meta(&marker, device)? {
            Some(info) if info.is_dir() => (marker.clone(), marker.clone()),
            Some(info) if info.is_file() && allow_linked => linked(root, &marker, device)?,
            _ => return Err(MARKER),
        };
        // These paths can redirect Git even when .git itself is an ordinary directory.
        for name in ["commondir", "gitdir", "reftable"] {
            missing(&common.join(name), device)?;
        }
        for name in ["objects", "refs"] {
            meta(&common.join(name), device)?
                .filter(|info| info.is_dir())
                .ok_or(MARKER)?;
        }
        for name in ["objects/info", "objects/pack", "refs/heads", "info"] {
            if meta(&common.join(name), device)?.is_some_and(|info| !info.is_dir()) {
                return Err(MARKER);
            }
        }
        for name in [
            "objects/info/alternates",
            "objects/info/http-alternates",
            "info/grafts",
        ] {
            missing(&common.join(name), device)?;
        }
        for name in ["index", "packed-refs", "shallow"] {
            if meta(&common.join(name), device)?
                .is_some_and(|info| !info.is_file() || info.nlink() != 1)
            {
                return Err(MARKER);
            }
        }
        if common != admin {
            missing(&admin.join("config"), device)?;
            if meta(&admin.join("index"), device)?
                .is_some_and(|info| !info.is_file() || info.nlink() != 1)
            {
                return Err(MARKER);
            }
            meta(&common.join("HEAD"), device)?
                .filter(|info| info.is_file())
                .ok_or(MARKER)?;
        }
        let config = contents(&common.join("config"), device)?;
        let policy = settings::classify(&config, false)?;
        let mut digest = Sha256::new();
        digest.update(b"super-git.catalog.v1");
        for dir in [root, path, &common, &admin] {
            evidence(&mut digest, dir.as_os_str().as_encoded_bytes());
            evidence(
                &mut digest,
                repository_instance(dir).map_err(|_| MARKER)?.as_bytes(),
            );
        }
        evidence(&mut digest, config.as_bytes());
        for dir in [&common, &admin] {
            let private = check_local_config_mode(dir, policy.separate, device, allow_linked)?;
            digest.update([u8::from(private.is_some())]);
            evidence(&mut digest, private.unwrap_or_default().as_bytes());
            if common == admin {
                break;
            }
        }
        if common != admin {
            for file in [marker, admin.join("commondir"), admin.join("gitdir")] {
                evidence(&mut digest, contents(&file, device)?.as_bytes());
            }
        }
        let branch = branch_mode(&admin, &common, device, allow_linked)?;
        evidence(
            &mut digest,
            contents(&admin.join("HEAD"), device)?.as_bytes(),
        );
        let instance = repository_instance(&common).map_err(|_| MARKER)?;
        Ok(Self {
            common,
            admin,
            instance,
            branch,
            review: policy.review,
            proof: format!("v1:{:x}", digest.finalize()),
        })
    }

    #[cfg(unix)]
    fn verify_git(&self, path: &Path) -> Check<()> {
        // Only the three path queries used by the direct reader are relevant.
        // Never invoke worktree list here: it may probe unrelated checkout paths.
        let reply = isolated_git(path)?
            .args([
                "--no-lazy-fetch",
                "rev-parse",
                "--show-toplevel",
                "--path-format=absolute",
                "--git-common-dir",
                "--absolute-git-dir",
            ])
            .stdin(Stdio::null())
            .measured_output()
            .map_err(|_| GIT)?;
        let expected = format!(
            "{}\n{}\n{}\n",
            path.display(),
            self.common.display(),
            self.admin.display()
        );
        if !reply.status.success()
            || !reply.stderr.is_empty()
            || reply.stdout != expected.as_bytes()
        {
            return Err(GIT);
        }
        Ok(())
    }
}

#[cfg(unix)]
fn isolated_git(path: &Path) -> Check<Command> {
    let mut command = Command::new(git_program());
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/dev/null")
        .env("XDG_CONFIG_HOME", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_CEILING_DIRECTORIES", path.parent().ok_or(PATH)?)
        .args(crate::git::command::INDEX_OVERRIDES)
        .arg("-C")
        .arg(path);
    Ok(command)
}

#[cfg(unix)]
fn non_link_metadata(path: &Path) -> Check<Option<fs::Metadata>> {
    #[cfg(all(test, target_os = "macos", feature = "primary-logs"))]
    primary::observe_path(path);
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_symlink() => Err(LINK),
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(MARKER),
    }
}

// A mount can look like an ordinary directory inside the selected root.
// Use the same device as the walker, including for metadata Git would read.
fn metadata(path: &Path, device: u64) -> Check<Option<Metadata>> {
    match non_link_metadata(path)? {
        Some(info) if info.dev() != device => Err(VOLUME),
        info => Ok(info),
    }
}

fn metadata_mode(path: &Path, device: u64, allow_linked: bool) -> Check<Option<Metadata>> {
    #[cfg(windows)]
    if !allow_linked {
        return windows::strict_metadata(path, device);
    }
    let _ = allow_linked;
    metadata(path, device)
}
fn text_mode(path: &Path, device: u64, allow_linked: bool) -> Check<String> {
    #[cfg(windows)]
    if !allow_linked {
        return windows::strict_text(path, device);
    }
    let _ = allow_linked;
    text(path, device)
}
#[cfg(unix)]
fn absent(path: &Path, device: u64) -> Check<()> {
    absent_mode(path, device, true)
}
fn absent_mode(path: &Path, device: u64, allow_linked: bool) -> Check<()> {
    if metadata_mode(path, device, allow_linked)?.is_some() {
        Err(MARKER)
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn checkout_path(root: &Path, path: &Path) -> Check<u64> {
    // Path equality normally folds repeated separators and "." components.
    // The walker's candidate is literal. Do not silently rewrite its spelling.
    if !root.is_absolute()
        || root.parent().is_none()
        || !path.starts_with(root)
        || path.components().any(|p| p == Component::ParentDir)
        || root.components().collect::<PathBuf>().as_os_str() != root.as_os_str()
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        || path
            .to_str()
            .is_none_or(|s| s.contains(['\r', '\n', '\0', ':']))
    {
        return Err(PATH);
    }
    if path.iter().any(|name| name.eq_ignore_ascii_case(".git")) {
        return Err(BARE);
    }
    let mut current = PathBuf::from("/");
    let mut root_device = None;
    for name in path.iter().skip(1) {
        current.push(name);
        // Ancestors of the explicitly chosen directory may be on another
        // volume. Reject symlinks there before taking the root's identity.
        let info = non_link_metadata(&current)?
            .filter(|info| info.is_dir())
            .ok_or(PATH)?;
        if !current.starts_with(root) {
            continue;
        }
        let device = *root_device.get_or_insert(info.dev());
        if info.dev() != device {
            return Err(VOLUME);
        }
        if current != path && metadata(&current.join(".git"), device)?.is_some() {
            return Err(NESTED);
        }
        if metadata(&current.join("HEAD"), device)?.is_some() {
            for marker in ["objects", "refs", "packed-refs", "commondir"] {
                if metadata(&current.join(marker), device)?.is_some() {
                    return Err(BARE);
                }
            }
        }
    }
    root_device.ok_or(PATH)
}

#[cfg(unix)]
fn text(path: &Path, device: u64) -> Check<String> {
    let before = metadata(path, device)?.ok_or(MARKER)?;
    if !before.is_file() || before.nlink() != 1 {
        return Err(MARKER);
    }
    if before.len() > FILE_LIMIT {
        return Err(LIMIT);
    }
    use rustix::fs::OFlags;
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::File::options()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .map_err(|_| MARKER)?;
    let opened = file.metadata().map_err(|_| MARKER)?;
    if before.dev() != opened.dev()
        || before.ino() != opened.ino()
        || opened.nlink() != 1
        || !opened.is_file()
    {
        return Err(CHANGED);
    }
    let mut contents = String::new();
    file.take(FILE_LIMIT + 1)
        .read_to_string(&mut contents)
        .map_err(|_| MARKER)?;
    if contents.len() as u64 != before.len() || contents.contains('\0') {
        return Err(MARKER);
    }
    Ok(contents)
}

// Follow only the three reciprocal files of a standard linked checkout.
// Check each component before processing ".." so a link cannot be hidden
// by a later parent component. Never canonicalize an unchecked target.
#[cfg(unix)]
fn resolve(root: &Path, file: &Path, prefix: &str, device: u64) -> Check<PathBuf> {
    let raw = text(file, device)?;
    let value = raw
        .strip_prefix(prefix)
        .ok_or(POINTER)?
        .trim_end_matches(['\r', '\n']);
    if value.is_empty() || value.contains(['\r', '\n']) {
        return Err(POINTER);
    }
    let pointer = Path::new(value);
    let (mut target, tail) = if pointer.is_absolute() {
        (
            root.to_owned(),
            pointer.strip_prefix(root).map_err(|_| OUTSIDE)?,
        )
    } else {
        (file.parent().ok_or(POINTER)?.to_owned(), pointer)
    };
    for part in tail.components() {
        match part {
            Component::Normal(name) => {
                target.push(name);
                if target.ends_with(".git/modules") {
                    return Err(SUBMODULE);
                }
                metadata(&target, device)?.ok_or(MISSING_ADMIN)?;
            }
            Component::CurDir => {}
            Component::ParentDir if target != root => {
                target.pop();
                metadata(&target, device)?.ok_or(MISSING_ADMIN)?;
            }
            _ => return Err(OUTSIDE),
        }
    }
    Ok(target)
}

fn linked(root: &Path, marker: &Path, device: u64) -> Check<(PathBuf, PathBuf)> {
    let admin = resolve(root, marker, "gitdir: ", device)?;
    let siblings = admin.parent().ok_or(POINTER)?;
    let common = siblings.parent().ok_or(POINTER)?;
    if !siblings.ends_with("worktrees") || !common.ends_with(".git") || !common.starts_with(root) {
        return Err(POINTER);
    }
    if checkout_path(root, common.parent().ok_or(POINTER)?)? != device {
        return Err(VOLUME);
    }
    metadata(&admin, device)?
        .filter(|info| info.is_dir())
        .ok_or(POINTER)?;
    for key in ["HEAD", "commondir", "gitdir"] {
        metadata(&admin.join(key), device)?.ok_or(MISSING_ADMIN)?;
    }
    if resolve(root, &admin.join("commondir"), "", device)? != common {
        return Err(POINTER);
    }
    // Even on case-insensitive volumes the log reader requires the exact
    // recorded return path. Never guess which spelling the user intended.
    if resolve(root, &admin.join("gitdir"), "", device)? != marker {
        return Err(MISMATCH);
    }
    Ok((common.to_owned(), admin))
}

fn branch(admin: &Path, common: &Path, device: u64) -> Check<String> {
    branch_mode(admin, common, device, true)
}
fn branch_mode(admin: &Path, common: &Path, device: u64, allow_linked: bool) -> Check<String> {
    let head = text_mode(&admin.join("HEAD"), device, allow_linked)?;
    let head = head.trim_end_matches(['\r', '\n']);
    if full_id(head) && !head.bytes().all(|c| c == b'0') {
        return Ok(format!("Detached HEAD  {}", &head[..10]));
    }
    let name = head.strip_prefix("ref: refs/heads/").ok_or(HEAD)?;
    if name.ends_with('.')
        || name.contains("..")
        || name.contains("@{")
        || name
            .bytes()
            .any(|b| b.is_ascii_control() || b" ~^:?*[\\".contains(&b))
        || name
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        return Err(HEAD);
    }
    // A symbolic HEAD also names an unborn or packed branch. A missing
    // loose ref is fine, but a symlink or another symbolic ref is not.
    let mut path = common.join("refs/heads");
    for part in name.split('/') {
        path.push(part);
        let Some(info) = metadata_mode(&path, device, allow_linked)? else {
            return Ok(name.to_owned());
        };
        if !info.is_dir() {
            if !info.is_file()
                || path != common.join("refs/heads").join(name)
                || !full_id(text_mode(&path, device, allow_linked)?.trim_end_matches(['\r', '\n']))
            {
                return Err(HEAD);
            }
            return Ok(name.to_owned());
        }
    }
    Err(HEAD)
}

#[cfg(unix)]
fn check_local_config(admin: &Path, enabled: bool, device: u64) -> Check<Option<String>> {
    check_local_config_mode(admin, enabled, device, true)
}
fn check_local_config_mode(
    admin: &Path,
    enabled: bool,
    device: u64,
    allow_linked: bool,
) -> Check<Option<String>> {
    let path = admin.join("config.worktree");
    if metadata_mode(&path, device, allow_linked)?.is_none() {
        return Ok(None);
    }
    if !enabled {
        return Err(PRIVATE_CONFIG);
    }
    let raw = text_mode(&path, device, allow_linked)?;
    settings::classify(&raw, true)?;
    Ok(Some(raw))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn discovery_checks_the_root_device_before_reading_git_metadata() {
        // Supply a mismatched expected device without mounting another volume.
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let admin = root.join(".git");
        fs::create_dir(&admin).unwrap();
        let config = admin.join("config.worktree");
        fs::write(&config, "[user]\nname = Test\n").unwrap();
        let device = checkout_path(&root, &root).unwrap();
        let other = device ^ 1;
        assert!(check_local_config(&admin, true, device).is_ok());
        assert_eq!(metadata(&admin, other).unwrap_err(), VOLUME);
        assert_eq!(text(&config, other).unwrap_err(), VOLUME);
        assert_eq!(check_local_config(&admin, true, other).unwrap_err(), VOLUME);
    }

    #[test]
    fn passive_review_and_stale_choices_never_start_git() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let tree = root.join("Garden");
        let admin = tree.join(".git");
        fs::create_dir_all(admin.join("refs/heads")).unwrap();
        fs::create_dir(admin.join("objects")).unwrap();
        fs::write(admin.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let config = admin.join("config");
        let basic = "[core]\nrepositoryformatversion = 0\nbare = false\n";
        fs::write(&config, format!("{basic}[project]\nlabel = evening\n")).unwrap();

        let no_git = |_: &Layout, _: &Path| -> Check<()> { panic!("unexpected Git call") };
        let found = assess_with(&root, &tree, None, no_git).unwrap();
        assert!(found.needs_review && found.catalog.entries.is_empty());
        assert_eq!(discover(&root, &tree).unwrap_err(), REVIEW);
        assert_eq!(
            assess_with(&root, &tree, Some(""), no_git).unwrap_err(),
            CHANGED
        );
        let approved = assess(&root, &tree, Some(&found.proof)).unwrap();
        assert!(!approved.needs_review);
        assert_eq!(approved.catalog.entries.len(), 1);

        // A valid setting can replace a reviewable setting. The old
        // decision still must not authorize the new configuration.
        fs::write(&config, format!("{basic}[push]\nautoSetupRemote = true\n")).unwrap();
        assert_eq!(
            assess_with(&root, &tree, Some(&found.proof), no_git).unwrap_err(),
            CHANGED
        );
        let changed = assess_with(&root, &tree, None, |_, _| {
            fs::write(&config, format!("{basic}[push]\nautoSetupRemote = false\n")).unwrap();
            Ok(())
        });
        assert_eq!(changed.unwrap_err(), CHANGED);
        fs::write(
            &config,
            format!("{basic}[project]\nlabel = evening\n[include]\npath = other\n"),
        )
        .unwrap();
        assert_eq!(
            assess_with(&root, &tree, Some(&found.proof), no_git).unwrap_err(),
            INCLUDE
        );
    }
}
