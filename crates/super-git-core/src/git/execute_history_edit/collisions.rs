//! Drop may only replace paths already owned by the clean index. Ask the
//! volume about each proposed spelling: Git's byte-wise ignored list cannot
//! tell whether two names differ only in case or Unicode normalization.
use std::collections::HashMap;
use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;

use rustix::fs::{open, openat, statat, AtFlags, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;

use crate::git::command::{Git, GitBytesOutput};
use crate::Result;

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

#[derive(Clone, Copy, PartialEq)]
enum Entry {
    File,
    Link,
    Submodule,
    Directory,
}

type Index<'a> = HashMap<&'a [u8], Entry>;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Cannot verify drop checkout paths.",
    )
}

fn records(output: &GitBytesOutput) -> io::Result<impl Iterator<Item = &[u8]>> {
    if !output.stderr.is_empty() || (!output.stdout.is_empty() && !output.stdout.ends_with(b"\0")) {
        return Err(invalid());
    }
    Ok(output.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()))
}

fn entry(record: &[u8]) -> io::Result<(&[u8], Entry)> {
    let tab = record
        .iter()
        .position(|&b| b == b'\t')
        .ok_or_else(invalid)?;
    let path = &record[tab + 1..];
    if path
        .split(|&b| b == b'/')
        .any(|part| matches!(part, b"" | b"." | b"..") || part.eq_ignore_ascii_case(b".git"))
    {
        return Err(invalid());
    }
    let kind = match record[..tab].split(|&b| b == b' ').next() {
        Some(b"100644" | b"100755") => Entry::File,
        Some(b"120000") => Entry::Link,
        Some(b"160000") => Entry::Submodule,
        _ => return Err(invalid()),
    };
    Ok((path, kind))
}

pub(crate) fn ignored_path_collisions(git: &Git, root: &Path, target: &str) -> Result<Vec<String>> {
    let current = git.run_bytes_in(root, ["ls-files", "--stage", "-z"])?;
    let mut index = Index::new();
    for record in records(&current)? {
        let (path, kind) = entry(record)?;
        if index.insert(path, kind).is_some() {
            return Err(invalid().into());
        }
        for (i, _) in path.iter().enumerate().filter(|(_, b)| **b == b'/') {
            index.insert(&path[..i], Entry::Directory);
        }
    }

    let tree = git.run_bytes_in(root, ["ls-tree", "-r", "-z", target])?;
    // ls-tree is depth-first. Reuse only the open ancestor chain, never
    // resolve through an unchecked symlink or cache across separate gates.
    let mut parents = vec![(
        &[][..],
        open(root, DIRECTORY, Mode::empty()).map_err(io::Error::from)?,
    )];
    let mut collisions = Vec::new();
    for record in records(&tree)? {
        let (path, kind) = entry(record)?;
        if collides(&index, &mut parents, path, kind)? {
            collisions.push(String::from_utf8_lossy(path).into_owned());
        }
    }
    collisions.sort();
    Ok(collisions)
}

fn collides<'a>(
    index: &Index<'_>,
    parents: &mut Vec<(&'a [u8], OwnedFd)>,
    path: &'a [u8],
    target: Entry,
) -> io::Result<bool> {
    loop {
        let (prefix, parent) = parents.last().ok_or_else(invalid)?;
        let Some(rest) = path.strip_prefix(*prefix) else {
            parents.pop();
            continue;
        };
        let name = rest.split(|&b| b == b'/').next().ok_or_else(invalid)?;
        let relative = &path[..prefix.len() + name.len()];
        let leaf = relative == path;
        let stat = match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Ok(false),
            result => result?,
        };
        let tracked = index.get(relative).copied();
        match FileType::from_raw_mode(stat.st_mode) {
            // A tracked file may legitimately turn into a directory. In
            // that case no pre-existing child can occupy the target path.
            FileType::RegularFile => return Ok(tracked != Some(Entry::File)),
            FileType::Symlink => return Ok(!leaf || tracked != Some(Entry::Link)),
            FileType::Directory => {
                if leaf && tracked == Some(Entry::Submodule) && target == Entry::Submodule {
                    return Ok(false);
                }
                let dir = openat(parent, name, DIRECTORY, Mode::empty())?;
                if leaf {
                    return contains_local_files(index, dir, path);
                }
                parents.push((&path[..relative.len() + 1], dir));
            }
            _ => return Ok(true),
        }
    }
}

// A directory becoming a file can contain tracked children that the clean
// checkout will remove. Empty directories are harmless. Stop at the first
// unowned entry and never descend into an untracked directory or submodule.
fn contains_local_files(index: &Index<'_>, dir: OwnedFd, path: &[u8]) -> io::Result<bool> {
    let mut pending = vec![(dir, path.to_vec())];
    while let Some((dir, parent)) = pending.pop() {
        for item in Dir::read_from(&dir)? {
            let item = item?;
            let name = item.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            let child = [parent.as_slice(), b"/", name].concat();
            let stat = statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            match (
                index.get(child.as_slice()),
                FileType::from_raw_mode(stat.st_mode),
            ) {
                (Some(Entry::File), FileType::RegularFile)
                | (Some(Entry::Link), FileType::Symlink) => {}
                (Some(Entry::Directory), FileType::Directory) => {
                    pending.push((openat(&dir, name, DIRECTORY, Mode::empty())?, child));
                }
                _ => return Ok(true),
            }
        }
    }
    Ok(false)
}
