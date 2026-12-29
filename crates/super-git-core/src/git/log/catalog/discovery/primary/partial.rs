//! A synthetic-only proof for one independently selected checkout. Shared
//! back-pointers can veto a selection but can never supply a path to open.
use super::*;

#[derive(Eq, PartialEq)]
pub(crate) struct Partial {
    pub(crate) primary: Primary,
    pub(crate) selected: PathBuf,
    pub(crate) admin: PathBuf,
    pub(crate) member: String,
    pub(crate) branch: String,
    pub(crate) head: String,
    pub(crate) slot: Option<String>,
    pub(crate) warnings: Vec<QuarantinedSlot>,
    digest: [u8; 32],
}

// Even a currently absent sibling needs an unambiguous lexical spelling.
// Restrict this proof to ASCII rather than inspecting another volume to
// resolve case or Unicode aliases.
fn literal_root(path: &Path) -> Check<()> {
    let value = path.to_str().ok_or(PATH)?;
    if !value.is_ascii()
        || value.len() >= 1024
        || value.chars().any(char::is_control)
        || value.contains([':', '\\'])
        || !path.is_absolute()
        || path.file_name().is_none()
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        || path
            .iter()
            .any(|part| part == ".." || part.eq_ignore_ascii_case(".git"))
    {
        return Err(PATH);
    }
    Ok(())
}

fn reserve(roots: &mut Vec<PathBuf>, root: &Path) -> Check<()> {
    literal_root(root)?;
    let folded = PathBuf::from(root.as_os_str().to_ascii_lowercase());
    if roots
        .iter()
        .any(|other| other.starts_with(&folded) || folded.starts_with(other))
    {
        return Err(POINTER);
    }
    roots.push(folded);
    Ok(())
}

// A rename out and back preserves the inode. Include the change time of
// the checkout and admin directories, never that of a shared parent.
fn bind(folder: &Folder, proof: &mut Sha256) -> Check<()> {
    folder.exact()?;
    folder.bind(proof)?;
    let (sec, nano) = folder.stamp()?;
    proof.update(sec.to_be_bytes());
    proof.update(nano.to_be_bytes());
    Ok(())
}

fn record(folder: &Folder, name: &str, proof: &mut Sha256) -> Check<String> {
    marker(folder, name, proof)?;
    folder.line(name, proof)
}

// The index and log contents are not part of this history grant. Only
// accept bounded regular markers or the empty private refs Git creates.
fn slot_files(dir: &Folder, proof: &mut Sha256) -> Check<bool> {
    let names = dir.names(10)?;
    for name in &names {
        match name.as_str() {
            "HEAD" | "index" | "ORIG_HEAD" | "COMMIT_EDITMSG" => {
                marker(dir, name, proof)?;
            }
            "gitdir" | "commondir" | "locked" => (),
            "refs" => {
                let refs = dir.child(name)?;
                bind(&refs, proof)?;
                if !refs.names(1)?.is_empty() {
                    return Err(MARKER);
                }
            }
            "logs" => {
                let logs = dir.child(name)?;
                bind(&logs, proof)?;
                for name in logs.names(1)? {
                    if name != "HEAD" {
                        return Err(MARKER);
                    }
                    marker(&logs, &name, proof)?;
                }
            }
            _ => return Err(MARKER),
        }
    }
    if !["HEAD", "gitdir", "commondir"]
        .into_iter()
        .all(|key| names.iter().any(|name| name == key))
    {
        return Err(MARKER);
    }
    marker(dir, "locked", proof)
}

fn slots(
    common: &Folder,
    main: &Path,
    selected: &Path,
    slot: Option<&str>,
    proof: &mut Sha256,
) -> Check<(Vec<QuarantinedSlot>, Option<Folder>)> {
    let records = common.child("worktrees")?;
    bind(&records, proof)?;
    let mut names = BTreeSet::new();
    let mut roots = Vec::new();
    reserve(&mut roots, main)?;
    let mut entries = Vec::new();
    let mut chosen = None;
    for name in records.names(99)? {
        if !name.is_ascii() || !component(&name) || !names.insert(name.to_ascii_lowercase()) {
            return Err(POINTER);
        }
        let dir = records.child(&name)?;
        bind(&dir, proof)?;
        let locked = slot_files(&dir, proof)?;
        if record(&dir, "commondir", proof)? != "../.." {
            return Err(POINTER);
        }
        let back = record(&dir, "gitdir", proof)?;
        let path = Path::new(&back);
        let endpoint = path.parent().ok_or(POINTER)?;
        if back.len() >= 1024 || endpoint.join(".git").as_os_str() != path.as_os_str() {
            return Err(POINTER);
        }
        reserve(&mut roots, endpoint)?;
        // Parent marker probes must not accidentally inspect an endpoint
        // named HEAD, objects or refs (including a case-insensitive alias).
        for choice in [main, selected] {
            let parent = choice.parent().ok_or(PATH)?;
            for marker in ["HEAD", "objects", "refs"] {
                if endpoint
                    .as_os_str()
                    .eq_ignore_ascii_case(parent.join(marker).as_os_str())
                {
                    return Err(POINTER);
                }
            }
        }
        if Some(name.as_str()) == slot {
            if selected.as_os_str() != endpoint.as_os_str() {
                return Err(POINTER);
            }
            chosen = Some(dir);
        }
        entries.push(QuarantinedSlot { name, locked });
    }
    if slot.is_some() != chosen.is_some() || entries.is_empty() {
        return Err(POINTER);
    }
    Ok((entries, chosen))
}

fn selected_root(path: &Path, device: u64, proof: &mut Sha256) -> Check<Folder> {
    let parent = Folder::parent(path.parent().ok_or(PATH)?)?;
    if parent.device != device {
        return Err(VOLUME);
    }
    // Only fixed marker metadata at the explicitly authorized boundary.
    for name in [".git", "HEAD"] {
        #[cfg(test)]
        observe_path(&parent.path.join(name));
        if !matches!(
            statat(&parent.file, name, AtFlags::SYMLINK_NOFOLLOW),
            Err(Errno::NOENT)
        ) {
            return Err(PATH);
        }
    }
    parent.bind(proof)?;
    let root = parent.child(path.file_name().and_then(|s| s.to_str()).ok_or(PATH)?)?;
    bind(&root, proof)?;
    if root.path.as_os_str() != path.as_os_str() {
        return Err(PATH);
    }
    Ok(root)
}

// Also bind ref marker stamps. The existing bounded reader supplies
// literal names and contents, never an untrusted pointer destination.
fn ref_markers(dir: &Folder, prefix: &str, loose: &Loose, proof: &mut Sha256) -> Check<()> {
    bind(dir, proof)?;
    for name in dir.names(1024)? {
        let key = format!("{prefix}/{name}");
        if loose.directories.contains(&key) {
            ref_markers(&dir.child(&name)?, &key, loose, proof)?;
        } else if loose.values.contains_key(&key) {
            marker(dir, &name, proof)?;
        } else {
            return Err(CHANGED);
        }
    }
    Ok(())
}

fn observe(main: &Path, selected: &Path, slot: Option<&str>) -> Check<Partial> {
    let mut proof = Sha256::new();
    proof.update(b"super-git.partial-fixture.v1\0");
    let root = Folder::parent(main)?;
    let common = root.child(".git")?;
    bind(&root, &mut proof)?;
    bind(&common, &mut proof)?;
    let (entries, chosen) = slots(&common, main, selected, slot, &mut proof)?;
    let primary = inspect_primary(main)?;
    if primary.slots != entries || primary.git_dir.as_os_str() != common.path.as_os_str() {
        return Err(CHANGED);
    }
    evidence(&mut proof, primary.proof.as_bytes());
    let names = common.names(128)?;
    if names.iter().any(|name| {
        name.eq_ignore_ascii_case("config.worktree") || name.to_ascii_lowercase().ends_with(".lock")
    }) {
        return Err(CONFIG);
    }
    marker(&common, "HEAD", &mut proof)?;
    marker(&common, "config", &mut proof)?;
    if names.iter().any(|name| name == "packed-refs") {
        marker(&common, "packed-refs", &mut proof)?;
    }
    let (admin, branch, member) = if let Some(dir) = chosen {
        // Only now, after every lexical slot has been checked, may the
        // explicitly selected checkout and its own gitfile be opened.
        let checkout = selected_root(selected, common.device, &mut proof)?;
        let forward = record(&checkout, ".git", &mut proof)?;
        if forward != format!("gitdir: {}", dir.path.to_str().ok_or(POINTER)?) {
            return Err(POINTER);
        }
        let branch = dir
            .line("HEAD", &mut proof)?
            .strip_prefix("ref: refs/heads/")
            .ok_or(HEAD)?
            .to_owned();
        let member = read_member_generation(selected, &dir.path).map_err(|_| MARKER)?;
        checkout.exact()?;
        dir.exact()?;
        (dir.path, branch, member)
    } else {
        (
            common.path.clone(),
            primary.branch.clone(),
            primary.member_id.clone(),
        )
    };
    let loose = loose_refs(&common, &mut proof)?;
    ref_markers(&common.child("refs")?, "refs", &loose, &mut proof)?;
    let tips = packed::resolve(&common, &loose, &branch, &mut proof)?;
    if tips.refs != primary.refs
        || tips.tags != primary.tags
        || slot.is_none() && tips.head != primary.head
    {
        return Err(CHANGED);
    }
    root.exact()?;
    common.exact()?;
    evidence(&mut proof, member.as_bytes());
    let warnings = entries
        .into_iter()
        .filter(|s| Some(s.name.as_str()) != slot)
        .collect();
    Ok(Partial {
        primary,
        selected: selected.to_owned(),
        admin,
        member,
        branch,
        head: tips.head,
        slot: slot.map(str::to_owned),
        warnings,
        digest: proof.finalize().into(),
    })
}

pub(crate) fn inspect_partial(main: &Path, selected: &Path, slot: Option<&str>) -> Check<Partial> {
    literal_root(main)?;
    literal_root(selected)?;
    if slot.is_none() != (selected.as_os_str() == main.as_os_str()) {
        return Err(POINTER);
    }
    let original = observe(main, selected, slot)?;
    if original != observe(main, selected, slot)? {
        return Err(CHANGED);
    }
    Ok(original)
}
