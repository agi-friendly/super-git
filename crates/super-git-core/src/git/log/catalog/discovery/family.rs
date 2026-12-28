//! A family check starts from a previously verified checkout. Unlike a
//! discovery root, its approved folders cover direct children only.
use super::{
    absent, branch, check_local_config, checkout_path, evidence, full_id, isolated_git, metadata,
    repository_id, repository_instance, settings, text, Check, Entry, Layout, CHANGED, GIT, MARKER,
    MISMATCH, PATH, POINTER, VOLUME,
};
use crate::git::log::bounded_output;
use crate::git::worktree::parse_worktree_list;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

const SCOPE: &str = "A checkout is outside the approved folders. Include each direct parent and review the family again.";
const STALE: &str = "The family or a parent folder changed. Verify the original checkout and review the family again.";
const TOO_MANY: &str =
    "Track up to 100 worktrees per family. Register individual checkouts instead.";
const SETTINGS: &str = "Family tracking requires supported settings on every worktree. Review individual checkouts instead.";

// A null proof must not silently turn a confirmation into a preview.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyQuery {
    path: PathBuf,
    family: String,
    instance: String,
    git_dir: PathBuf,
    #[serde(default)]
    included_only: bool,
    #[serde(default, deserialize_with = "present")]
    roots: Option<Vec<PathBuf>>,
    #[serde(default, deserialize_with = "present")]
    parents: Option<Vec<Parent>>,
    #[serde(default, deserialize_with = "present")]
    proof: Option<String>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Parent {
    path: PathBuf,
    identity: String,
}

#[derive(Serialize)]
pub struct FamilyResult {
    selected: PathBuf,
    entries: Vec<Member>,
    excluded: usize,
    parents: Vec<Parent>,
    proof: String,
}

#[derive(Serialize, PartialEq, Eq)]
struct Member {
    #[serde(flatten)]
    entry: Entry,
    #[serde(skip)]
    layout: Option<Layout>,
    locked: bool,
    detached: bool,
    prunable: bool,
    status: &'static str,
}

fn canonical(path: &Path) -> Check<()> {
    if !path.is_absolute()
        || path.parent().is_none()
        || path.components().collect::<PathBuf>().as_os_str() != path.as_os_str()
        || path.components().any(|part| part == Component::ParentDir)
        || path
            .to_str()
            .is_none_or(|text| text.contains(['\0', '\r', '\n', ':']))
    {
        return Err(PATH);
    }
    Ok(())
}

fn parent(path: &Path) -> Check<&Path> {
    path.parent().ok_or(PATH)
}

fn identity(path: &Path) -> Check<String> {
    repository_instance(path).map_err(|_| STALE)
}

impl FamilyQuery {
    fn primary(&self) -> Check<&Path> {
        canonical(&self.path)?;
        canonical(&self.git_dir)?;
        let common = if self.git_dir == self.path.join(".git") {
            self.git_dir.as_path()
        } else {
            let tree_dir = parent(&self.git_dir)?;
            if !tree_dir.ends_with(".git/worktrees") {
                return Err(PATH);
            }
            parent(tree_dir)?
        };
        if self.family != repository_id(common) {
            return Err(STALE);
        }
        parent(common)
    }

    fn scope(&self) -> Check<Vec<Parent>> {
        let paths: Vec<_> = match (&self.roots, &self.parents, &self.proof) {
            (Some(roots), None, None) => roots.iter().collect(),
            (None, Some(parents), _) => parents.iter().map(|p| &p.path).collect(),
            _ => return Err(SCOPE),
        };
        if !(1..=32).contains(&paths.len()) {
            return Err(SCOPE);
        }
        let mut result = Vec::<Parent>::new();
        let mut volume = None;
        for path in paths {
            canonical(path)?;
            if result.iter().any(|p| p.path == *path) {
                return Err(SCOPE);
            }
            let dev = checkout_path(path, path)?;
            if *volume.get_or_insert(dev) != dev {
                return Err(VOLUME);
            }
            absent(&path.join(".git"), dev)?;
            result.push(Parent {
                path: path.clone(),
                identity: identity(path)?,
            });
        }
        if self.parents.as_ref().is_some_and(|prior| prior != &result) {
            return Err(STALE);
        }
        Ok(result)
    }
}

// Resolve pointer spelling before any stat of the named target. Git's
// relative pointers ascend first and then descend. Reject paths that
// detour through an unapproved location before returning via "..".
fn pointer(file: &Path, prefix: &str, device: u64) -> Check<PathBuf> {
    resolve_pointer(file, prefix, &text(file, device)?)
}

fn resolve_pointer(file: &Path, prefix: &str, body: &str) -> Check<PathBuf> {
    let value = body
        .strip_prefix(prefix)
        .ok_or(POINTER)?
        .trim_end_matches(['\n', '\r']);
    if value.is_empty() || value.contains(['\n', '\r']) {
        return Err(POINTER);
    }
    let raw = Path::new(value);
    if raw.components().collect::<PathBuf>().as_os_str() != raw.as_os_str() {
        return Err(POINTER);
    }
    let mut path = parent(file)?.to_path_buf();
    let mut descending = false;
    for part in raw.components() {
        match part {
            Component::RootDir => path = PathBuf::from("/"),
            Component::ParentDir if !descending && path.pop() => {}
            Component::Normal(name) => {
                descending = true;
                path.push(name);
            }
            _ => return Err(POINTER),
        }
    }
    canonical(&path)?;
    Ok(path)
}

fn authorized(roots: &[Parent], path: &Path) -> Check<()> {
    canonical(path)?;
    let dir = parent(path)?;
    if roots.iter().any(|p| p.path == dir)
        && !path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
    {
        Ok(())
    } else {
        Err(SCOPE)
    }
}

impl Member {
    fn ready(layout: Layout, path: &Path, hash: &mut Sha256) -> Check<Self> {
        if layout.review {
            return Err(SETTINGS);
        }
        let entry = layout.entry(path)?;
        evidence(hash, layout.proof.as_bytes());
        evidence(hash, entry.member_id.as_bytes());
        Ok(Self {
            layout: Some(layout),
            detached: entry.branch.starts_with("Detached HEAD  "),
            locked: false,
            prunable: false,
            status: "ready",
            entry,
        })
    }
}

// Git consults every admin's gitdir even when a sibling isn't selected.
// Never start worktree list until all those external pointers are bounded.
struct Family<'a> {
    roots: &'a [Parent],
    primary: &'a Entry,
    device: u64,
    separate: bool,
}

impl Family<'_> {
    fn target(
        &self,
        admin: &Path,
        included_only: bool,
        hash: &mut Sha256,
    ) -> Check<Option<PathBuf>> {
        let device = self.device;
        let common = &self.primary.git_dir;
        if !metadata(admin, device)?.is_some_and(|info| info.is_dir()) {
            return Err(POINTER);
        }
        let back = admin.join("gitdir");
        let shared = admin.join("commondir");
        let back_text = text(&back, device)?;
        let shared_text = text(&shared, device)?;
        let marker = resolve_pointer(&back, "", &back_text)?;
        if !marker.ends_with(".git") || resolve_pointer(&shared, "", &shared_text)? != *common {
            return Err(POINTER);
        }
        let path = parent(&marker)?;
        canonical(path)?;
        if included_only
            && !self
                .roots
                .iter()
                .any(|root| Some(root.path.as_path()) == path.parent())
        {
            // Bind the exclusion to this exact admin slot and its original
            // pointers. Never stat, canonicalize or disclose the endpoint.
            evidence(hash, b"excluded");
            evidence(hash, admin.as_os_str().as_encoded_bytes());
            evidence(hash, identity(admin)?.as_bytes());
            evidence(hash, back_text.as_bytes());
            evidence(hash, shared_text.as_bytes());
            return Ok(None);
        }
        authorized(self.roots, path)?;
        Ok(Some(marker))
    }

    fn sibling(&self, admin: &Path, marker: &Path, hash: &mut Sha256) -> Check<Member> {
        let device = self.device;
        let common = &self.primary.git_dir;
        let path = parent(marker)?;

        // An inaccessible or untrusted checkout can still be in Git's list.
        // Validate the admin files Git reads even for missing directories.
        absent(&admin.join("config"), device)?;
        absent(&admin.join("link"), device)?;
        let local = check_local_config(admin, self.separate, device)?;
        let branch = branch(admin, common, device)?;
        let lock = admin.join("locked");
        let locked = metadata(&lock, device)?.is_some();
        if locked {
            evidence(hash, text(&lock, device)?.as_bytes());
        }
        hash.update([u8::from(locked)]);
        evidence(hash, identity(admin)?.as_bytes());
        evidence(hash, local.as_deref().unwrap_or("").as_bytes());
        for file in ["HEAD", "gitdir", "commondir"] {
            evidence(hash, text(&admin.join(file), device)?.as_bytes());
        }

        let target = metadata(path, device)?;
        if target.as_ref().is_some_and(|item| !item.is_dir()) {
            return Err(POINTER);
        }
        let marker_info = metadata(marker, device)?;
        if marker_info.as_ref().is_some_and(|info| info.is_file()) {
            if pointer(marker, "gitdir: ", device)? != admin {
                return Err(MISMATCH);
            }
            // Bound the inspector to the verified common location, never
            // a wider ancestor suggested by a new read of the gitfile.
            let root = path
                .ancestors()
                .find(|dir| dir.parent().is_some() && common.starts_with(dir))
                .ok_or(SCOPE)?;
            let layout = Layout::inspect(root, path)?;
            if layout.common != *common || layout.admin != admin {
                return Err(MISMATCH);
            }
            let mut member = Member::ready(layout, path, hash)?;
            member.locked = locked;
            return Ok(member);
        }

        let status = match marker_info {
            None => "missing",
            // A separate repository can now occupy an old linked path.
            // Keep the old slot unavailable without reading its replacement.
            Some(info) if info.is_dir() => "blocked",
            _ => return Err(POINTER),
        };
        evidence(hash, status.as_bytes());
        Ok(Member {
            entry: Entry {
                member_id: String::new(),
                path: path.into(),
                git_dir: admin.into(),
                family: self.primary.family.clone(),
                instance: self.primary.instance.clone(),
                name: self.primary.name.clone(),
                branch: branch.clone(),
                main: false,
                available: false,
            },
            layout: None,
            detached: branch.starts_with("Detached HEAD  "),
            locked,
            prunable: false,
            status,
        })
    }
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    parents: Vec<Parent>,
    members: BTreeMap<PathBuf, Member>,
    excluded: usize,
    proof: String,
}

impl Snapshot {
    fn inspect(query: &FamilyQuery, main: &Path, registered: Option<&[Entry]>) -> Check<Self> {
        let parents = query.scope()?;
        authorized(&parents, main)?;
        authorized(&parents, &query.path)?;
        let layout = Layout::inspect(main, main)?;
        if layout.instance != query.instance {
            return Err(STALE);
        }

        let mut hash = Sha256::new();
        hash.update(b"super-git.tracked-family.v1");
        if query.included_only {
            hash.update(b".included-only");
        }
        evidence(&mut hash, query.path.as_os_str().as_encoded_bytes());
        for scope in &parents {
            evidence(&mut hash, scope.path.as_os_str().as_encoded_bytes());
            evidence(&mut hash, scope.identity.as_bytes());
        }
        let primary = Member::ready(layout, main, &mut hash)?;
        if registered.is_some_and(|entries| !entries.contains(&primary.entry)) {
            return Err(STALE);
        }
        let common = &primary.entry.git_dir;
        let device = checkout_path(parent(main)?, main)?;
        let family = Family {
            roots: &parents,
            primary: &primary.entry,
            device,
            separate: settings::classify(&text(&common.join("config"), device)?, false)?.separate,
        };
        let mut members = BTreeMap::new();
        let mut excluded = 0;
        let admins = common.join("worktrees");
        if let Some(metadata) = metadata(&admins, device)? {
            if !metadata.is_dir() {
                return Err(POINTER);
            }
            // Sorting admin keys keeps approval stable across read_dir order.
            let mut slots = Vec::new();
            for item in fs::read_dir(&admins).map_err(|_| MARKER)? {
                if slots.len() >= 99 {
                    return Err(TOO_MANY);
                }
                slots.push(item.map_err(|_| MARKER)?.path());
            }
            slots.sort();
            for slot in slots {
                // A registration covers an exact checkout, not every child
                // of its parent. Do not open unregistered slot pointers.
                let approved = match registered {
                    Some(entries) => Some(
                        entries
                            .iter()
                            .find(|entry| {
                                !entry.main && entry.git_dir.as_os_str() == slot.as_os_str()
                            })
                            .ok_or(SCOPE)?,
                    ),
                    None => None,
                };
                let Some(marker) = family.target(&slot, query.included_only, &mut hash)? else {
                    excluded += 1;
                    continue;
                };
                // Verify the slot's return path before sibling() can even
                // stat an external endpoint.
                if let Some(entry) = approved {
                    if entry.path.as_os_str() != parent(&marker)?.as_os_str() {
                        return Err(SCOPE);
                    }
                }
                let row = family.sibling(&slot, &marker, &mut hash)?;
                if members.insert(row.entry.path.clone(), row).is_some() {
                    return Err(MISMATCH);
                }
            }
        }
        if members.insert(main.to_owned(), primary).is_some() {
            return Err(MISMATCH);
        }
        if registered.is_some_and(|entries| {
            entries.len() != members.len()
                || members
                    .values()
                    .any(|member| !entries.contains(&member.entry))
        }) {
            return Err(STALE);
        }
        let anchor = members.get(&query.path).ok_or(STALE)?;
        if !anchor.entry.available || anchor.entry.git_dir != query.git_dir {
            return Err(STALE);
        }
        let proof = format!("sha256:{:x}", hash.finalize());
        if query.proof.as_ref().is_some_and(|prior| *prior != proof) {
            return Err(CHANGED);
        }
        Ok(Self {
            parents,
            members,
            excluded,
            proof,
        })
    }

    // A partial family cannot use worktree list because Git may stat
    // excluded endpoints. Verify each included checkout using discovery's
    // exact path queries. Without list evidence, never infer prunability.
    fn verify_included(&self) -> Check<()> {
        for member in self.members.values() {
            if let Some(layout) = &member.layout {
                layout.verify_git(&member.entry.path)?;
            }
        }
        Ok(())
    }

    fn included(self, selected: PathBuf) -> FamilyResult {
        let mut entries: Vec<_> = self.members.into_values().collect();
        entries.sort_by_key(|row| !row.entry.main);
        FamilyResult {
            selected,
            entries,
            excluded: self.excluded,
            parents: self.parents,
            proof: self.proof,
        }
    }

    fn finish(mut self, selected: PathBuf, data: &[u8]) -> Check<FamilyResult> {
        if !data.ends_with(b"\0\0") {
            return Err(GIT);
        }
        let mut entries = Vec::new();
        for tree in parse_worktree_list(data) {
            let mut member = self.members.remove(&tree.path).ok_or(GIT)?;
            let head = tree.head.as_deref().filter(|id| full_id(id)).ok_or(GIT)?;
            let label = match (tree.detached, tree.branch) {
                (true, None) => format!("Detached HEAD  {}", &head[..10]),
                (false, Some(branch)) => branch,
                _ => return Err(GIT),
            };
            if tree.path.as_os_str() != member.entry.path.as_os_str()
                || tree.bare
                || tree.locked != member.locked
                || tree.detached != member.detached
                || label != member.entry.branch
                || entries.is_empty() != member.entry.main
            {
                return Err(GIT);
            }
            if tree.prunable {
                if member.entry.available {
                    return Err(GIT);
                }
                member.prunable = true;
                member.status = "prunable";
            }
            entries.push(member);
        }
        if !self.members.is_empty() {
            return Err(GIT);
        }
        Ok(FamilyResult {
            selected,
            entries,
            excluded: 0,
            parents: self.parents,
            proof: self.proof,
        })
    }
}

// Keep the practice reader on the same all-siblings proof as Track Family.
// It may only inspect direct children of its single synthetic root.
#[cfg(feature = "branch-practice")]
impl FamilyResult {
    fn query_under(root: &Path, main: &Entry) -> FamilyQuery {
        FamilyQuery {
            path: main.path.clone(),
            family: main.family.clone(),
            instance: main.instance.clone(),
            git_dir: main.git_dir.clone(),
            included_only: false,
            roots: Some(vec![root.to_owned()]),
            parents: None,
            proof: None,
        }
    }

    // No Git command may precede this check in the registered-only flow.
    pub(crate) fn registered_proof(root: &Path, main: &Entry, entries: &[Entry]) -> Check<String> {
        let query = Self::query_under(root, main);
        Ok(Snapshot::inspect(&query, query.primary()?, Some(entries))?.proof)
    }

    pub(crate) fn under(
        root: &Path,
        main: &Entry,
        registered: Option<&[Entry]>,
    ) -> Check<(String, Vec<Entry>)> {
        let snapshot = inspect_scoped(Self::query_under(root, main), registered)?;
        if snapshot.excluded != 0 {
            return Err(SCOPE);
        }
        Ok((
            snapshot.proof,
            snapshot
                .entries
                .into_iter()
                .map(|member| member.entry)
                .collect(),
        ))
    }
}

pub fn inspect_family(query: FamilyQuery) -> Check<FamilyResult> {
    inspect_scoped(query, None)
}

fn inspect_scoped(query: FamilyQuery, registered: Option<&[Entry]>) -> Check<FamilyResult> {
    let main = query.primary()?;
    let before = Snapshot::inspect(&query, main, registered)?;
    if before.excluded > 0 {
        before.verify_included()?;
        if Snapshot::inspect(&query, main, registered)? != before {
            return Err(CHANGED);
        }
        return Ok(before.included(query.path));
    }
    let mut git = isolated_git(main)?;
    git.args([
        "--no-lazy-fetch",
        "-c",
        "worktree.useRelativePaths=false",
        "worktree",
        "list",
        "--porcelain",
        "-z",
    ]);
    let data = bounded_output(git, None, 1024 * 1024).map_err(|_| GIT)?;
    if Snapshot::inspect(&query, main, registered)? != before {
        return Err(CHANGED);
    }
    before.finish(query.path, &data)
}
