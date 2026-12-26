//! Minimal SHA-1 smart HTTP v0 framing. The HTTP layer owns the connection.
//! No advertised string is used as a local path, program or refspec.
use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::super::Transfer;
use super::{
    bare, baseline, git, hex, open_file, private_directory, valid_branch, verified_download,
    wait_for, Check, Download, INVALID, TEMP,
};

#[cfg(test)]
mod tests;

const ADVERTISEMENT: &str = "Unsupported or incomplete Git branch advertisement.";
const PACK: &str = "The server did not return one complete Git pack.";
const MISSING: &str = "Remote branch missing. Nothing pruned.";
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;
const NAK: &[u8] = b"0008NAK\n";
const ACK_BYTES: usize = 49;
const BAD_ACK: &str = "The server did not acknowledge an approved base. Review the remote again.";
const REWIND: &str = "The remote branch did not fast-forward. No tracking refs were published.";

pub(super) fn download(
    branches: &[String],
    common: &Path,
    bases: Option<&[String]>,
    cached: Option<&[String]>,
    revalidate: impl FnOnce() -> Check<()>,
    advertise: impl FnOnce() -> Check<Vec<u8>>,
    receive: impl FnOnce(&[u8], &Path) -> Check<()>,
) -> Check<(Option<Download>, Transfer)> {
    let mut names = BTreeSet::new();
    if !(1..=4).contains(&branches.len())
        || !branches
            .iter()
            .all(|s| valid_branch(s) && names.insert(s.to_ascii_lowercase()))
    {
        return Err(ADVERTISEMENT);
    }
    if bases.is_some_and(|ids| {
        ids.len() != branches.len()
            || ids
                .iter()
                .any(|id| !hex(id, 40) || id.bytes().all(|b| b == b'0'))
    }) {
        return Err(INVALID);
    }
    let advertisement = advertise()?;
    let advertisement_bytes = advertisement.len() as u64;
    let (tips, no_progress) = negotiate(&advertisement, branches)?;
    let base = fs::canonicalize(std::env::temp_dir()).map_err(|_| TEMP)?;
    let private = private_directory(&base)?;
    let mut haves = Vec::new();
    if let Some(ids) = bases {
        for id in ids {
            if !haves.contains(id) {
                haves.push(id.clone());
            }
        }
        // Prove completeness even for a no-op. The remote must never learn
        // arbitrary local objects, nor can its pack use them to fill gaps.
        baseline::prepare(common, &haves, &private.path().join("baseline.git"))?;
    }
    // Even on first use, the origin may have just advertised every
    // exact local tip. This comparison is local only. Unproven IDs must
    // never enter the request builder, including on a partial match.
    let bootstrap = bases.is_none() && cached == Some(tips.as_slice());
    if bootstrap {
        super::verify_local(common, &tips)?;
    }
    // Recheck authorization after both the network read and the local walk.
    // An invalid or missing baseline cannot silently retry as a full fetch.
    revalidate()?;
    if bootstrap || bases == Some(tips.as_slice()) {
        return Ok((
            None,
            Transfer {
                mode: "unchanged",
                advertisement_bytes,
                response_bytes: 0,
                pack_bytes: 0,
                objects: 0,
                haves: 0,
            },
        ));
    }
    let request = request(&tips, no_progress, bases, &haves)?;
    let response = private.path().join("response");
    receive(&request, &response)?;

    let receiver = private.path().join("receiver.git");
    bare(&receiver, &branches[0])?;
    if !haves.is_empty() {
        // Relative to receiver.git/objects, never to a real checkout. This
        // fixed spelling cannot inject a second alternate via path text.
        let mut alternates =
            File::create_new(receiver.join("objects/info/alternates")).map_err(|_| TEMP)?;
        alternates
            .write_all(b"../../baseline.git/objects\n")
            .map_err(|_| TEMP)?;
    }
    let transfer = index_pack(&receiver, &response, &haves, advertisement_bytes)?;
    for (name, oid) in branches.iter().zip(&tips) {
        // Only caller-approved branch names can become roots for fsck.
        let destination = receiver.join("refs/heads").join(name);
        fs::create_dir_all(destination.parent().ok_or(TEMP)?).map_err(|_| TEMP)?;
        writeln!(File::create_new(destination).map_err(|_| TEMP)?, "{oid}").map_err(|_| TEMP)?;
    }
    if let Some(ids) = bases {
        check_ancestry(&receiver, &tips, ids)?;
    }
    let mut result = verified_download(private, receiver, branches, tips)?;
    // index-pack --stdin tolerates extra bytes after a pack and forwards
    // them to stdout. No trailing transport data is valid in this protocol.
    if open_file(&result.pack.source)?
        .metadata()
        .map_err(|_| PACK)?
        .len()
        != transfer.pack_bytes
    {
        return Err(PACK);
    }
    if let Some(ids) = bases {
        check_objects(&result, ids, transfer.objects)?;
    }
    result.empty = transfer.objects == 0;
    Ok((Some(result), transfer))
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

fn negotiate(mut data: &[u8], branches: &[String]) -> Check<(Vec<String>, bool)> {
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

    let tips = found
        .into_iter()
        .map(|id| id.map(String::from).ok_or(MISSING))
        .collect::<Check<_>>()?;
    Ok((tips, no_progress))
}

fn request(
    tips: &[String],
    no_progress: bool,
    bases: Option<&[String]>,
    haves: &[String],
) -> Check<Vec<u8>> {
    // No side bands, thin packs, tags, agents or server-provided instructions.
    // Unchanged heads can still be shared bases for another requested branch.
    let mut wanted = BTreeSet::new();
    let mut request = Vec::new();
    for (i, id) in tips.iter().enumerate() {
        if bases.is_some_and(|ids| ids[i] == *id) || !wanted.insert(id) {
            continue;
        }
        let suffix = if no_progress && request.is_empty() {
            " no-progress"
        } else {
            ""
        };
        let want = format!("want {id}{suffix}\n");
        write!(request, "{:04x}{want}", want.len() + 4).map_err(|_| INVALID)?;
    }
    if request.is_empty() {
        return Err(INVALID);
    }
    request.extend_from_slice(b"0000");
    for id in haves {
        writeln!(request, "0032have {id}").map_err(|_| INVALID)?;
    }
    request.extend_from_slice(b"0009done\n");
    Ok(request)
}

// Without multi_ack, some Git servers send one ACK, others acknowledge
// each common have. Never accept an unadvertised, duplicated or suffixed ID.
fn pack_start(file: &mut File, haves: &[String]) -> Check<u64> {
    let mut marker = [0; 4];
    if haves.is_empty() {
        let mut prefix = [0; 8];
        file.read_exact(&mut prefix).map_err(|_| PACK)?;
        file.read_exact(&mut marker).map_err(|_| PACK)?;
        if prefix != NAK || &marker != b"PACK" {
            return Err(PACK);
        }
        return Ok(NAK.len() as u64);
    }
    let mut acknowledged = BTreeSet::new();
    loop {
        file.read_exact(&mut marker).map_err(|_| BAD_ACK)?;
        if &marker == b"PACK" && !acknowledged.is_empty() {
            return Ok((acknowledged.len() * ACK_BYTES) as u64);
        }
        if &marker != b"0031" || acknowledged.len() == haves.len() {
            return Err(BAD_ACK);
        }
        let mut line = [0; ACK_BYTES - 4];
        file.read_exact(&mut line).map_err(|_| BAD_ACK)?;
        let id = line
            .strip_prefix(b"ACK ")
            .and_then(|s| s.strip_suffix(b"\n"))
            .ok_or(BAD_ACK)?;
        let position = haves
            .iter()
            .position(|have| have.as_bytes() == id)
            .ok_or(BAD_ACK)?;
        if !acknowledged.insert(position) {
            return Err(BAD_ACK);
        }
    }
}

fn index_pack(
    receiver: &Path,
    response: &Path,
    haves: &[String],
    advertisement_bytes: u64,
) -> Check<Transfer> {
    let mut file = open_file(response).map_err(|_| PACK)?;
    let size = file.metadata().map_err(|_| PACK)?.len();
    if size > MAX_RESPONSE {
        return Err(PACK);
    }
    let offset = pack_start(&mut file, haves)?;
    if size < offset + 32 {
        return Err(PACK);
    }
    let mut header = [0; 8];
    file.read_exact(&mut header).map_err(|_| PACK)?;
    let version = u32::from_be_bytes(header[..4].try_into().map_err(|_| PACK)?);
    let count = u32::from_be_bytes(header[4..8].try_into().map_err(|_| PACK)?);
    if !matches!(version, 2 | 3) || count > 1_000_000 || (count == 0 && haves.is_empty()) {
        return Err(PACK);
    }

    // Only complete, non-thin pack entries are allowed. Parent links can
    // resolve against the separately validated private baseline.
    file.seek(SeekFrom::Start(offset)).map_err(|_| PACK)?;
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
    Ok(Transfer {
        mode: if haves.is_empty() {
            "full"
        } else {
            "incremental"
        },
        advertisement_bytes,
        response_bytes: size,
        pack_bytes: size - offset,
        objects: count.into(),
        haves: haves.len(),
    })
}

// fsck checks the complete object graph. Check each branch separately too:
// a rewind on one branch may still be reachable via another approved head.
fn check_ancestry(receiver: &Path, tips: &[String], bases: &[String]) -> Check<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    for (base, tip) in bases.iter().zip(tips) {
        if base == tip {
            continue;
        }
        let child = git(receiver)
            .args(["merge-base", "--is-ancestor", base, tip])
            .spawn()
            .map_err(|_| INVALID)?;
        wait_for(child, deadline).map_err(|_| REWIND)?;
    }
    Ok(())
}

// fsck proves reachability but cannot tell us whether known history was
// unnecessarily re-sent. Match each received ID to Git's incremental walk.
// When an old blob reappears, Git may include or omit it. Completeness
// against the isolated baseline was already checked by fsck.
fn check_objects(download: &Download, bases: &[String], count: u64) -> Check<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let receiver = download.repository();
    let eligible = id_output(
        git(receiver)
            .args(["rev-list", "--objects", "--no-object-names"])
            .args(&download.tips)
            .arg("--not")
            .args(bases)
            .arg("--"),
        deadline,
    )?;
    let mut allowed: HashSet<_> = eligible
        .split(|b| *b == b'\n')
        .filter(|id| id.len() == 40)
        .collect();
    let index = id_output(
        git(receiver)
            .arg("show-index")
            .stdin(open_file(&download.index.source)?),
        deadline,
    )?;
    let mut observed = 0;
    for row in index.split(|b| *b == b'\n').filter(|row| !row.is_empty()) {
        let id = row.split(|b| *b == b' ').nth(1).ok_or(INVALID)?;
        if !allowed.remove(id) {
            return Err(INVALID);
        }
        observed += 1;
    }
    if observed != count || (count == 0 && !eligible.is_empty()) {
        return Err(INVALID);
    }
    Ok(())
}

fn id_output(command: &mut Command, deadline: Instant) -> Check<Vec<u8>> {
    // Bound even locally generated object lists. Stop reading at the cap
    // so an oversized stream cannot block the child on a full pipe.
    let mut child = command
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| INVALID)?;
    let pipe = child.stdout.take().ok_or(INVALID)?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take(MAX_RESPONSE + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    wait_for(child, deadline)?;
    let bytes = reader.join().map_err(|_| INVALID)?.map_err(|_| INVALID)?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err(INVALID);
    }
    Ok(bytes)
}
