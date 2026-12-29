//! Only the one-shot macOS worktree reader sees standard user and system
//! Git settings. Keep their contents out of both profiles and IPC.
use super::{Checkout, Digest, Sha256, UNKNOWN};
use rustix::fs::{fstatfs, open, openat, Mode, OFlags};
use rustix::io::Errno;
use std::env;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

const FILE_LIMIT: u64 = 1024 * 1024;
const MNT_LOCAL: u32 = 0x1000;

pub(crate) fn configure(command: &mut Command) -> Result<(), String> {
    // The launcher never gives the webview process a live HOME. Only its
    // native folder broker supplies these coordinates, never a web request.
    let mode = env::var("SG_CHANGES_MODE").map_err(|_| UNKNOWN)?;
    match mode.as_str() {
        "native" => {
            command
                .env_remove("GIT_CONFIG_NOSYSTEM")
                .env_remove("GIT_ATTR_NOSYSTEM");
        }
        "fixture" => {}
        _ => return Err(UNKNOWN.into()),
    }
    command
        .env("SG_CHANGES_MODE", mode)
        .env("HOME", env::var_os("SG_CHANGES_HOME").ok_or(UNKNOWN)?)
        .env_remove("XDG_CONFIG_HOME");
    if let Some(config) = env::var_os("SG_CHANGES_XDG") {
        command.env("XDG_CONFIG_HOME", config);
    }
    Ok(())
}

fn exact(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path.file_name().is_none()
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        || path.components().any(|c| c == Component::ParentDir)
        || path
            .to_str()
            .is_none_or(|s| s.chars().any(char::is_control))
    {
        return Err(UNKNOWN.into());
    }
    Ok(())
}

fn mounted_locally(flags: rustix::io::Result<u32>) -> bool {
    flags.is_ok_and(|bits| bits & MNT_LOCAL != 0)
}

// Resolve every component against its original parent. An unreadable,
// redirected or oversized input is not equivalent to an absent file.
fn local(path: &Path, directory: bool) -> Result<Option<File>, String> {
    exact(path)?;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
    let mut file = open("/", flags | OFlags::DIRECTORY, Mode::empty()).map_err(|_| UNKNOWN)?;
    let mut parts = path.iter().skip(1).peekable();
    while let Some(name) = parts.next() {
        let options = if directory || parts.peek().is_some() {
            flags | OFlags::DIRECTORY
        } else {
            flags
        };
        file = match openat(&file, name, options, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(_) => return Err(UNKNOWN.into()),
        };
        if !mounted_locally(fstatfs(&file).map(|m| m.f_flags)) {
            return Err(UNKNOWN.into());
        }
    }
    Ok(Some(file.into()))
}

pub(crate) fn hold_local(path: &Path) -> Result<File, String> {
    local(path, true)?.ok_or_else(|| UNKNOWN.to_owned())
}

pub(crate) fn require_local(path: &Path) -> Result<(), String> {
    hold_local(path).map(drop)
}

fn contents(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let Some(file) = local(path, false)? else {
        return Ok(None);
    };
    let meta = file.metadata().map_err(|_| UNKNOWN)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > limit {
        return Err(UNKNOWN.into());
    }
    let stamp = |m: &std::fs::Metadata| {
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
    let mut bytes = Vec::new();
    (&file)
        .take(meta.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNKNOWN)?;
    if bytes.len() as u64 != meta.len()
        || stamp(&file.metadata().map_err(|_| UNKNOWN)?) != stamp(&meta)
        || stamp(
            &local(path, false)?
                .ok_or(UNKNOWN)?
                .metadata()
                .map_err(|_| UNKNOWN)?,
        ) != stamp(&meta)
    {
        return Err(UNKNOWN.into());
    }
    Ok(Some(bytes))
}

// No Git invocation (including the settings parser) may precede these
// checks. Layout inspection can itself query Git for a scoped registration.
pub(crate) fn verify_member(checkout: &Checkout) -> Result<(), String> {
    require_local(&checkout.path)?;
    require_local(&checkout.git_dir)?;
    if super_git_core::git::log::read_member_generation(&checkout.path, &checkout.git_dir)
        .map_err(|_| UNKNOWN)?
        != checkout.member_id
        || local(&checkout.git_dir.join("index.lock"), false)?.is_some()
    {
        return Err(UNKNOWN.into());
    }
    Ok(())
}

// A read never obtains a Git lock. Refuse an observed competing update
// without opening the lock's contents or following a branch directory link.
pub(super) fn check_working_locks(admin: &Path, branch: &str) -> Result<(), String> {
    use rustix::fs::{statat, AtFlags};
    let absent = |dir: &File, name: &str| match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => Ok(()),
        _ => Err("A Git lock or inaccessible entry prevents a reliable comparison.".to_owned()),
    };
    let root = hold_local(admin)?;
    for name in ["index.lock", "HEAD.lock", "packed-refs.lock", "config.lock"] {
        absent(&root, name)?;
    }
    if branch
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(UNKNOWN.into());
    }
    let lock = admin.join("refs/heads").join(format!("{branch}.lock"));
    if let Some(dir) = local(lock.parent().ok_or(UNKNOWN)?, true)? {
        absent(
            &dir,
            lock.file_name().and_then(|n| n.to_str()).ok_or(UNKNOWN)?,
        )?;
    }
    Ok(())
}

pub(crate) fn preflight(checkout: &Checkout) -> Result<Option<[u8; 32]>, String> {
    verify_member(checkout)?;
    super_git_core::git::desktop_index::fingerprint(&checkout.git_dir).map_err(|_| UNKNOWN.into())
}

// Git can repeat a long subsection name for every key. Bounding just
// the input file is insufficient. Drain warnings without exposing them.
fn query(args: &[&str], input: Vec<u8>, limit: u64) -> Result<Vec<u8>, String> {
    let dir = env::current_dir().map_err(|_| UNKNOWN)?;
    let mut cmd = Command::new("git");
    // Parse only the bytes held by this process. Even a config-path
    // lookup through Git would otherwise open includes before validation.
    cmd.args(args)
        .env("HOME", &dir)
        .env("XDG_CONFIG_HOME", &dir)
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| UNKNOWN)?;
    let mut stderr = child.stderr.take().ok_or(UNKNOWN)?;
    let warnings = std::thread::spawn(move || std::io::copy(&mut stderr, &mut std::io::sink()));
    let mut stdin = child.stdin.take().ok_or(UNKNOWN)?;
    let sender = std::thread::spawn(move || stdin.write_all(&input));
    let mut data = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(UNKNOWN)?
        .take(limit + 1)
        .read_to_end(&mut data);
    if read.is_err() || data.len() as u64 > limit {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| UNKNOWN)?;
    sender.join().map_err(|_| UNKNOWN)?.map_err(|_| UNKNOWN)?;
    let warned = warnings.join().map_err(|_| UNKNOWN)?.map_err(|_| UNKNOWN)? != 0;
    let no_match = status.code() == Some(1) && data.is_empty();
    if warned || read.is_err() || data.len() as u64 > limit || !(status.success() || no_match) {
        return Err(UNKNOWN.into());
    }
    Ok(data)
}

// Do not run Git to discover the system configuration. Even "git var"
// parses that file. Only this installation's default paths have been
// checked independently. Do not silently change the selected Git binary.
fn system_directory(bin: &Path) -> Result<PathBuf, String> {
    if bin.as_os_str() != "/usr/bin"
        || std::fs::read_link("/etc").map_err(|_| UNKNOWN)?.as_os_str() != "private/etc"
    {
        return Err(UNKNOWN.into());
    }
    Ok(PathBuf::from("/private/etc"))
}

fn ignore_path(home: &Path, value: &str) -> Result<PathBuf, String> {
    let file = if let Some(part) = value.strip_prefix("~/") {
        if part.is_empty() || part.starts_with('/') {
            return Err(UNKNOWN.into());
        }
        home.join(part)
    } else {
        PathBuf::from(value)
    };
    exact(&file)?;
    if !file.starts_with(home) || file == home {
        return Err(UNKNOWN.into());
    }
    Ok(file)
}

fn remember(hash: &mut Sha256, data: Option<&[u8]>) {
    hash.update([u8::from(data.is_some())]);
    let bytes = data.unwrap_or_default();
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

// The core compares effective conversion settings, attributes and paths.
// Also bind the actual global ignore bytes, including a custom file, which
// may change without changing the config key or the visible status codes.
fn config(hash: &mut Sha256, path: &Path, home: &Path) -> Result<(), String> {
    let data = contents(path, FILE_LIMIT)?;
    remember(hash, data.as_deref());
    let Some(data) = data else { return Ok(()) };
    let records = query(
        &[
            "config",
            "--no-includes",
            "--file",
            "-",
            "--null",
            "--get-regexp",
            r"^(include\.path|includeif\..*\.path|core\.(excludesfile|worktree|attributesfile)|attr\.tree|trace2\..*)$",
        ],
        data,
        FILE_LIMIT,
    )?;
    if !records.is_empty() && !records.ends_with(&[0]) {
        return Err(UNKNOWN.into());
    }
    let mut remaining = 8;
    for row in std::str::from_utf8(&records)
        .map_err(|_| UNKNOWN)?
        .split_terminator('\0')
    {
        // An include or conditional include can add an unobserved input.
        // Decline this checkout instead of dropping a source in the shadow.
        let value = row.strip_prefix("core.excludesfile\n").ok_or(UNKNOWN)?;
        let file = ignore_path(home, value)?;
        if remaining == 0 {
            return Err(UNKNOWN.into());
        }
        remaining -= 1;
        remember(hash, contents(&file, FILE_LIMIT)?.as_deref());
    }
    Ok(())
}

pub(crate) fn capture() -> Result<[u8; 32], String> {
    let home = PathBuf::from(env::var_os("HOME").ok_or(UNKNOWN)?);
    let folder = local(&home, true)?.ok_or(UNKNOWN)?;
    if folder.metadata().map_err(|_| UNKNOWN)?.uid() != rustix::process::getuid().as_raw()
        || env::current_dir().map_err(|_| UNKNOWN)? == home
    {
        return Err(UNKNOWN.into());
    }
    let xdg = env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    exact(&xdg)?;
    let git = xdg.join("git");
    let mut hash = Sha256::new();
    match env::var("SG_CHANGES_MODE").as_deref() {
        Ok("native") => {
            let system = system_directory(Path::new(&env::var_os("PATH").ok_or(UNKNOWN)?))?;
            if local(&system.join("gitattributes"), false)?.is_some() {
                return Err(UNKNOWN.into());
            }
            config(&mut hash, &system.join("gitconfig"), &home)?;
        }
        Ok("fixture") => (),
        _ => return Err(UNKNOWN.into()),
    }
    config(&mut hash, &git.join("config"), &home)?;
    config(&mut hash, &home.join(".gitconfig"), &home)?;
    if local(&git.join("attributes"), false)?.is_some() {
        return Err(UNKNOWN.into());
    }
    remember(
        &mut hash,
        contents(&git.join("ignore"), FILE_LIMIT)?.as_deref(),
    );
    Ok(hash.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_positive_local_mount_evidence() {
        assert!(mounted_locally(Ok(0x1008)));
        assert!(!mounted_locally(Ok(0x8)));
        assert!(!mounted_locally(Err(Errno::IO)));
    }

    #[test]
    fn never_guess_an_unverified_system_location() {
        assert_eq!(
            system_directory(Path::new("/usr/bin")).unwrap(),
            Path::new("/private/etc")
        );
        for bin in ["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin:/bin", "."] {
            assert!(system_directory(Path::new(bin)).is_err());
        }
    }

    #[test]
    fn only_exact_private_ignore_locations() {
        let home = Path::new("/home/example");
        for name in ["~/ignore", "/home/example/ignore"] {
            assert_eq!(ignore_path(home, name).unwrap(), home.join("ignore"));
        }
        for name in [
            "",
            "~/",
            "~//home/example/ignore",
            "~/../ignore",
            "~/a//ignore",
            "~/./ignore",
            "ignore",
            "/outside",
            "/home/example-other/ignore",
        ] {
            assert!(ignore_path(home, name).is_err());
        }
    }

    #[test]
    fn system_file_is_part_of_the_guard_even_with_an_unused_driver() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let path = home.join("system-gitconfig");
        let observe = || {
            let mut hash = Sha256::new();
            config(&mut hash, &path, &home)?;
            Ok::<_, String>(hash.finalize())
        };
        let none = observe().unwrap();
        std::fs::write(&path, b"[filter \"lfs\"]\n clean = false\n").unwrap();
        assert_ne!(observe().unwrap(), none);
        std::fs::write(&path, b"[includeIf \"gitdir:~/docs\"]\n path = ~/extra\n").unwrap();
        assert!(observe().is_err());
        // A deliberately invalid include would make the parser fail if
        // consulted. Only the declaration itself may reach the check.
        let other = home.join("other");
        std::fs::write(&other, b"[invalid").unwrap();
        let source = format!("[include]\n path = {}\n", other.display());
        let parsed = query(
            &[
                "config",
                "--no-includes",
                "--file",
                "-",
                "--null",
                "--get-regexp",
                "^include\\.path$",
            ],
            source.into_bytes(),
            FILE_LIMIT,
        )
        .unwrap();
        assert_eq!(
            parsed,
            format!("include.path\n{}\0", other.display()).as_bytes()
        );
        std::fs::write(&path, b"[core]\n attributesfile = ~/attrs\n").unwrap();
        assert!(observe().is_err());
    }

    #[test]
    fn config_parser_bounds_output_before_accepting_a_config() {
        let data = b"[core]\n excludesFile = ~/some-file\n".to_vec();
        let args = [
            "config",
            "--file",
            "-",
            "--null",
            "--get-regexp",
            "^core\\.excludesfile$",
        ];
        assert!(query(&args, data.clone(), 4).is_err());
        assert_eq!(
            query(&args, data, 1024).unwrap(),
            b"core.excludesfile\n~/some-file\0"
        );
    }
}
