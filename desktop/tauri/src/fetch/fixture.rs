//! The Fetch Practice grant lives only in the native owner. Its launcher
//! creates a new lab for each run, never an existing Organizer session.
use crate::worker::OFFLINE;
use rustix::fs::{
    fstat, fstatfs, getpath, open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags,
};
use rustix::io::Errno;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

const DENIED: &str = "Unverified Fetch Practice folders. Start a fresh session.";
const FAMILIES: [&str; 3] = ["atlas", "comet", "beacon"];
const MNT_LOCAL: u32 = 0x1000;
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

pub(crate) struct Fixture {
    root: PathBuf,
    origin: Option<String>,
    witness: [u8; 32],
}

fn endpoint(
    base: &Path,
    origin: Option<OsString>,
    ca: Option<OsString>,
) -> Result<Option<String>, String> {
    match (origin, ca) {
        (None, None) => Ok(None),
        (Some(origin), Some(ca)) if ca == base.join("tls/ca.pem").as_os_str() => {
            let url = origin.into_string().map_err(|_| DENIED)?;
            let port = url.strip_prefix("https://127.0.0.1:").ok_or(DENIED)?;
            if port.starts_with('0')
                || !port.bytes().all(|c| c.is_ascii_digit())
                || port.parse::<u16>().is_err()
            {
                return Err(DENIED.into());
            }
            Ok(Some(url))
        }
        _ => Err(DENIED.into()),
    }
}

fn environment(base: &Path) -> Result<Option<String>, String> {
    if env::current_dir().map_err(|_| DENIED)?.as_os_str() != base.join("scratch").as_os_str()
        || env::var("PATH").as_deref() != Ok("/usr/bin")
    {
        return Err(DENIED.into());
    }
    for (key, name) in FOLDERS {
        if env::var_os(key).as_deref() != Some(base.join(name).as_os_str()) {
            return Err(DENIED.into());
        }
    }
    endpoint(
        base,
        env::var_os("SUPER_GIT_TEST_ORIGIN"),
        env::var_os("SUPER_GIT_TEST_CA"),
    )
}

const FOLDERS: [(&str, &str); 6] = [
    ("HOME", "home"),
    ("XDG_CONFIG_HOME", "home"),
    ("TMPDIR", "scratch"),
    ("CFFIXED_USER_HOME", "scratch"),
    ("SUPER_GIT_DEMO_ROOT", "repos"),
    ("SUPER_GIT_DESKTOP_HOME", "state"),
];

impl Fixture {
    // Called once by the dedicated launcher, before Tauri or any worker
    // starts. A review must never change a running process's environment.
    pub(crate) fn prepare(profile: &Path) -> Result<Self, String> {
        let base = profile.parent().ok_or(DENIED)?;
        let origin = environment(base)?;
        let witness = inspect(profile, origin.is_some(), true)?;
        for (name, _) in env::vars_os().collect::<Vec<_>>() {
            env::remove_var(name);
        }
        for (key, folder) in FOLDERS {
            env::set_var(key, base.join(folder));
        }
        env::set_var("PATH", "/usr/bin");
        env::set_var("LC_ALL", "C");
        for (key, value) in OFFLINE {
            env::set_var(key, value);
        }
        if let Some(url) = &origin {
            env::set_var("SUPER_GIT_TEST_ORIGIN", url);
            env::set_var("SUPER_GIT_TEST_CA", base.join("tls/ca.pem"));
        }
        let fixture = Self {
            root: base.join("repos"),
            origin,
            witness,
        };
        fixture.verify()?;
        Ok(fixture)
    }

    pub(crate) fn verify(&self) -> Result<(), String> {
        let base = self.root.parent().ok_or(DENIED)?;
        if environment(base)? != self.origin
            || OFFLINE
                .iter()
                .any(|(key, value)| env::var(key).as_deref() != Ok(*value))
            || env::vars_os().any(|(name, _)| {
                name.as_encoded_bytes().starts_with(b"GIT_")
                    && !OFFLINE.iter().any(|(key, _)| name == *key)
            })
            || inspect(&base.join("profile"), self.https(), false)? != self.witness
        {
            return Err(DENIED.into());
        }
        Ok(())
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn https(&self) -> bool {
        self.origin.is_some()
    }

    pub(crate) fn destination(&self, name: &str) -> Result<String, String> {
        if !FAMILIES.contains(&name) {
            return Err(DENIED.into());
        }
        match &self.origin {
            Some(url) => Ok(format!("{url}/{name}.git")),
            None => Ok(format!(
                "{}/remotes/{name}.git",
                self.root.to_str().ok_or(DENIED)?
            )),
        }
    }
}

fn contains_only(dir: &File, allowed: &[&str]) -> Result<(), String> {
    for item in Dir::read_from(dir).map_err(|_| DENIED)? {
        let item = item.map_err(|_| DENIED)?;
        let name = item.file_name().to_str().map_err(|_| DENIED)?;
        if !matches!(name, "." | "..") && !allowed.contains(&name) {
            return Err(DENIED.into());
        }
    }
    Ok(())
}

fn absent(dir: &File, name: &str) -> Result<bool, String> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(false),
        Err(Errno::NOENT) => Ok(true),
        Err(_) => Err(DENIED.into()),
    }
}

// A bare source may gain commits between reviews. Pin its directory,
// never its branch contents. The core binds client settings and approved
// tips and performs a separate validation under publication locks.
struct Envelope {
    device: i32,
    hash: Sha256,
}

impl Envelope {
    fn child(&mut self, parent: &File, name: &str, folder: bool) -> Result<File, String> {
        let options = if folder {
            READ | OFlags::DIRECTORY
        } else {
            READ
        };
        let before = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| DENIED)?;
        let kind = if folder {
            FileType::Directory
        } else {
            FileType::RegularFile
        };
        if FileType::from_raw_mode(before.st_mode) != kind {
            return Err(DENIED.into());
        }
        let file = File::from(openat(parent, name, options, Mode::empty()).map_err(|_| DENIED)?);
        let info = fstat(&file).map_err(|_| DENIED)?;
        let actual = getpath(&file).map_err(|_| DENIED)?;
        if actual.to_bytes().rsplit(|b| *b == b'/').next() != Some(name.as_bytes())
            || info.st_dev != self.device
            || info.st_dev != before.st_dev
            || info.st_ino != before.st_ino
            || fstatfs(&file).map_err(|_| DENIED)?.f_flags & MNT_LOCAL == 0
            || info.st_uid != rustix::process::geteuid().as_raw()
            || info.st_mode & 0o7777 != if folder { 0o700 } else { 0o600 }
            || (!folder && info.st_nlink != 1)
        {
            return Err(DENIED.into());
        }
        self.hash.update(info.st_ino.to_be_bytes());
        self.hash.update(info.st_birthtime.to_be_bytes());
        self.hash.update(info.st_birthtime_nsec.to_be_bytes());
        Ok(file)
    }

    fn directory(&mut self, parent: &File, name: &str) -> Result<File, String> {
        self.child(parent, name, true)
    }

    fn bytes(&mut self, parent: &File, name: &str, limit: usize) -> Result<Vec<u8>, String> {
        let mut data = Vec::new();
        self.child(parent, name, false)?
            .take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| DENIED)?;
        if data.is_empty() || data.len() > limit || data.contains(&0) {
            return Err(DENIED.into());
        }
        self.hash.update(Sha256::digest(&data));
        Ok(data)
    }
}

fn external(path: &Path) -> Result<File, String> {
    if !path.is_absolute()
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        || path
            .to_str()
            .is_none_or(|s| s.contains(':') || s.chars().any(char::is_control))
        || path.components().any(|c| c == Component::ParentDir)
    {
        return Err(DENIED.into());
    }
    let mut dir =
        File::from(open("/", READ | OFlags::DIRECTORY, Mode::empty()).map_err(|_| DENIED)?);
    for name in path.iter().skip(1) {
        dir = openat(&dir, name, READ | OFlags::DIRECTORY, Mode::empty())
            .map_err(|_| DENIED)?
            .into();
        let info = fstat(&dir).map_err(|_| DENIED)?;
        let sticky = info.st_uid == 0 && info.st_mode & 0o1000 != 0;
        if fstatfs(&dir).map_err(|_| DENIED)?.f_flags & MNT_LOCAL == 0
            || (info.st_uid != 0 && info.st_uid != rustix::process::geteuid().as_raw())
            || (!sticky && info.st_mode & 0o022 != 0)
            || name.eq_ignore_ascii_case(".git")
            || name.eq_ignore_ascii_case(".idea")
            || !absent(&dir, ".git")?
            || !absent(&dir, ".idea")?
            || (!absent(&dir, "HEAD")? && !absent(&dir, "objects")?)
        {
            return Err(DENIED.into());
        }
    }
    if getpath(&dir).map_err(|_| DENIED)?.to_bytes() != path.as_os_str().as_encoded_bytes() {
        return Err(DENIED.into());
    }
    Ok(dir)
}

fn inspect(profile: &Path, https: bool, fresh: bool) -> Result<[u8; 32], String> {
    let base = profile.parent().ok_or(DENIED)?;
    let prefix = base.parent().ok_or(DENIED)?;
    let name = base.file_name().and_then(|s| s.to_str()).ok_or(DENIED)?;
    if profile.as_os_str() != base.join("profile").as_os_str()
        || !prefix.ends_with("fetch-lab/organizer/v1")
        || !name.strip_prefix("local-fetch-").is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        })
    {
        return Err(DENIED.into());
    }
    let mut dir = external(prefix.ancestors().nth(3).ok_or(DENIED)?)?;
    let device = fstat(&dir).map_err(|_| DENIED)?.st_dev;
    let mut grant = Envelope {
        device,
        hash: Sha256::new(),
    };
    grant.hash.update(device.to_be_bytes());
    for part in ["fetch-lab", "organizer", "v1", name] {
        dir = grant.directory(&dir, part)?;
        if !absent(&dir, ".git")?
            || !absent(&dir, ".idea")?
            || (!absent(&dir, "HEAD")? && !absent(&dir, "objects")?)
        {
            return Err(DENIED.into());
        }
    }
    if getpath(&dir).map_err(|_| DENIED)?.to_bytes() != base.as_os_str().as_encoded_bytes()
        || grant.bytes(&dir, "fetch-v1", 2)? != b"1\n"
    {
        return Err(DENIED.into());
    }
    for name in ["profile", "state", "home", "scratch"] {
        let folder = grant.directory(&dir, name)?;
        if fresh || name == "home" {
            contains_only(&folder, &[])?;
        }
    }
    if https {
        let tls = grant.directory(&dir, "tls")?;
        grant.bytes(&tls, "ca.pem", 2 * 1024 * 1024)?;
    } else if !absent(&dir, "tls")? {
        return Err(DENIED.into());
    }
    let repos = grant.directory(&dir, "repos")?;
    contains_only(
        &repos,
        &[
            "atlas",
            "comet",
            "beacon",
            "Atlas Review",
            "remotes",
            ".home",
            "expected.json",
            ".https-fixture.json",
        ],
    )?;
    let remotes = grant.directory(&repos, "remotes")?;
    contains_only(&remotes, &["atlas.git", "comet.git", "beacon.git"])?;
    for name in FAMILIES {
        let checkout = grant.directory(&repos, name)?;
        let common = grant.directory(&checkout, ".git")?;
        grant.directory(&remotes, &format!("{name}.git"))?;
        if name == "atlas" {
            let linked = grant.directory(&repos, "Atlas Review")?;
            let worktrees = grant.directory(&common, "worktrees")?;
            contains_only(&worktrees, &["Atlas-Review"])?;
            let admin = grant.directory(&worktrees, "Atlas-Review")?;
            let root = base.join("repos");
            if grant.bytes(&linked, ".git", 4096)?
                != format!(
                    "gitdir: {}/atlas/.git/worktrees/Atlas-Review\n",
                    root.display()
                )
                .as_bytes()
                || grant.bytes(&admin, "gitdir", 4096)?
                    != format!("{}/Atlas Review/.git\n", root.display()).as_bytes()
                || grant.bytes(&admin, "commondir", 32)? != b"../..\n"
            {
                return Err(DENIED.into());
            }
        } else if !absent(&common, "worktrees")? {
            return Err(DENIED.into());
        }
    }
    Ok(grant.hash.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{symlink, DirBuilderExt, PermissionsExt},
    };

    fn private(path: &Path, bytes: &[u8]) {
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn lab(temp: &tempfile::TempDir) -> PathBuf {
        let base = temp
            .path()
            .canonicalize()
            .unwrap()
            .join("fetch-lab/organizer/v1/local-fetch-test");
        let admin = "repos/atlas/.git/worktrees/Atlas-Review";
        for name in [
            "profile",
            "home",
            "scratch",
            "state",
            "repos/Atlas Review",
            admin,
            "repos/beacon/.git",
            "repos/comet/.git",
            "repos/remotes/atlas.git",
            "repos/remotes/beacon.git",
            "repos/remotes/comet.git",
        ] {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(base.join(name))
                .unwrap();
        }
        private(&base.join("fetch-v1"), b"1\n");
        let link = base.join("repos/Atlas Review/.git");
        let target = base.join(admin);
        private(&link, format!("gitdir: {}\n", target.display()).as_bytes());
        private(
            &target.join("gitdir"),
            format!("{}\n", link.display()).as_bytes(),
        );
        private(&target.join("commondir"), b"../..\n");
        base
    }

    #[test]
    fn exact_loopback_pair_and_native_destinations_only() {
        let base = Path::new("/lab");
        let ca = Some(base.join("tls/ca.pem").into_os_string());
        let url = "https://127.0.0.1:65535";
        let origin = endpoint(base, Some(url.into()), ca.clone()).unwrap();
        assert_eq!(origin.as_deref(), Some(url));
        assert!(endpoint(base, None, ca.clone()).is_err());
        assert!(endpoint(base, Some(url.into()), None).is_err());
        assert!(endpoint(base, Some(url.into()), Some("/lab/ca.pem".into())).is_err());
        for invalid in [
            "https://127.0.0.1:",
            "https://127.0.0.1:0",
            "https://127.0.0.1:01",
            "https://127.0.0.1:65536",
            "https://127.0.0.1:443/",
            "https://localhost:443",
            "https://other@127.0.0.1:443",
            "http://127.0.0.1:443",
            "https://example.invalid:443",
        ] {
            assert!(endpoint(base, Some(invalid.into()), ca.clone()).is_err());
        }
        let mut fixture = Fixture {
            root: base.join("repos"),
            origin,
            witness: [0; 32],
        };
        assert_eq!(
            fixture.destination("atlas").unwrap(),
            format!("{url}/atlas.git")
        );
        fixture.origin = None;
        assert_eq!(
            fixture.destination("comet").unwrap(),
            "/lab/repos/remotes/comet.git"
        );
        for name in ["Atlas Review", "ATLAS", "other", "../beacon", "atlas.git"] {
            assert!(fixture.destination(name).is_err());
        }
    }

    #[test]
    fn fresh_profile_required_and_sibling_substitution_refused() {
        let temp = tempfile::tempdir().unwrap();
        let base = lab(&temp);
        let profile = base.join("profile");
        let first = inspect(&profile, false, true).unwrap();
        private(&profile.join("workspace.json"), b"{}");
        assert!(inspect(&profile, false, true).is_err());
        assert_eq!(inspect(&profile, false, false).unwrap(), first);
        let remote = base.join("repos/remotes/atlas.git");
        fs::rename(&remote, base.join("old")).unwrap();
        fs::DirBuilder::new().mode(0o700).create(&remote).unwrap();
        assert_ne!(inspect(&profile, false, false).unwrap(), first);
        fs::rename(&remote, base.join("new")).unwrap();
        symlink(base.join("old"), &remote).unwrap();
        assert!(inspect(&profile, false, false).is_err());
    }

    #[test]
    fn ca_bytes_bound_and_linked_reciprocal_pointer_required() {
        let temp = tempfile::tempdir().unwrap();
        let base = lab(&temp);
        let profile = base.join("profile");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(base.join("tls"))
            .unwrap();
        let ca = base.join("tls/ca.pem");
        private(&ca, b"test anchor");
        let first = inspect(&profile, true, true).unwrap();
        assert!(inspect(&profile, false, true).is_err());
        private(&ca, b"other value");
        assert_ne!(inspect(&profile, true, false).unwrap(), first);
        private(
            &base.join("repos/atlas/.git/worktrees/Atlas-Review/gitdir"),
            b"wrong\n",
        );
        assert!(inspect(&profile, true, false).is_err());
    }

    #[test]
    fn private_marker_and_empty_git_home_required() {
        let temp = tempfile::tempdir().unwrap();
        let base = lab(&temp);
        let profile = base.join("profile");
        let marker = base.join("fetch-v1");
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(inspect(&profile, false, true).is_err());
        private(&marker, b"1\n");
        assert!(inspect(&profile, false, true).is_ok());
        private(&base.join("home/.gitconfig"), b"");
        assert!(inspect(&profile, false, false).is_err());
    }
}
