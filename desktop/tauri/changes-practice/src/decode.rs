//! Decode only the sealed practice checkout, without consulting a live
//! index, resolving filesystem names, or letting Git refresh cached stats.
use super::data::Files;
use flate2::{Decompress, FlushDecompress, Status};
use sha1_smol::Sha1;
use super_git_core::git::desktop_index::practice_sha1;

const INVALID: &str = "The practice checkout no longer matches the supported Git layout.";
const BAD_OBJECT: &str = "A required practice object is missing, oversized or invalid.";
const BAD_INDEX: &str = "The practice index is damaged or unsupported.";
const LIMIT: usize = 4096;
const UNTRACKED: &str = "notes/한글 문서.txt";
const COMMIT_SUFFIX: &str = "\nauthor Practice <practice@example.invalid> 1700000000 +0000\n\
    committer Practice <practice@example.invalid> 1700000000 +0000\n\nChanges practice\n";

pub(crate) struct Contents {
    pub head: String,
    #[cfg(feature = "organizer-changes")]
    pub commit: String,
    pub committed: Files,
    pub staged: Files,
    pub working: Files,
}

// Require the original raw names in Git's byte order. A changed spelling,
// duplicate or alias must not become an apparent delete plus an addition.
fn paths(renamed: &'static str) -> [&'static str; 8] {
    [
        renamed,
        "binary.bin",
        "clean.txt",
        "crlf.txt",
        "delete.txt",
        "mixed.txt",
        "staged.txt",
        "unstaged.txt",
    ]
}

pub(crate) fn decode(files: &Files) -> Result<Contents, &'static str> {
    if files.get(".git/HEAD").map(Vec::as_slice) != Some(b"ref: refs/heads/main\n") {
        return Err(INVALID);
    }
    let head = files
        .get(".git/refs/heads/main")
        .and_then(|value| value.strip_suffix(b"\n"))
        .and_then(|value| std::str::from_utf8(value).ok())
        .ok_or(INVALID)?;
    let commit = String::from_utf8(object(files, head, "commit")?).map_err(|_| INVALID)?;
    let tree = commit
        .strip_prefix("tree ")
        .and_then(|value| value.strip_suffix(COMMIT_SUFFIX))
        .ok_or(INVALID)?;
    let committed = tree_files(files, &object(files, tree, "tree")?)?;
    let staged = index_files(files, files.get(".git/index").ok_or(BAD_INDEX)?)?;

    // The sole missing staged path and the sole untracked path are deliberate.
    let mut working = Files::new();
    for (name, bytes) in files {
        if name.starts_with(".git/") {
            continue;
        }
        if bytes.len() > LIMIT
            || name == "delete.txt"
            || (name != UNTRACKED && !staged.contains_key(name))
        {
            return Err(INVALID);
        }
        working.insert(name.clone(), bytes.clone());
    }
    if working.len() != staged.len() {
        return Err(INVALID);
    }
    Ok(Contents {
        head: head.to_owned(),
        #[cfg(feature = "organizer-changes")]
        commit,
        committed,
        staged,
        working,
    })
}

fn object(files: &Files, id: &str, kind: &str) -> Result<Vec<u8>, &'static str> {
    if id.len() != 40 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(BAD_OBJECT);
    }
    let name = format!(".git/objects/{}/{}", &id[..2], &id[2..]);
    let bytes = files
        .get(&name)
        .filter(|b| b.len() <= LIMIT)
        .ok_or(BAD_OBJECT)?;
    // Require the end of one complete zlib stream, including its checksum.
    // A successful partial read or another concatenated stream is insufficient.
    let mut decoder = Decompress::new(true);
    let mut raw = [0; LIMIT + 1];
    let status = decoder
        .decompress(bytes, &mut raw, FlushDecompress::Finish)
        .map_err(|_| BAD_OBJECT)?;
    if status != Status::StreamEnd
        || decoder.total_in() != bytes.len() as u64
        || decoder.total_out() > LIMIT as u64
    {
        return Err(BAD_OBJECT);
    }
    let raw = &raw[..decoder.total_out() as usize];
    let end = raw.iter().position(|&byte| byte == 0).ok_or(BAD_OBJECT)?;
    let body = &raw[end + 1..];
    if &raw[..end] != format!("{kind} {}", body.len()).as_bytes()
        || Sha1::from(raw).digest().to_string() != id
    {
        return Err(BAD_OBJECT);
    }
    Ok(body.to_vec())
}

fn oid(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|&byte| {
            [
                HEX[(byte >> 4) as usize] as char,
                HEX[(byte & 15) as usize] as char,
            ]
        })
        .collect()
}

fn tree_files(files: &Files, mut input: &[u8]) -> Result<Files, &'static str> {
    let mut tree = Files::new();
    for name in paths("before.txt") {
        let prefix = format!("100644 {name}\0");
        input = input.strip_prefix(prefix.as_bytes()).ok_or(INVALID)?;
        let id = input.split_off(..20).ok_or(INVALID)?;
        tree.insert(name.to_owned(), object(files, &oid(id), "blob")?);
    }
    if !input.is_empty() {
        return Err(INVALID);
    }
    Ok(tree)
}

fn index_files(files: &Files, bytes: &[u8]) -> Result<Files, &'static str> {
    let paths = paths("after.txt");
    if !(32..=LIMIT).contains(&bytes.len())
        || !practice_sha1(bytes)
        || !bytes.starts_with(b"DIRC\0\0\0\x02")
        || bytes[8..12] != (paths.len() as u32).to_be_bytes()
    {
        return Err(BAD_INDEX);
    }
    let mut input = &bytes[12..bytes.len() - 20];
    let mut staged = Files::new();
    // Only zero-stat entries are supported, so no cached file identity can
    // substitute for the observed working bytes.
    let mut stat = [0; 40];
    stat[24..28].copy_from_slice(&0o100644_u32.to_be_bytes());
    for name in paths {
        let entry = input.split_off(..62).ok_or(BAD_INDEX)?;
        let padding = 8 - (62 + name.len()) % 8;
        if entry[..40] != stat
            || entry[60..] != (name.len() as u16).to_be_bytes()
            || input.split_off(..name.len()) != Some(name.as_bytes())
            || input
                .split_off(..padding)
                .ok_or(BAD_INDEX)?
                .iter()
                .any(|&b| b != 0)
        {
            return Err(BAD_INDEX);
        }
        staged.insert(
            name.to_owned(),
            object(files, &oid(&entry[40..60]), "blob")?,
        );
    }
    if !input.is_empty() {
        return Err(BAD_INDEX);
    }
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    fn put(files: &mut Files, raw: &[u8]) -> [u8; 20] {
        let digest = Sha1::from(raw).digest();
        let id = digest.to_string();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(raw).unwrap();
        files.insert(
            format!(".git/objects/{}/{}", &id[..2], &id[2..]),
            encoder.finish().unwrap(),
        );
        digest.bytes()
    }

    #[test]
    fn object_requires_exact_type_length_hash_and_one_complete_stream() {
        let mut files = Files::new();
        for raw in [
            b"blob 03\0abc".as_slice(),
            b"tree 3\0abc",
            b"blob 4\0abc",
            b"blob 3abc",
        ] {
            let id = oid(&put(&mut files, raw));
            assert!(object(&files, &id, "blob").is_err());
        }
        let mut large = format!("blob {LIMIT}\0").into_bytes();
        large.extend([0; LIMIT]);
        let id = oid(&put(&mut files, &large));
        assert!(object(&files, &id, "blob").is_err());

        let id = oid(&put(&mut files, b"blob 3\0abc"));
        assert_eq!(object(&files, &id, "blob").unwrap(), b"abc");
        let key = format!(".git/objects/{}/{}", &id[..2], &id[2..]);
        let stream = files.remove(&key).unwrap();
        assert!(object(&files, &id, "blob").is_err());
        for length in 0..stream.len() {
            files.insert(key.clone(), stream[..length].to_vec());
            assert!(object(&files, &id, "blob").is_err());
        }
        files.insert(key.clone(), stream.repeat(2));
        assert!(object(&files, &id, "blob").is_err());
        let mut other = Files::new();
        put(&mut other, b"blob 3\0xyz");
        files.insert(key, other.pop_first().unwrap().1);
        assert!(object(&files, &id, "blob").is_err());
    }

    #[test]
    fn tree_rejects_link_mode_alias_non_utf8_and_extra_entries() {
        let mut files = Files::new();
        let blob = put(&mut files, b"blob 1\0a");
        let mut tree = Vec::new();
        for path in paths("before.txt") {
            tree.extend(format!("100644 {path}\0").as_bytes());
            tree.extend(blob);
        }
        assert_eq!(tree_files(&files, &tree).unwrap().len(), 8);
        for (offset, byte) in [(1, b'2'), (7, b'B'), (7, b'/'), (7, 0xff)] {
            let mut malformed = tree.clone();
            malformed[offset] = byte;
            assert!(tree_files(&files, &malformed).is_err());
        }
        tree.extend_from_within(..);
        assert!(tree_files(&files, &tree).is_err());
    }

    fn seal(mut body: Vec<u8>) -> Vec<u8> {
        let digest = Sha1::from(body.as_slice()).digest();
        body.extend(digest.bytes());
        body
    }

    #[test]
    fn checksum_alone_cannot_admit_cached_stats_flags_aliases_or_extensions() {
        let mut files = Files::new();
        let blob = put(&mut files, b"blob 1\0a");
        let mut body = b"DIRC\0\0\0\x02\0\0\0\x08".to_vec();
        for path in paths("after.txt") {
            let start = body.len();
            body.extend([0; 24]);
            body.extend(0o100644_u32.to_be_bytes());
            body.extend([0; 12]);
            body.extend(blob);
            body.extend((path.len() as u16).to_be_bytes());
            body.extend(path.as_bytes());
            body.push(0);
            body.resize(start + (body.len() - start).next_multiple_of(8), 0);
        }
        let mut index = seal(body.clone());
        assert_eq!(index_files(&files, &index).unwrap().len(), 8);
        *index.last_mut().unwrap() ^= 1;
        assert!(index_files(&files, &index).is_err());
        for (offset, byte) in [
            (7, 3),
            (12, 1),
            (12 + 27, 0xff),
            (12 + 60, 0x80),
            (12 + 60, 0x10),
            (12 + 62, b'A'),
            (12 + 62, 0xff),
            (12 + 62, b'.'),
            (12 + 71, 1),
        ] {
            let mut malformed = body.clone();
            malformed[offset] = byte;
            assert!(index_files(&files, &seal(malformed)).is_err());
        }
        for extra in [b"TREE\0\0\0\0", b"link\0\0\0\0"] {
            let mut extended = body.clone();
            extended.extend(extra);
            assert!(index_files(&files, &seal(extended)).is_err());
        }
    }
}
