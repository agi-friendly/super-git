//! Admission for the launcher's two generated Stage checkouts. No metadata,
//! paths or object IDs supplied by the webview participate in this proof.
use super::*;
use super_git_core::git::desktop_index;

const ATLAS: &str = "df33886f28ec91576736b891bf45b91b05b072d8";
const GARDEN: &str = "c59fd9047f707b2159c0c11818c77e5fd121a40b";
const SETTINGS: &[u8] = b"[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n\tignorecase = true\n\tprecomposeunicode = true\n[user]\n\tname = Builder\n\temail = build@example.invalid\n";
const WORK: [(&str, &[u8]); 4] = [
    ("extra.txt", b"new\n"),
    ("guide.md", b"guide\n"),
    ("map.txt", b"working\n"),
    ("메모.txt", b"note\n"),
];

#[derive(PartialEq)]
pub(super) struct Seal {
    pub(super) atlas: bool,
    fingerprint: [u8; 32],
}

// Only the Stage launcher may call this after verifying the profile binding.
// A successful stage needs a fresh observation, never this original guard.
pub(in crate::writer) fn stage_sample(root: &Path, atlas: bool) -> Result<Guard, String> {
    let name = if atlas { "Atlas" } else { "Garden" };
    if !root.ends_with(Path::new("repos").join(name)) {
        return Err(LAYOUT.into());
    }
    let admin = root.join(".git");
    let mut guard = Guard::inspect_layout(root, &admin, "main")?;
    let tip = if atlas { ATLAS } else { GARDEN };
    if guard.tip() != Some(tip)
        || guard.config_digest()? != <[u8; 32]>::from(Sha256::digest(SETTINGS))
        || guard.held.contains_key(&admin.join("super-git-commits"))
    {
        return Err(STALE.into());
    }
    let dir = guard.held.get(root).ok_or(STALE)?;
    let before = fstat(dir).map_err(|_| STALE)?;
    let git = guard.held.get(&admin).ok_or(STALE)?;
    let git_before = fstat(git).map_err(|_| STALE)?;
    if before.st_mode & 0o7777 != 0o700 || git_before.st_mode & 0o7777 != 0o700 {
        return Err(UNSAFE.into());
    }
    let mut expected = BTreeSet::from([".git"]);
    expected.extend(WORK.map(|(name, _)| name));
    // The first pass has already traversed the held directory. Use an
    // independent descriptor so no directory cursor is shared across scans.
    let root_scan =
        openat(dir, ".", READ | OFlags::DIRECTORY, Mode::empty()).map_err(|_| UNSAFE)?;
    for item in Dir::read_from(&root_scan).map_err(|_| UNSAFE)? {
        let item = item.map_err(|_| UNSAFE)?;
        let name = item.file_name().to_str().map_err(|_| UNSAFE)?;
        if !matches!(name, "." | "..") && !expected.remove(name) {
            return Err(STALE.into());
        }
    }
    if !expected.is_empty() {
        return Err(STALE.into());
    }

    let mut seal = Sha256::new();
    for (name, bytes) in WORK {
        if hold_file(&mut guard, &root.join(name), &mut seal)? != bytes {
            return Err(STALE.into());
        }
    }
    if hold_file(&mut guard, &admin.join("config"), &mut seal)? != SETTINGS
        || hold_file(&mut guard, &admin.join("HEAD"), &mut seal)? != b"ref: refs/heads/main\n"
        || hold_file(&mut guard, &admin.join("refs/heads/main"), &mut seal)?
            != format!("{tip}\n").as_bytes()
    {
        return Err(STALE.into());
    }
    let index = hold_file(&mut guard, &admin.join("index"), &mut seal)?;
    validate_index(&index, atlas)?;
    guard.exact_paths()?;
    // Match the core's standalone framing and checksum proof to these
    // exact anchored bytes before allowing any Git process to start.
    if desktop_index::fingerprint(&admin).map_err(|_| STALE)? != Some(Sha256::digest(&index).into())
    {
        return Err(STALE.into());
    }
    for (path, original) in [(root, before), (admin.as_path(), git_before)] {
        let current = fstat(guard.held.get(path).ok_or(STALE)?).map_err(|_| STALE)?;
        if stamp(&current) != stamp(&original) {
            return Err(STALE.into());
        }
    }
    guard.exact_paths()?;
    guard.sample = Some(Seal {
        atlas,
        fingerprint: seal.finalize().into(),
    });
    Ok(guard)
}

// Keep file handles as well as timestamps. Replacing or rewriting even a
// byte-identical editor file during confirmation must require a new review.
fn hold_file(guard: &mut Guard, path: &Path, seal: &mut Sha256) -> Check<Vec<u8>> {
    let parent = guard.held.get(path.parent().ok_or(STALE)?).ok_or(STALE)?;
    let name = path.file_name().and_then(|s| s.to_str()).ok_or(STALE)?;
    let info = child(parent, name)?;
    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile
        || info.st_dev != fstat(parent).map_err(|_| STALE)?.st_dev
        || info.st_uid != geteuid().as_raw()
        || info.st_mode & 0o7777 != 0o600
        || info.st_nlink != 1
        || !(0..=512).contains(&info.st_size)
    {
        return Err(UNSAFE);
    }
    let file = opened(parent, name, &info, OFlags::empty())?;
    let mut bytes = Vec::new();
    (&file)
        .take(513)
        .read_to_end(&mut bytes)
        .map_err(|_| STALE)?;
    if bytes.len() as i64 != info.st_size
        || stamp(&fstat(&file).map_err(|_| STALE)?) != stamp(&info)
    {
        return Err(STALE);
    }
    if let Some(previous) = guard.held.get(path) {
        if identity(&fstat(previous).map_err(|_| STALE)?) != identity(&info) {
            return Err(STALE);
        }
    }
    seal.update(info.st_ctime.to_be_bytes());
    seal.update(info.st_ctime_nsec.to_be_bytes());
    seal.update(info.st_size.to_be_bytes());
    seal.update(&bytes);
    guard.held.insert(path.to_owned(), file);
    Ok(bytes)
}

fn oid(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(40);
    for byte in bytes {
        write!(text, "{byte:02x}").expect("a String can always accept formatted bytes");
    }
    text
}

// All three generated SHA-1 v2 records occupy exactly 72 bytes. The flags
// must encode only the path length, with no stage, validity or extended bits.
fn validate_index(data: &[u8], atlas: bool) -> Check<()> {
    if !matches!(data.len(), 248 | 262 | 281) || &data[..12] != b"DIRC\0\0\0\x02\0\0\0\x03" {
        return Err(STALE);
    }
    let entry = |offset: usize, name: &[u8]| -> Check<String> {
        let record = &data[offset..offset + 72];
        if record[24..28] != 0o100644u32.to_be_bytes()
            || record[60..62] != (name.len() as u16).to_be_bytes()
            || &record[62..62 + name.len()] != name
            || record[62 + name.len()..].iter().any(|b| *b != 0)
        {
            return Err(STALE);
        }
        Ok(oid(&record[40..60]))
    };
    let extra = match entry(12, b"extra.txt")?.as_str() {
        "3367afdbbf91e638efe983616377c60477cc6612" => false, // old
        "3e757656cf36eca53338e520d134963a44f793f8" if atlas => true, // new
        _ => return Err(STALE),
    };
    if entry(84, b"guide.md")? != "7e2b6439aebf0bb975796f691b3b227d0af43bb5" {
        return Err(STALE);
    }
    let map = match entry(156, b"map.txt")?.as_str() {
        "19d9cc8584ac2c7dcf57d2680375e80f099dc481" => false, // staged
        "d26b33daea1ed9823a189992bba38fbc913483c1" if atlas => true, // working
        _ => return Err(STALE),
    };
    // No arbitrary extensions. The cache may be absent, invalidated or
    // refer to the exact tree made from these three mode/name/blob records.
    let tree = match (extra, map) {
        (false, false) => "a00bcb24325ee6f09e149313e8edd7c6fe5c96ac",
        (false, true) => "024ff556d42496221be45c87f848e4dd84d5be91",
        (true, false) => "ebe0a2d8fd244fca197b2434da1c327b5f2d3e2d",
        (true, true) => "cf54a4f2c11c18e9f46ae3ef784e94d11ed9da02",
    };
    match &data[228..data.len() - 20] {
        b"" | b"TREE\0\0\0\x06\0-1 0\n" => Ok(()),
        ext if ext
            .strip_prefix(b"TREE\0\0\0\x19\x003 0\n")
            .is_some_and(|id| oid(id) == tree) =>
        {
            Ok(())
        }
        _ => Err(STALE),
    }
}
