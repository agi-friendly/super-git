//! An experimental grant uses a local Workspace profile or a sealed test pair.
//! Its two direct checkouts are the only permitted trial destinations.
mod pair;

use super::{DENIED, STALE};
use crate::{changes::settings, reader::Checkout, worker};
use rustix::fs::{open, Mode, OFlags};
use std::{
    env, fs,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn private(dir: &Path) -> Result<(), String> {
    settings::require_local(dir)?;
    let info = fs::symlink_metadata(dir).map_err(|_| DENIED)?;
    if info.mode() & 0o077 != 0
        || info.uid() != rustix::process::geteuid().as_raw()
        || fs::canonicalize(dir).map_err(|_| DENIED)?.as_os_str() != dir.as_os_str()
    {
        return Err(DENIED.into());
    }
    Ok(())
}

fn missing(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(DENIED.into()),
    }
}

pub(crate) fn paired_profile(profile: &Path, check: bool) -> Result<bool, String> {
    Ok(profile_root(profile, check)?.1.is_some())
}

// A paired grant always needs the shared ledger. Only the separately
// issued Stage fixture may enter its native trial, never a legacy pair.
pub(crate) fn stage_trial(profile: &Path, check: bool) -> Result<bool, String> {
    Ok(profile_root(profile, check)?
        .1
        .is_some_and(|grant| grant.role == pair::Role::Stage))
}

fn profile_root(profile: &Path, check: bool) -> Result<(&Path, Option<pair::Binding>), String> {
    let base = profile.parent().ok_or(DENIED)?;
    let name = base.file_name().and_then(|v| v.to_str()).ok_or(DENIED)?;
    let role = pair::role(name, check)?;
    if (role == Some(pair::Role::Stage))
        != base
            .parent()
            .is_some_and(|dir| dir.ends_with("stage-practice/writer-lab/organizer/v1"))
    {
        return Err(DENIED.into());
    }
    if !base
        .parent()
        .is_some_and(|p| p.ends_with("writer-lab/organizer/v1"))
        || (profile.as_os_str() != base.join("profile").as_os_str()
            && !(role.is_some() && profile.as_os_str() == base.join("peer").as_os_str()))
    {
        return Err(DENIED.into());
    }
    private(base)?;
    for folder in ["profile", "repos", "home", "xdg"] {
        private(&base.join(folder))?;
    }
    if role.is_some() {
        private(&base.join("peer"))?;
    }
    for parent in profile.ancestors() {
        // An editor settings directory in the home folder is not a
        // project. Match the dogfood resolver's project markers.
        if parent.file_name().is_some_and(|s| {
            [".git", ".idea", ".vscode", ".vs"]
                .iter()
                .any(|name| s.eq_ignore_ascii_case(name))
        }) {
            return Err(DENIED.into());
        }
        for marker in [".git", ".idea"] {
            missing(&parent.join(marker))?;
        }
        if fs::symlink_metadata(parent.join("HEAD")).is_ok() {
            missing(&parent.join("objects"))?;
        }
    }
    if let Some(role) = role {
        return Ok((base, Some(pair::verify(base, role)?)));
    }
    // A damaged or renamed pair must never inherit the single-profile
    // path. Only the old native recovery test has a markerless reader.
    missing(&base.join("pair-v1"))?;
    missing(&base.join("peer-v1"))?;
    if !(cfg!(test) && !check && env::current_dir().is_ok_and(|p| p == base.join("run-pair"))) {
        missing(&base.join("peer"))?;
        missing(&base.join("shared"))?;
    }
    let marker = fs::File::from(
        open(
            base.join("writer-v1"),
            OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::RDONLY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| DENIED)?,
    );
    let info = marker.metadata().map_err(|_| DENIED)?;
    let mut bytes = Vec::new();
    if !info.is_file()
        || info.uid() != rustix::process::geteuid().as_raw()
        || info.mode() & 0o777 != 0o600
        || info.nlink() != 1
        || info.len() != 2
        || marker.take(3).read_to_end(&mut bytes).is_err()
        || bytes != b"1\n"
    {
        return Err(DENIED.into());
    }
    Ok((base, None))
}

pub(crate) fn validate_location(profile: &Path, c: &Checkout) -> Result<(), String> {
    let repos = profile.parent().ok_or(DENIED)?.join("repos");
    if !c.main
        || c.scope.is_some()
        || !["Atlas", "Garden"]
            .iter()
            .any(|name| c.path.as_os_str() == repos.join(name).as_os_str())
        || c.git_dir.as_os_str() != c.path.join(".git").as_os_str()
    {
        return Err(DENIED.into());
    }
    Ok(())
}

// Never replace the settings of an ordinary Workspace or mutate the
// process environment on a worker thread. This runs before Tauri starts.
pub(crate) fn prepare(profile: &Path, check: bool) -> Result<(), String> {
    let (base, _) =
        profile_root(profile, check).map_err(|_| "Unverified Writer Lab profile or folder.")?;
    let scratch = env::current_dir().map_err(|_| DENIED)?;
    if scratch.parent() != Some(base)
        || !scratch
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("run-"))
    {
        return Err(DENIED.into());
    }
    private(&scratch)?;
    let home = base.join("home");
    let xdg = base.join("xdg");
    for (name, path) in [
        ("HOME", &home),
        ("XDG_CONFIG_HOME", &xdg),
        ("SG_CHANGES_HOME", &home),
        ("SG_CHANGES_XDG", &xdg),
        ("TMPDIR", &scratch),
        ("CFFIXED_USER_HOME", &scratch),
    ] {
        if env::var_os(name).as_deref() != Some(path.as_os_str()) {
            return Err("Writer Lab requires its own isolated launch environment.".into());
        }
    }
    let mode = if check { "fixture" } else { "native" };
    if env::var("SG_CHANGES_MODE").as_deref() != Ok(mode)
        || env::var("PATH").as_deref() != Ok("/usr/bin")
    {
        return Err(DENIED.into());
    }
    for (name, _) in env::vars_os().collect::<Vec<_>>() {
        env::remove_var(name);
    }
    for key in ["HOME", "SG_CHANGES_HOME"] {
        env::set_var(key, &home);
    }
    for key in ["XDG_CONFIG_HOME", "SG_CHANGES_XDG"] {
        env::set_var(key, &xdg);
    }
    for key in ["CFFIXED_USER_HOME", "TMPDIR"] {
        env::set_var(key, &scratch);
    }
    env::set_var("SG_CHANGES_MODE", mode);
    env::set_var("PATH", "/usr/bin");
    env::set_var("LC_ALL", "C");
    for (key, value) in worker::OFFLINE {
        if !check && matches!(*key, "GIT_CONFIG_NOSYSTEM" | "GIT_ATTR_NOSYSTEM") {
            continue;
        }
        env::set_var(key, value);
    }
    context(profile, check).map_err(|_| "Writer Lab cannot verify the local Git settings.")?;
    Ok(())
}

pub(super) fn context(profile: &Path, check: bool) -> Result<[u8; 32], String> {
    let (base, pair) = profile_root(profile, check)?;
    let current = env::current_dir().map_err(|_| DENIED)?;
    if current.parent() != Some(base)
        || env::var_os("HOME") != Some(base.join("home").into_os_string())
        || env::var_os("XDG_CONFIG_HOME") != Some(base.join("xdg").into_os_string())
        || (pair.is_some()
            && (env::var_os("SG_CHANGES_HOME") != env::var_os("HOME")
                || env::var_os("SG_CHANGES_XDG") != env::var_os("XDG_CONFIG_HOME")))
        || env::var("SG_CHANGES_MODE").as_deref() != Ok(if check { "fixture" } else { "native" })
        || env::var("PATH").as_deref() != Ok("/usr/bin")
    {
        return Err(DENIED.into());
    }
    private(&current)?;
    for item in [
        "home/.gitconfig",
        "home/.git",
        "home/.config",
        "xdg/git",
        "repos/.git",
    ] {
        missing(&base.join(item))?;
    }
    // The lab only accepts an empty effective system/global layer. An
    // installed policy must never be silently omitted from a real write.
    if !check {
        for path in ["/private/etc/gitconfig", "/private/etc/gitattributes"] {
            missing(Path::new(path))?;
        }
    }
    let settings = settings::capture()?;
    if let Some(pair) = pair {
        use sha2::{Digest, Sha256};
        // The same effective settings can belong to two different owners.
        let mut digest = Sha256::new();
        digest.update(settings);
        digest.update(pair.seal);
        digest.update(profile.file_name().ok_or(DENIED)?.as_encoded_bytes());
        return Ok(digest.finalize().into());
    }
    Ok(settings)
}

// A normal Workspace can have valid read settings that the whole-file
// planner cannot honor. Never use a private replacement HOME to make that
// policy disappear. Only the launcher's isolated worktree context qualifies.
pub(super) fn review_settings() -> Result<[u8; 32], String> {
    worker::verify_environment(true)?;
    let scratch = env::current_dir().map_err(|_| DENIED)?;
    if env::var("PATH").as_deref() != Ok("/usr/bin")
        || env::temp_dir() != scratch
        || env::var_os("HOME") != env::var_os("SG_CHANGES_HOME")
        || env::var_os("XDG_CONFIG_HOME") != env::var_os("SG_CHANGES_XDG")
    {
        return Err(DENIED.into());
    }
    worker::check_scratch(&scratch)?;
    private(&scratch)?;
    let digest = settings::capture()?;
    let home = PathBuf::from(env::var_os("HOME").ok_or(DENIED)?);
    let xdg = env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    missing(&home.join(".gitconfig"))?;
    for name in ["config", "attributes", "ignore"] {
        missing(&xdg.join("git").join(name))?;
    }
    if env::var("SG_CHANGES_MODE").as_deref() == Ok("native") {
        missing(Path::new("/private/etc/gitconfig"))?;
        missing(Path::new("/private/etc/gitattributes"))?;
    }
    Ok(digest)
}

// Called under Store's exclusive lock. The launcher creates this once,
// outside the profile, so losing the workspace and journal together cannot
// silently reopen a new session. Interrupted bootstrap requires --fresh.
pub(super) fn fresh(profile: &Path) -> Result<bool, String> {
    use std::io::Write;
    let check = env::var("SG_CHANGES_MODE").as_deref() == Ok("fixture");
    let (base, pair) = profile_root(profile, check)?;
    let path = if pair.is_some() && profile.ends_with("peer") {
        base.join("peer-v1")
    } else {
        base.join("profile-v1")
    };
    let mut marker = fs::File::from(
        open(
            &path,
            OFlags::RDWR | OFlags::APPEND | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| DENIED)?,
    );
    let stamp = marker.metadata().map_err(|_| DENIED)?;
    let dir = fs::symlink_metadata(profile).map_err(|_| DENIED)?;
    if !stamp.is_file()
        || stamp.nlink() != 1
        || stamp.uid() != dir.uid()
        || stamp.dev() != dir.dev()
        || stamp.mode() & 0o777 != 0o600
        || stamp.len() > 64
    {
        return Err(DENIED.into());
    }
    let expected = format!("{}\n", dir.ino());
    let mut contents = String::new();
    (&marker)
        .take(65)
        .read_to_string(&mut contents)
        .map_err(|_| DENIED)?;
    if contents == format!("{expected}opened\n") {
        return Ok(false);
    }
    if contents != expected
        || !fs::read_dir(profile)
            .map_err(|_| DENIED)?
            .all(|item| item.is_ok_and(|file| file.file_name() == "workspace.lock"))
    {
        return Err(DENIED.into());
    }
    marker
        .write_all(b"opened\n")
        .and_then(|_| marker.sync_all())
        .and_then(|_| fs::File::open(base)?.sync_all())
        .map_err(|_| DENIED)?;
    let after = fs::symlink_metadata(path).map_err(|_| DENIED)?;
    if after.ino() != stamp.ino()
        || after.dev() != stamp.dev()
        || after.nlink() != 1
        || after.len() != stamp.len() + 7
        || profile_root(profile, check)?.1 != pair
    {
        return Err(DENIED.into());
    }
    Ok(true)
}

// Git may return bytes for a damaged loose object under its original
// name. Rehash the small, guarded store and require a quiet, clean result.
// No recovery flags, optional writes, fetches or shell interpreters.
pub(super) fn verify_objects(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let diagnostics = tempfile::tempfile().map_err(|_| STALE)?;
    let mut command = Command::new("/usr/bin/git");
    command
        .current_dir(path)
        .args([
            "--no-lazy-fetch",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "fsck",
            "--strict",
            "--full",
            "--no-reflogs",
            "--no-progress",
            "--no-dangling",
        ])
        .stdin(Stdio::null())
        .stdout(diagnostics.try_clone().map_err(|_| STALE)?)
        .stderr(diagnostics.try_clone().map_err(|_| STALE)?);
    if !worker::check_objects(command, cancel)?
        || diagnostics.metadata().map_err(|_| STALE)?.len() != 0
    {
        return Err("Unable to verify the local Git objects. Nothing can be approved.".into());
    }
    Ok(())
}

pub(super) fn profile_of(manager: &crate::organizer::Organizer) -> Result<PathBuf, String> {
    manager
        .writer_profile
        .clone()
        .ok_or_else(|| DENIED.to_owned())
}
