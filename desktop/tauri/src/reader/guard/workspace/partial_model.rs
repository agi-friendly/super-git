//! Synthetic-only model: selected checkout failure is fatal, supplemental
//! endpoint failures are inert observations. No Git invocation or authority.
use super::*;
use rustix::fs::{
    fstat, fstatfs, getpath, open, openat, statat, AtFlags, FileType, Mode, OFlags, Stat,
};
use rustix::io::Errno;
use std::os::fd::OwnedFd;

const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);
const MAX_DEPTH: usize = 32;
const MNT_LOCAL: u32 = 0x1000;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Endpoint {
    MetadataVerified,
    MissingDirectory,
    MissingMarker,
    Unverified,
}

#[derive(Debug, PartialEq, Eq)]
struct Observation {
    endpoint: Endpoint,
    witness: String,
}

#[derive(Debug, PartialEq, Eq)]
struct Review {
    selected: Observation,
    supplemental: BTreeMap<PathBuf, Observation>,
    metadata: String,
}

fn stamp(hash: &mut Sha256, st: &Stat) {
    hash.update(st.st_dev.to_be_bytes());
    hash.update(st.st_ino.to_be_bytes());
    hash.update(st.st_birthtime.to_be_bytes());
    hash.update(st.st_birthtime_nsec.to_be_bytes());
    hash.update(st.st_ctime.to_be_bytes());
    hash.update(st.st_ctime_nsec.to_be_bytes());
}

fn exact_fd(fd: &OwnedFd, path: &Path, device: i32) -> Option<Stat> {
    let st = fstat(fd).ok()?;
    if st.st_dev != device
        || fstatfs(fd).ok()?.f_flags & MNT_LOCAL == 0
        || getpath(fd).ok()?.to_bytes() != path.as_os_str().as_encoded_bytes()
    {
        return None;
    }
    Some(st)
}

// Root is the canonical, private tempfile directory provided by the test,
// not an arbitrary parent inferred from a sibling's admin pointer.
fn probe(root: &Path, path: &Path, admin: &Path, common: &Path) -> Observation {
    let mut hash = Sha256::new();
    hash.update(b"super-git.partial-family.test.v1\0");
    feed(&mut hash, path.as_os_str().as_encoded_bytes());
    let endpoint = observe(root, path, admin, common, &mut hash).unwrap_or(Endpoint::Unverified);
    Observation {
        endpoint,
        witness: format!("{:x}", hash.finalize()),
    }
}

fn observe(
    root: &Path,
    target: &Path,
    admin: &Path,
    common: &Path,
    hash: &mut Sha256,
) -> Option<Endpoint> {
    let relative = target.strip_prefix(root).ok()?;
    if relative.as_os_str().is_empty()
        || relative.components().count() > MAX_DEPTH
        || target.components().collect::<PathBuf>().as_os_str() != target.as_os_str()
        || relative.components().any(|p| {
            !matches!(p, Component::Normal(n) if !n.eq_ignore_ascii_case(".git") && n.to_str().is_some_and(|s| !s.contains(':') && !s.chars().any(char::is_control)))
        })
    {
        return None;
    }
    let root_fd = open(root, DIR, Mode::empty()).ok()?;
    let device = fstat(&root_fd).ok()?.st_dev;
    let mut fd = root_fd;
    let mut path = root.to_owned();
    for part in relative.iter() {
        stamp(hash, &exact_fd(&fd, &path, device)?);
        feed(hash, part.as_encoded_bytes());
        let entry = match statat(&fd, part, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Some(Endpoint::MissingDirectory),
            Err(_) => return None,
            Ok(st) if FileType::from_raw_mode(st.st_mode) == FileType::Directory => st,
            Ok(_) => return None,
        };
        let next = openat(&fd, part, DIR, Mode::empty()).ok()?;
        path.push(part);
        let opened = exact_fd(&next, &path, device)?;
        if entry.st_ino != opened.st_ino || entry.st_dev != opened.st_dev {
            return None;
        }
        fd = next;
    }
    stamp(hash, &exact_fd(&fd, &path, device)?);
    let marker = match statat(&fd, ".git", AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => return Some(Endpoint::MissingMarker),
        Err(_) => return None,
        Ok(st) => st,
    };
    stamp(hash, &marker);
    if admin == common {
        let opened = openat(&fd, ".git", DIR, Mode::empty()).ok()?;
        let st = exact_fd(&opened, common, device)?;
        return (st.st_ino == marker.st_ino && st.st_dev == marker.st_dev)
            .then_some(Endpoint::MetadataVerified);
    }
    if FileType::from_raw_mode(marker.st_mode) != FileType::RegularFile
        || marker.st_nlink != 1
        || marker.st_size < 0
        || marker.st_size as usize > MAX_CONFIG
    {
        return None;
    }
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let opened = openat(&fd, ".git", flags, Mode::empty()).ok()?;
    let st = exact_fd(&opened, &path.join(".git"), device)?;
    if st.st_ino != marker.st_ino
        || st.st_dev != marker.st_dev
        || st.st_nlink != 1
        || st.st_size != marker.st_size
        || FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
    {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::from(opened)
        .take(MAX_CONFIG as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() != st.st_size as usize
        || pointer(&path, &bytes, "gitdir: ", Some(root)).ok()? != admin
    {
        return None;
    }
    feed(hash, &bytes);
    Some(Endpoint::MetadataVerified)
}

// Use the current Layout parser for shared admin metadata, never relax its
// malformed/duplicate or scope refusals. This model therefore excludes
// outside-scope admin pointers rather than classifying their endpoints.
// No Git process, HEAD history, status, profile or writer is opened.
fn review(root: &Path, selected: &Path) -> Check<Review> {
    let layout = Layout::inspect(selected, None, None, true, Some(root))?;
    let mut selected_row = None;
    let mut supplemental = BTreeMap::new();
    let mut parents = Vec::new();
    for (admin, path) in &layout.paths {
        let parent = parent(path)?;
        if !parents.contains(&parent) {
            parents.push(parent);
            if parents.len() > 32 {
                return Err(TOO_MANY);
            }
        }
        let observation = probe(root, path, admin, &layout.common);
        if *admin == layout.selected_admin {
            if observation.endpoint != Endpoint::MetadataVerified {
                return Err(CHANGED);
            }
            selected_row = Some(observation);
        } else {
            supplemental.insert(admin.clone(), observation);
        }
    }
    Ok(Review {
        selected: selected_row.ok_or(CHANGED)?,
        supplemental,
        metadata: format!("{:x}", layout.shared.finalize()),
    })
}

fn recheck(root: &Path, selected: &Path, expected: &Review) -> Check<()> {
    if review(root, selected)? != *expected {
        return Err(CHANGED);
    }
    Ok(())
}

struct Fixture {
    _scratch: tempfile::TempDir,
    root: PathBuf,
    main: PathBuf,
    admin: PathBuf,
    healthy: PathBuf,
    missing: PathBuf,
    missing_marker: PathBuf,
    moved: PathBuf,
    redirected: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let main = root.join("main");
        let admin = main.join(".git/worktrees");
        let healthy = root.join("healthy");
        let missing = root.join("missing-parent/child");
        let missing_marker = root.join("empty");
        let moved = root.join("moved");
        let redirected = root.join("redirected");
        for name in ["objects", "refs", "worktrees"] {
            fs::create_dir_all(main.join(".git").join(name)).unwrap();
        }
        fs::write(main.join(".git/config"), b"[core]\n bare = false\n").unwrap();
        for (slot, endpoint) in [
            ("healthy", &healthy),
            ("missing", &missing),
            ("empty", &missing_marker),
            ("moved", &moved),
            ("redirected", &redirected),
        ] {
            let dir = admin.join(slot);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("commondir"), b"../..\n").unwrap();
            fs::write(
                dir.join("gitdir"),
                format!("{}\n", endpoint.join(".git").display()),
            )
            .unwrap();
        }
        for (slot, endpoint) in [("healthy", &healthy), ("moved", &moved)] {
            fs::create_dir(endpoint).unwrap();
            fs::write(
                endpoint.join(".git"),
                format!("gitdir: {}\n", admin.join(slot).display()),
            )
            .unwrap();
        }
        fs::rename(&moved, root.join("parked")).unwrap();
        fs::create_dir(&missing_marker).unwrap();
        std::os::unix::fs::symlink(&healthy, &redirected).unwrap();
        Self {
            _scratch: scratch,
            root,
            main,
            admin,
            healthy,
            missing,
            missing_marker,
            moved,
            redirected,
        }
    }

    fn status(&self, result: &Review, slot: &str) -> Endpoint {
        result.supplemental[&self.admin.join(slot)].endpoint.clone()
    }
}

#[test]
fn selected_main_and_healthy_sibling_remain_metadata_only() {
    let f = Fixture::new();
    let result = review(&f.root, &f.main).unwrap();
    assert_eq!(result.selected.endpoint, Endpoint::MetadataVerified);
    assert_eq!(f.status(&result, "healthy"), Endpoint::MetadataVerified);
    assert_eq!(f.status(&result, "missing"), Endpoint::MissingDirectory);
    assert_eq!(f.status(&result, "empty"), Endpoint::MissingMarker);
    assert_eq!(f.status(&result, "moved"), Endpoint::MissingDirectory);
    assert_eq!(f.status(&result, "redirected"), Endpoint::Unverified);
    assert_eq!(recheck(&f.root, &f.main, &result), Ok(()));
    // Existing ordinary read remains strict.
    assert!(Layout::inspect(&f.main, None, None, true, Some(&f.root))
        .unwrap()
        .validate_endpoints()
        .is_err());
}

#[test]
fn reappearance_and_moved_replacement_require_new_observation() {
    let f = Fixture::new();
    let old = review(&f.root, &f.main).unwrap();
    fs::create_dir_all(&f.missing).unwrap();
    assert_eq!(recheck(&f.root, &f.main, &old), Err(CHANGED));
    let next = review(&f.root, &f.main).unwrap();
    assert_eq!(f.status(&next, "missing"), Endpoint::MissingMarker);

    fs::rename(f.root.join("parked"), &f.moved).unwrap();
    assert_eq!(recheck(&f.root, &f.main, &next), Err(CHANGED));
    let current = review(&f.root, &f.main).unwrap();
    assert_eq!(f.status(&current, "moved"), Endpoint::MetadataVerified);
    // No registration occurs; a fresh metadata review is not approval.
    fs::write(
        f.moved.join(".git"),
        b"gitdir: ../unrelated/.git/worktrees/other\n",
    )
    .unwrap();
    assert_eq!(recheck(&f.root, &f.main, &current), Err(CHANGED));
    assert_eq!(
        f.status(&review(&f.root, &f.main).unwrap(), "moved"),
        Endpoint::Unverified
    );
}

#[test]
fn selected_unverified_is_fatal_and_supplemental_alias_is_never_followed() {
    let f = Fixture::new();
    for endpoint in [&f.missing, &f.missing_marker, &f.moved, &f.redirected] {
        assert!(review(&f.root, endpoint).is_err());
    }
    fs::write(
        f.healthy.join(".git"),
        b"gitdir: ../unrelated/.git/worktrees/other\n",
    )
    .unwrap();
    assert!(review(&f.root, &f.healthy).is_err());
    assert_eq!(
        f.status(&review(&f.root, &f.main).unwrap(), "healthy"),
        Endpoint::Unverified
    );
    fs::write(
        f.admin.join("healthy/gitdir"),
        b"/unapproved-absolute/.git\n",
    )
    .unwrap();
    assert!(review(&f.root, &f.main).is_err());
}

#[test]
fn admin_roster_and_config_changes_invalidate_snapshot() {
    let f = Fixture::new();
    let old = review(&f.root, &f.main).unwrap();
    fs::write(f.main.join(".git/config"), b"[core]\n bare=false\n").unwrap();
    assert_eq!(recheck(&f.root, &f.main, &old), Err(CHANGED));
    let next = review(&f.root, &f.main).unwrap();
    fs::write(
        f.admin.join("missing/gitdir"),
        format!("{}\n", f.moved.join(".git").display()),
    )
    .unwrap();
    // Duplicate endpoint is a shared metadata fault, not a warning.
    assert!(review(&f.root, &f.main).is_err());
    assert!(recheck(&f.root, &f.main, &next).is_err());
}
