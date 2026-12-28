//! A checkout cannot grant new paths by editing its index, trees or config.
//! Only compiled example names are opened, and all Git decoding is in memory.
use super::data::{self, Change, Files};
use super::decode;
use super::platform::{require, Entry};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

pub struct Observation {
    pub id: [u8; 32],
    pub head: String,
    #[cfg(feature = "organizer-changes")]
    pub commit: String,
    pub changes: Vec<Change>,
    _held: Vec<Entry>,
}

fn inventory(dir: &Path, names: &BTreeSet<&str>) -> io::Result<()> {
    // A Windows directory hold blocks rename, but not child insertion.
    // Never descend into an unexpected entry, even to decide its type.
    let mut remaining = names.clone();
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name();
        require(name.to_str().is_some_and(|s| remaining.remove(s)))?;
    }
    require(remaining.is_empty())
}

fn path(root: &Path, key: &str) -> PathBuf {
    // Verbatim NT paths do not interpret '/' as a native separator.
    key.split('/')
        .filter(|s| !s.is_empty())
        .fold(root.to_owned(), |p, s| p.join(s))
}

pub fn read(root: &Path) -> io::Result<Observation> {
    let mut folders = BTreeMap::<&str, BTreeSet<&str>>::new();
    let mut leaves = BTreeMap::new();
    for line in include_str!("fixture.txt").lines() {
        let (digest, key) = line.split_once(' ').expect("checked-in sample descriptor");
        require(leaves.insert(key, digest).is_none())?;
        let mut part = key;
        loop {
            let (parent, name) = part.rsplit_once('/').unwrap_or(("", part));
            require(!matches!(name, "" | "." | "..") && !name.contains([':', '\\']))?;
            folders.entry(parent).or_default().insert(name);
            if parent.is_empty() {
                break;
            }
            part = parent;
        }
    }
    let mut held = Vec::new();
    let mut stamp = Sha256::new();
    stamp.update(b"super-git.changes-practice.v1\0");
    stamp.update(root.as_os_str().as_encoded_bytes());
    for (key, names) in &folders {
        let dir = path(root, key);
        let entry = Entry::open(&dir, true)?;
        inventory(&dir, names)?;
        stamp.update(entry.stamp());
        held.push(entry);
    }
    let mut files = Files::new();
    for (key, digest) in leaves {
        let entry = Entry::open(&path(root, key), false)?;
        let data = entry.bytes()?;
        let hash = Sha256::digest(&data);
        // Loose compression may differ across platforms. The decoder
        // validates the complete stream, Git type, length and object ID.
        if digest == "object" {
            require(key.starts_with(".git/objects/"))?;
        } else {
            require(format!("{hash:x}") == digest)?;
        }
        stamp.update(entry.stamp());
        stamp.update(hash);
        files.insert(key.to_owned(), data);
        held.push(entry);
    }
    let contents = decode::decode(&files).map_err(io::Error::other)?;
    let changes = data::compare(&contents.committed, &contents.staged, &contents.working)
        .map_err(io::Error::other)?;
    require(changes.len() == 8)?;
    for (key, names) in &folders {
        inventory(&path(root, key), names)?;
    }
    Ok(Observation {
        id: stamp.finalize().into(),
        head: contents.head,
        #[cfg(feature = "organizer-changes")]
        commit: contents.commit,
        changes,
        _held: held,
    })
}
