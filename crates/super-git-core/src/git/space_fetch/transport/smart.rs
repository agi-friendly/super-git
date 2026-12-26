//! Minimal SHA-1 smart HTTP v0 framing. The HTTP layer owns the connection.
//! No advertised string is used as a local path, program or refspec.
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::{
    bare, git, hex, open_file, private_directory, valid_branch, verified_download, wait_for, Check,
    Download, INVALID, TEMP,
};

#[cfg(test)]
mod tests;

const ADVERTISEMENT: &str = "Unsupported or incomplete Git branch advertisement.";
const PACK: &str = "The server did not return one complete Git pack.";
const MISSING: &str = "Remote branch missing. Nothing pruned.";
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;
const NAK: &[u8] = b"0008NAK\n";

pub(super) fn download(
    branches: &[String],
    advertise: impl FnOnce() -> Check<Vec<u8>>,
    receive: impl FnOnce(&[u8], &Path) -> Check<()>,
) -> Check<Download> {
    let mut names = BTreeSet::new();
    if !(1..=4).contains(&branches.len())
        || !branches
            .iter()
            .all(|s| valid_branch(s) && names.insert(s.to_ascii_lowercase()))
    {
        return Err(ADVERTISEMENT);
    }
    let (tips, request) = negotiate(&advertise()?, branches)?;
    let base = fs::canonicalize(std::env::temp_dir()).map_err(|_| TEMP)?;
    let private = private_directory(&base)?;
    let response = private.path().join("response");
    receive(&request, &response)?;

    let receiver = private.path().join("receiver.git");
    bare(&receiver, &branches[0])?;
    let length = index_pack(&receiver, &response)?;
    for (name, oid) in branches.iter().zip(&tips) {
        // Only caller-approved branch names can become roots for fsck.
        let destination = receiver.join("refs/heads").join(name);
        fs::create_dir_all(destination.parent().ok_or(TEMP)?).map_err(|_| TEMP)?;
        writeln!(File::create_new(destination).map_err(|_| TEMP)?, "{oid}").map_err(|_| TEMP)?;
    }
    let result = verified_download(private, receiver, branches, tips)?;
    // index-pack --stdin tolerates extra bytes after a pack and forwards
    // them to stdout. No trailing transport data is valid in this protocol.
    if open_file(&result.pack.source)?
        .metadata()
        .map_err(|_| PACK)?
        .len()
        != length
    {
        return Err(PACK);
    }
    Ok(result)
}

fn packet<'a>(data: &mut &'a [u8]) -> Check<Option<&'a [u8]>> {
    let (prefix, rest) = data.split_at_checked(4).ok_or(ADVERTISEMENT)?;
    if !prefix.iter().all(u8::is_ascii_hexdigit) {
        return Err(ADVERTISEMENT);
    }
    let size = usize::from_str_radix(std::str::from_utf8(prefix).map_err(|_| ADVERTISEMENT)?, 16)
        .map_err(|_| ADVERTISEMENT)?;
    if size == 0 {
        *data = rest;
        return Ok(None);
    }
    if !(5..=65520).contains(&size) {
        return Err(ADVERTISEMENT);
    }
    let (line, tail) = rest.split_at_checked(size - 4).ok_or(ADVERTISEMENT)?;
    *data = tail;
    Ok(Some(line))
}

fn valid_ref(name: &str) -> bool {
    name.starts_with("refs/")
        && !name.contains("..")
        && !name.contains("@{")
        && !name.ends_with('.')
        && !name
            .bytes()
            .any(|byte| byte <= b' ' || byte == 127 || b"~^:?*[\\".contains(&byte))
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

fn capabilities(text: &str) -> Check<bool> {
    let mut no_progress = false;
    let mut object_format = false;
    for token in text.split(' ') {
        if token.is_empty() || !token.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(ADVERTISEMENT);
        }
        if token == "no-progress" {
            no_progress = true;
        }
        if token == "object-format" || token.starts_with("object-format=") {
            if object_format || token != "object-format=sha1" {
                return Err(ADVERTISEMENT);
            }
            object_format = true;
        }
    }
    Ok(no_progress)
}

fn negotiate(mut data: &[u8], branches: &[String]) -> Check<(Vec<String>, Vec<u8>)> {
    if data.len() > 4 * 1024 * 1024
        || packet(&mut data)? != Some(b"# service=git-upload-pack\n".as_slice())
        || packet(&mut data)?.is_some()
    {
        return Err(ADVERTISEMENT);
    }

    let mut seen = BTreeSet::new();
    let mut no_progress = false;
    let mut found = vec![None; branches.len()];
    let mut last_ref = None;
    while let Some(bytes) = packet(&mut data)? {
        let line = std::str::from_utf8(bytes.strip_suffix(b"\n").unwrap_or(bytes))
            .map_err(|_| ADVERTISEMENT)?;
        let first = seen.is_empty();
        let record = if first {
            let (record, caps) = line.split_once('\0').ok_or(ADVERTISEMENT)?;
            no_progress = capabilities(caps)?;
            record
        } else {
            line
        };
        let (id, name) = record.split_once(' ').ok_or(ADVERTISEMENT)?;
        if !hex(id, 40) || seen.len() >= 65_536 || !seen.insert(name) {
            return Err(ADVERTISEMENT);
        }
        if id.bytes().all(|c| c == b'0') {
            return Err(if first && name == "capabilities^{}" && data == b"0000" {
                MISSING
            } else {
                ADVERTISEMENT
            });
        }
        if let Some(tag) = name.strip_suffix("^{}") {
            if !tag.starts_with("refs/tags/") || last_ref != Some(tag) {
                return Err(ADVERTISEMENT);
            }
        } else if !(valid_ref(name) || first && name == "HEAD") {
            return Err(ADVERTISEMENT);
        }
        last_ref = Some(name);
        if let Some(head) = name.strip_prefix("refs/heads/") {
            for (index, branch) in branches.iter().enumerate() {
                if head == branch {
                    found[index] = Some(id);
                } else if head.eq_ignore_ascii_case(branch) {
                    return Err(ADVERTISEMENT);
                }
            }
        }
    }
    if !data.is_empty() {
        return Err(ADVERTISEMENT);
    }

    // No haves, side bands, thin packs, tags, agent strings or echoed
    // capabilities. Two approved heads may point at the very same object.
    let mut tips = Vec::new();
    let mut request = Vec::new();
    for entry in found {
        let id = entry.ok_or(MISSING)?;
        if !tips.iter().any(|tip| tip == id) {
            let suffix = if no_progress && request.is_empty() {
                " no-progress"
            } else {
                ""
            };
            let want = format!("want {id}{suffix}\n");
            write!(request, "{:04x}{want}", want.len() + 4).map_err(|_| INVALID)?;
        }
        tips.push(id.to_owned());
    }
    request.extend_from_slice(b"00000009done\n");
    Ok((tips, request))
}

fn index_pack(receiver: &Path, response: &Path) -> Check<u64> {
    let mut file = open_file(response).map_err(|_| PACK)?;
    let size = file.metadata().map_err(|_| PACK)?.len();
    if !(40..=MAX_RESPONSE).contains(&size) {
        return Err(PACK);
    }
    let mut header = [0; 20];
    file.read_exact(&mut header).map_err(|_| PACK)?;
    if &header[..8] != NAK || &header[8..12] != b"PACK" {
        return Err(PACK);
    }
    let version = u32::from_be_bytes(header[12..16].try_into().map_err(|_| PACK)?);
    let count = u32::from_be_bytes(header[16..20].try_into().map_err(|_| PACK)?);
    if !matches!(version, 2 | 3) || !(1..=1_000_000).contains(&count) {
        return Err(PACK);
    }

    // Feed the raw pack from the already checked descriptor. An empty
    // object database and no --fix-thin forbid dependence on client data.
    file.seek(SeekFrom::Start(NAK.len() as u64))
        .map_err(|_| PACK)?;
    let child = git(receiver)
        .args([
            "-c",
            "pack.writeReverseIndex=false",
            "-c",
            "core.deltaBaseCacheLimit=32m",
            "index-pack",
            "--stdin",
            "--strict",
            "--threads=1",
            "--no-rev-index",
            &format!("--max-input-size={MAX_RESPONSE}"),
        ])
        .stdin(Stdio::from(file))
        .spawn()
        .map_err(|_| PACK)?;
    wait_for(child, Instant::now() + Duration::from_secs(60))?;
    Ok(size - NAK.len() as u64)
}
