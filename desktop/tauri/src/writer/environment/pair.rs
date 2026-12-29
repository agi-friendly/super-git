//! The fixture issuer binds both profiles and both example checkouts.
//! Neither a second directory nor a valid single-profile marker opts in.
use super::{settings, DENIED};
use rustix::fs::{fstat, getpath, openat, statat, AtFlags, FileType, Mode, OFlags};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    TestPair,
    Stage,
}

#[derive(PartialEq, Eq)]
pub(super) struct Binding {
    pub(super) role: Role,
    pub(super) seal: [u8; 32],
}

fn prefix(check: bool) -> &'static str {
    if check {
        "workspace-check-writer-"
    } else {
        "local-writer-"
    }
}

fn valid_id(random: &str) -> bool {
    random.len() == 8
        && random
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(super) fn role(name: &str, check: bool) -> Result<Option<Role>, String> {
    if let Some(random) = name
        .strip_prefix(prefix(check))
        .and_then(|s| s.strip_prefix("stage-"))
    {
        if !valid_id(random) {
            return Err(DENIED.into());
        }
        return Ok(Some(Role::Stage));
    }
    Ok(classify(name, check, cfg!(test))?.then_some(Role::TestPair))
}

// Keep the original cancellation-only P fixture distinct from Stage.
// Neither reserved namespace may fall through to a single-profile grant.
fn classify(name: &str, check: bool, native_test: bool) -> Result<bool, String> {
    if !check && name == "local-writer" {
        return Ok(false);
    }
    let suffix = name.strip_prefix(prefix(check)).ok_or(DENIED)?;
    let Some(random) = suffix.strip_prefix("paired-") else {
        if suffix.split('-').next().is_some_and(|part| {
            part.eq_ignore_ascii_case("paired") || part.eq_ignore_ascii_case("stage")
        }) {
            return Err(DENIED.into());
        }
        return Ok(false);
    };
    if (!check && !native_test) || !valid_id(random) {
        return Err(DENIED.into());
    }
    Ok(true)
}

fn bind(
    hash: &mut Sha256,
    file: &File,
    path: &Path,
    device: i32,
    mode: u16,
) -> Result<u64, String> {
    let info = fstat(file).map_err(|_| DENIED)?;
    if info.st_dev != device
        || info.st_uid != rustix::process::geteuid().as_raw()
        || info.st_mode & 0o7777 != mode
        || getpath(file).map_err(|_| DENIED)?.to_bytes() != path.as_os_str().as_encoded_bytes()
    {
        return Err(DENIED.into());
    }
    // The two bootstrap files append "opened" independently. Their
    // identity is stable across this append, unlike size and change time.
    hash.update(format!(
        "{}:{}:{}\n",
        device, info.st_ino, info.st_birthtime
    ));
    Ok(info.st_ino)
}

pub(super) fn verify(base: &Path, role: Role) -> Result<Binding, String> {
    let root = settings::hold_local(base)?;
    let device = fstat(&root).map_err(|_| DENIED)?.st_dev;
    let (seed, tag) = match role {
        Role::TestPair => (b"writer-pair.v1\0".as_slice(), b"P\n"),
        Role::Stage => (b"writer-stage.v1\0".as_slice(), b"S\n"),
    };
    let mut hash = Sha256::new();
    hash.update(seed);
    hash.update(base.as_os_str().as_encoded_bytes());
    hash.update([0]);
    bind(&mut hash, &root, base, device, 0o700)?;
    let mut directory = |name: &str| {
        let path = base.join(name);
        bind(
            &mut hash,
            &settings::hold_local(&path)?,
            &path,
            device,
            0o700,
        )
    };
    directory("home")?;
    directory("xdg")?;
    let profile = directory("profile")?;
    let peer = directory("peer")?;
    directory("repos")?;
    for name in ["Atlas", "Garden"] {
        directory(&format!("repos/{name}"))?;
        directory(&format!("repos/{name}/.git"))?;
    }

    let mut marker = |name: &str, mode| {
        let before = statat(&root, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| DENIED)?;
        if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile
            || before.st_nlink != 1
            || !(1..=64).contains(&before.st_size)
        {
            return Err(DENIED.to_owned());
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(openat(&root, name, flags, Mode::empty()).map_err(|_| DENIED)?);
        let inode = bind(&mut hash, &file, &base.join(name), device, mode)?;
        let mut bytes = Vec::new();
        (&file)
            .take(65)
            .read_to_end(&mut bytes)
            .map_err(|_| DENIED)?;
        let after = fstat(&file).map_err(|_| DENIED)?;
        if inode != before.st_ino
            || before.st_dev != device
            || after.st_nlink != 1
            || after.st_size != bytes.len() as i64
            || (before.st_ctime, before.st_ctime_nsec) != (after.st_ctime, after.st_ctime_nsec)
        {
            return Err(DENIED.to_owned());
        }
        Ok(bytes)
    };
    if marker("writer-v1", 0o600)? != tag {
        return Err(DENIED.into());
    }
    for (name, inode) in [("profile-v1", profile), ("peer-v1", peer)] {
        let bytes = marker(name, 0o600)?;
        if bytes != format!("{inode}\n").as_bytes()
            && bytes != format!("{inode}\nopened\n").as_bytes()
        {
            return Err(DENIED.into());
        }
    }
    let expected = marker("pair-v1", 0o400)?;
    let seal: [u8; 32] = hash.finalize().into();
    if expected != seal {
        return Err(DENIED.into());
    }
    Ok(Binding { role, seal })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paired_release_requires_the_hidden_check_and_a_matching_prefix() {
        for check in [false, true] {
            assert!(classify("local-writer-paired-abc12345", check, false).is_err());
            assert!(
                classify("workspace-check-writer-paired-abc12345", check, false).is_ok_and(|v| v)
                    == check
            );
        }
        assert_eq!(
            classify("local-writer-paired-abc12345", false, true),
            Ok(true)
        );
        for suffix in [
            "paired",
            "Paired-abc12345",
            "paired-abcdef",
            "paired-abcdefgh-",
            "paired-ABC12345",
        ] {
            assert!(classify(&format!("workspace-check-writer-{suffix}"), true, false).is_err());
        }
        assert_eq!(classify("local-writer", false, false), Ok(false));
    }

    #[test]
    fn stage_trial_reserves_its_own_exact_visible_and_hidden_names() {
        for (base, check) in [("local-writer-", false), ("workspace-check-writer-", true)] {
            let valid = format!("{base}stage-a_123456");
            assert_eq!(role(&valid, check), Ok(Some(Role::Stage)));
            assert!(role(&valid, !check).is_err());
            // Even a valid Stage name cannot enter the legacy grant path.
            assert!(classify(&valid, check, false).is_err());
            for suffix in [
                "stage",
                "Stage-abc12345",
                "stage-",
                "stage-abc1234",
                "stage-abc123456",
                "stage-abC12345",
                "stage-abc.1234",
                "stage-abc12345-",
            ] {
                assert!(role(&format!("{base}{suffix}"), check).is_err());
            }
        }
        assert_eq!(role("local-writer", false), Ok(None));
        assert_eq!(role("local-writer-abc12345", false), Ok(None));
        assert_eq!(
            role("workspace-check-writer-paired-abc12345", true),
            Ok(Some(Role::TestPair))
        );
    }
}
