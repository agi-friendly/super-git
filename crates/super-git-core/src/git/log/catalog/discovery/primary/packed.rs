//! Packed heads are integrity inputs for the private store, never Git arguments.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;

use rustix::fs::{getpath, openat, statat, AtFlags, FileType, Mode, OFlags};
use rustix::io::Errno;
use sha2::Sha256;

use super::super::FILE_LIMIT;
use super::{component, evidence, oid, Check, Folder, CHANGED, HEAD, LIMIT, MARKER};

const NAME: &str = "packed-refs";
const HEADER: &str = "# pack-refs with: peeled fully-peeled sorted \n";

/// The caller checks the lock, collects all loose heads first, resolves HEAD
/// exactly and repeats the observation after privately verifying every tip.
pub(super) fn merge(
    common: &Folder,
    tips: &mut BTreeMap<String, String>,
    proof: &mut Sha256,
) -> Check<()> {
    let Some(bytes) = read(common)? else {
        return Ok(());
    };
    let mut combined = tips.clone();
    parse(&bytes, &mut combined)?;
    evidence(proof, NAME.as_bytes());
    evidence(proof, bytes.as_bytes());
    *tips = combined;
    Ok(())
}

// Open only the fixed entry relative to the already-held common directory.
// No name taken from the packed file is ever resolved on disk.
fn read(common: &Folder) -> Check<Option<String>> {
    let stamp = common.stamp()?;
    let before = match statat(&common.file, NAME, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(info) => info,
        Err(Errno::NOENT) => return Ok(None),
        Err(_) => return Err(MARKER),
    };
    if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile || before.st_nlink != 1 {
        return Err(MARKER);
    }
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = File::from(openat(&common.file, NAME, flags, Mode::empty()).map_err(|_| MARKER)?);
    let info = file.metadata().map_err(|_| MARKER)?;
    if !info.is_file()
        || info.nlink() != 1
        || info.dev() != common.device
        || info.ino() != before.st_ino
        || getpath(&file).map_err(|_| CHANGED)?.to_bytes()
            != common.path.join(NAME).as_os_str().as_encoded_bytes()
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
        || common.stamp()? != stamp
    {
        return Err(CHANGED);
    }
    Ok(Some(bytes))
}

fn parse(bytes: &str, tips: &mut BTreeMap<String, String>) -> Check<()> {
    // split_terminator preserves CR and extra blank lines. Accept only the
    // sorted local-head format emitted by Git, with no tag or peeled records.
    let records = bytes.strip_prefix(HEADER).ok_or(HEAD)?;
    if !records.ends_with('\n') {
        return Err(HEAD);
    }
    let mut previous = "";
    for record in records.split_terminator('\n') {
        let (id, name) = record.split_once(" refs/heads/").ok_or(HEAD)?;
        if !oid(id) || name <= previous || tips.contains_key(name) {
            return Err(HEAD);
        }
        if tips.len() >= 512 {
            return Err(LIMIT);
        }
        tips.insert(name.to_owned(), id.to_owned());
        previous = name;
    }
    check_names(tips)
}

fn check_names(tips: &BTreeMap<String, String>) -> Check<()> {
    // Refuse ambiguous spellings of branches *and* their parent directories.
    // ASCII keeps this mixed store independent of filesystem Unicode folding.
    let mut spellings = BTreeMap::new();
    for name in tips.keys() {
        if !name.is_ascii()
            || name.len() > 512
            || name.starts_with('-')
            || name.eq_ignore_ascii_case("HEAD")
            || name.split('/').count() > 17
            || !name
                .split('/')
                .all(|part| part.len() <= 255 && component(part))
        {
            return Err(HEAD);
        }
        let mut prefix = name.as_str();
        loop {
            if spellings
                .insert(prefix.to_ascii_lowercase(), prefix)
                .is_some_and(|old| old != prefix)
            {
                return Err(HEAD);
            }
            let Some((parent, _)) = prefix.rsplit_once('/') else {
                break;
            };
            if tips.contains_key(parent) {
                return Err(HEAD);
            }
            prefix = parent;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;
    use std::fs;
    use std::os::unix::fs::symlink;

    const ID: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn native_sorted_heads_are_bound_even_when_tip_ids_match() {
        let tmp = tempfile::tempdir().unwrap();
        let common = Folder::parent(&tmp.path().canonicalize().unwrap()).unwrap();
        let file = common.path.join(NAME);
        let observe = || {
            let mut tips = BTreeMap::from([("loose".into(), ID.into())]);
            let mut proof = Sha256::new();
            merge(&common, &mut tips, &mut proof).unwrap();
            (tips, proof.finalize())
        };
        assert_eq!(observe().0.len(), 1);
        let format = "# pack-refs with: peeled fully-peeled sorted \n";
        let data = format!("{format}{ID} refs/heads/main\n{ID} refs/heads/topic/one\n");
        fs::write(&file, &data).unwrap();
        let (tips, digest) = observe();
        assert_eq!(tips.len(), 3);
        assert_eq!(tips["topic/one"], ID);
        assert_eq!(observe().1, digest);
        fs::write(file, data.replace("topic/one", "topic/two")).unwrap();
        assert_ne!(observe().1, digest);
    }

    #[test]
    fn unsupported_records_and_ambiguous_names_block_the_entire_store() {
        let valid = format!("{ID} refs/heads/main\n");
        for invalid in [
            valid.clone(),
            format!("{HEADER}{valid}\n"),
            format!("{HEADER}{valid}^{ID}\n"),
            format!("{HEADER}{ID} refs/remotes/origin/main\n"),
            format!("{HEADER}{ID} refs/tags/release\n"),
            format!("{HEADER}{ID} refs/heads/main\r\n"),
            format!("{HEADER}{ID} refs/heads/main"),
            format!("{HEADER}{ID}  refs/heads/main\n"),
            format!("{HEADER}{} refs/heads/main\n", "0".repeat(40)),
            format!("{HEADER}{} refs/heads/main\n", "A".repeat(40)),
            format!("{HEADER}{} refs/heads/main\n", "a".repeat(64)),
            format!("{HEADER}{valid}{valid}"),
            format!("{HEADER}{valid}{ID} refs/heads/earlier\n"),
        ] {
            assert!(parse(&invalid, &mut BTreeMap::new()).is_err());
        }
        for branch in [
            "topic/one",
            "TOPIC/one",
            "topic",
            "topic/one/sub",
            "Topic/two",
            ".git",
            "nested/../topic",
            "bad\0name",
            "one//two",
            "one/two.LOCK",
            "βeta",
            &"x".repeat(256),
            &format!("{}y", "x/".repeat(17)),
        ] {
            let mut tips = BTreeMap::from([("topic/one".to_owned(), ID.to_owned())]);
            assert!(parse(&format!("{HEADER}{ID} refs/heads/{branch}\n"), &mut tips).is_err());
        }
    }

    #[test]
    fn combined_count_and_descriptor_limits_apply_before_publication() {
        let mut tips: BTreeMap<_, _> = (0..511).map(|i| (format!("b{i}"), ID.into())).collect();
        parse(&format!("{HEADER}{ID} refs/heads/main\n"), &mut tips).unwrap();
        assert_eq!(
            parse(&format!("{HEADER}{ID} refs/heads/extra\n"), &mut tips),
            Err(LIMIT)
        );

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let common = Folder::parent(&root).unwrap();
        let other = root.join("other");
        fs::write(&other, format!("{HEADER}{ID} refs/heads/main\n")).unwrap();
        let file = root.join(NAME);
        symlink(&other, &file).unwrap();
        assert!(read(&common).is_err());
        fs::remove_file(&file).unwrap();
        fs::hard_link(&other, &file).unwrap();
        assert!(read(&common).is_err());
        fs::remove_file(&file).unwrap();
        fs::write(&file, vec![b'x'; FILE_LIMIT as usize + 1]).unwrap();
        assert_eq!(read(&common), Err(LIMIT));
    }
}
