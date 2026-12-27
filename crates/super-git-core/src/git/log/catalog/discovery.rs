//! Verify one existing checkout. Discovery never walks sibling pointers,
//! including those Git itself would consult for a full worktree list.
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use super::{full_id, repository_instance, Catalog, Entry};
use crate::config::store::repository_id;
use crate::git::space_fetch::git_program;

type Check<T> = Result<T, &'static str>;

const PATH: &str = "Choose an exact checkout inside the discovery root.";
const VOLUME: &str = "Discovery cannot cross a volume boundary. Choose the checkout directly.";
const LINK: &str = "Symbolic links are not followed during discovery.";
const NESTED: &str = "Nested checkouts are skipped. Choose the checkout directly.";
const BARE: &str = "Bare repositories and Git administrative folders are skipped.";
const OUTSIDE: &str =
    "Linked worktree metadata is outside the discovery root. Choose the checkout directly.";
const POINTER: &str =
    "Unsupported gitfile or incomplete linked worktree. Choose the checkout directly.";
const MISMATCH: &str =
    "Linked worktree gitfile and return path disagree. Check the exact folder spelling and Git metadata.";
const SUBMODULE: &str = "Submodules are skipped during discovery.";
const MARKER: &str = "Missing or invalid Git metadata. Choose a working checkout.";
const CONFIG: &str = "Unsupported Git settings for discovery. Choose the checkout directly.";
const PRIVATE_CONFIG: &str =
    "Unsupported per-worktree Git settings. Discovery accepts only local user names and email addresses.";
const INCLUDE: &str =
    "Discovery skips Git settings that include another file. Choose a trusted checkout directly.";
const EXEC: &str =
    "Discovery skips Git settings for hooks, helpers or external commands. Check the repository configuration.";
const CHANGED: &str = "The checkout changed during discovery. Check it again.";
const HEAD: &str = "Cannot verify this checkout's HEAD.";
const GIT: &str = "Git could not verify this exact checkout. Choose the checkout directly.";
const LIMIT: &str =
    "Git metadata exceeds the 64 KiB discovery limit. Choose the checkout directly.";
const FILE_LIMIT: u64 = 64 * 1024;

#[derive(PartialEq, Eq)]
struct Layout {
    common: PathBuf,
    admin: PathBuf,
    instance: String,
    branch: String,
}

pub fn discover(root: &Path, path: &Path) -> Check<Catalog> {
    let layout = Layout::inspect(root, path)?;
    layout.verify_git(path)?;
    if Layout::inspect(root, path)? != layout {
        return Err(CHANGED);
    }
    let name = layout
        .common
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .ok_or(PATH)?;
    Ok(Catalog {
        selected: path.to_owned(),
        entries: vec![Entry {
            path: path.to_owned(),
            main: layout.admin == layout.common,
            family: repository_id(&layout.common),
            instance: layout.instance,
            git_dir: layout.admin,
            name: name.to_owned(),
            branch: layout.branch,
            available: true,
        }],
    })
}

impl Layout {
    fn inspect(root: &Path, path: &Path) -> Check<Self> {
        let device = checkout_path(root, path)?;
        let marker = path.join(".git");
        let (common, admin) = match metadata(&marker, device)? {
            Some(info) if info.is_dir() => (marker.clone(), marker),
            Some(info) if info.is_file() => linked(root, &marker, device)?,
            _ => return Err(MARKER),
        };
        // These paths can redirect Git even when .git itself is an ordinary directory.
        for name in ["commondir", "gitdir", "reftable"] {
            absent(&common.join(name), device)?;
        }
        for name in ["objects", "refs"] {
            metadata(&common.join(name), device)?
                .filter(fs::Metadata::is_dir)
                .ok_or(MARKER)?;
        }
        for name in ["objects/info", "objects/pack", "refs/heads", "info"] {
            if metadata(&common.join(name), device)?.is_some_and(|info| !info.is_dir()) {
                return Err(MARKER);
            }
        }
        for name in [
            "objects/info/alternates",
            "objects/info/http-alternates",
            "info/grafts",
        ] {
            absent(&common.join(name), device)?;
        }
        for name in ["index", "packed-refs", "shallow"] {
            if metadata(&common.join(name), device)?
                .is_some_and(|info| !info.is_file() || info.nlink() != 1)
            {
                return Err(MARKER);
            }
        }
        if common != admin {
            absent(&admin.join("config"), device)?;
            metadata(&admin.join("index"), device)?;
            metadata(&common.join("HEAD"), device)?
                .filter(fs::Metadata::is_file)
                .ok_or(MARKER)?;
        }
        let separate = check_config(&text(&common.join("config"), device)?, false)?;
        check_local_config(&common, separate, device)?;
        if common != admin {
            check_local_config(&admin, separate, device)?;
        }
        let branch = branch(&admin, &common, device)?;
        let instance = repository_instance(&common).map_err(|_| MARKER)?;
        Ok(Self {
            common,
            admin,
            instance,
            branch,
        })
    }

    fn verify_git(&self, path: &Path) -> Check<()> {
        // Only the three path queries used by the direct reader are relevant.
        // Never invoke worktree list here: it may probe unrelated checkout paths.
        let reply = Command::new(git_program())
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
            .args(["-c", "core.fsmonitor=false", "-C"])
            .arg(path)
            .args([
                "--no-lazy-fetch",
                "rev-parse",
                "--show-toplevel",
                "--path-format=absolute",
                "--git-common-dir",
                "--absolute-git-dir",
            ])
            .stdin(Stdio::null())
            .output()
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

fn non_link_metadata(path: &Path) -> Check<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_symlink() => Err(LINK),
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(MARKER),
    }
}

// A mount can look like an ordinary directory inside the selected root.
// Use the same device as the walker, including for metadata Git would read.
fn metadata(path: &Path, device: u64) -> Check<Option<fs::Metadata>> {
    match non_link_metadata(path)? {
        Some(info) if info.dev() != device => Err(VOLUME),
        info => Ok(info),
    }
}

fn absent(path: &Path, device: u64) -> Check<()> {
    if metadata(path, device)?.is_some() {
        Err(MARKER)
    } else {
        Ok(())
    }
}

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
            .filter(fs::Metadata::is_dir)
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

fn text(path: &Path, device: u64) -> Check<String> {
    let before = metadata(path, device)?.ok_or(MARKER)?;
    if !before.is_file() || before.nlink() != 1 {
        return Err(MARKER);
    }
    if before.len() > FILE_LIMIT {
        return Err(LIMIT);
    }
    let file = fs::File::open(path).map_err(|_| MARKER)?;
    let opened = file.metadata().map_err(|_| MARKER)?;
    if before.dev() != opened.dev() || before.ino() != opened.ino() {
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
                metadata(&target, device)?.ok_or(POINTER)?;
            }
            Component::CurDir => {}
            Component::ParentDir if target != root => {
                target.pop();
                metadata(&target, device)?.ok_or(POINTER)?;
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
        .filter(fs::Metadata::is_dir)
        .ok_or(POINTER)?;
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
    let head = text(&admin.join("HEAD"), device)?;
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
        let Some(info) = metadata(&path, device)? else {
            return Ok(name.to_owned());
        };
        if !info.is_dir() {
            if !info.is_file()
                || path != common.join("refs/heads").join(name)
                || !full_id(text(&path, device)?.trim_end_matches(['\r', '\n']))
            {
                return Err(HEAD);
            }
            return Ok(name.to_owned());
        }
    }
    Err(HEAD)
}

fn check_local_config(admin: &Path, enabled: bool, device: u64) -> Check<()> {
    let path = admin.join("config.worktree");
    if metadata(&path, device)?.is_some() {
        if !enabled {
            return Err(PRIVATE_CONFIG);
        }
        check_config(&text(&path, device)?, true)?;
    }
    Ok(())
}

// Git reads its local configuration before answering even a path query.
// Accept plain, single-line settings from common local checkouts. Reject
// includes, worktree redirects and executable settings before starting Git.
fn check_config(raw: &str, local: bool) -> Check<bool> {
    let mut section = "";
    let mut separate = None;
    let mut format = false;
    let mut working = false;
    for line in raw.lines() {
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if line.ends_with('\\') || line.contains('\r') {
            return Err(CONFIG);
        }
        if line.starts_with('[') {
            let header = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .ok_or(CONFIG)?;
            let kind = header
                .split([' ', '.'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            match kind.as_str() {
                "include" | "includeif" => return Err(INCLUDE),
                "credential" | "alias" | "filter" | "difftool" | "mergetool" => return Err(EXEC),
                _ => {}
            }
            if local && !header.eq_ignore_ascii_case("user") {
                return Err(PRIVATE_CONFIG);
            }
            section = if header.eq_ignore_ascii_case("core") {
                "core"
            } else if header.eq_ignore_ascii_case("extensions") {
                "extensions"
            } else if header.eq_ignore_ascii_case("worktree") {
                "worktree"
            } else if header.eq_ignore_ascii_case("user") {
                "user"
            } else if header.eq_ignore_ascii_case("pull") {
                "pull"
            } else if header.eq_ignore_ascii_case("fetch") {
                "fetch"
            } else if let Some((kind, label)) = header.split_once(" \"") {
                if !label.ends_with('"') || label[..label.len() - 1].contains(['"', '\\']) {
                    return Err(CONFIG);
                }
                if kind.eq_ignore_ascii_case("remote") {
                    "remote"
                } else if kind.eq_ignore_ascii_case("branch") {
                    "branch"
                } else {
                    return Err(CONFIG);
                }
            } else {
                return Err(CONFIG);
            };
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(CONFIG)?;
        let value = value.trim_ascii();
        let key = key.trim_ascii().to_ascii_lowercase();
        if local && !matches!((section, key.as_str()), ("user", "name" | "email")) {
            return Err(PRIVATE_CONFIG);
        }
        match (section, key.as_str()) {
            ("core", "repositoryformatversion") if matches!(value, "0" | "1") => format = true,
            ("core", "bare") if value.eq_ignore_ascii_case("false") => working = true,
            ("core", "bare") if value.eq_ignore_ascii_case("true") => return Err(BARE),
            (
                "core",
                "filemode" | "logallrefupdates" | "ignorecase" | "precomposeunicode" | "symlinks"
                | "autocrlf" | "eol" | "safecrlf",
            ) => {}
            ("core", "fsmonitor") if value.eq_ignore_ascii_case("false") => {}
            ("core", "fsmonitor" | "hookspath" | "sshcommand" | "askpass") => return Err(EXEC),
            ("extensions", "worktreeconfig") if separate.is_none() => {
                separate = Some(
                    value
                        .to_ascii_lowercase()
                        .parse::<bool>()
                        .map_err(|_| CONFIG)?,
                );
            }
            ("extensions", "objectformat") if matches!(value, "sha1" | "sha256") => {}
            ("extensions", "refstorage") if value == "files" => {}
            ("extensions", "relativeworktrees") | ("worktree", "userelativepaths") => {}
            ("remote", "url" | "fetch" | "pushurl" | "tagopt") => {}
            ("branch", "remote" | "merge" | "rebase" | "pushremote") => {}
            // These flags and labels are inert in a path query. Keep fetch
            // approval and publication governed by their own stricter checks.
            ("pull", "rebase") if matches!(value, "true" | "false" | "merges") => {}
            ("pull", "ff") if matches!(value, "true" | "false" | "only") => {}
            ("fetch" | "remote", "prune") if matches!(value, "true" | "false") => {}
            ("branch", "vscode-merge-base" | "description")
                if !value.is_empty()
                    && value
                        .chars()
                        .all(|c| c.is_alphanumeric() || ". _-/".contains(c)) => {}
            ("user", "name" | "email" | "signingkey") => {}
            _ => return Err(CONFIG),
        }
    }
    if !local && (!format || !working) {
        return Err(CONFIG);
    }
    Ok(separate.unwrap_or(false))
}

#[cfg(test)]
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
}
