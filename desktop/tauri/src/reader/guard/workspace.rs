//! Git's history reader asks for the worktree list even for one checkout.
//! Bound that lookup to prechecked admin records. A passive discovery check
//! only inspects the candidate and never enumerates its siblings.
use std::collections::BTreeMap;
use super_git_core::git::command::metrics::{self, Kind};

use super::super::{family::BLOCKED, Scope};
use super::*;

const OUTSIDE: &str = "This family extends beyond the search folder. Choose the checkout directly.";
const TOO_MANY: &str = "Choose a family with at most 100 worktrees and 32 parent folders.";
const LINKED_ENDPOINT: &str =
    "Cannot verify a linked worktree folder. It may be missing, moved, unreadable or redirected. Check the family in a trusted Git tool.";
const LINKED_RECORD: &str =
    "Cannot verify matching linked worktree pointers. Check the family in a trusted Git tool.";

fn parent(path: &Path) -> Check<&Path> {
    path.parent().ok_or(BLOCKED)
}

fn file(path: &Path, dir: &Metadata) -> Check<Vec<u8>> {
    small_file(path, dir, MAX_CONFIG)?.ok_or(BLOCKED)
}

// Resolve only standard absolute pointers and relative ascents followed by
// a descent. Never collapse a detour through an unchecked component.
fn pointer(base: &Path, bytes: &[u8], prefix: &str, boundary: Option<&Path>) -> Check<PathBuf> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| BLOCKED)?
        .strip_prefix(prefix)
        .ok_or(BLOCKED)?
        .trim_end_matches(['\r', '\n']);
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(BLOCKED);
    }
    let raw = Path::new(text);
    let mut target = base.to_owned();
    let mut descended = false;
    #[cfg(unix)]
    if raw.components().collect::<PathBuf>().as_os_str() != raw.as_os_str() {
        return Err(BLOCKED);
    }
    for part in raw.components() {
        match part {
            #[cfg(windows)]
            Component::Prefix(prefix) if raw.is_absolute() => {
                use std::path::Prefix;
                let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
                    return Err(BLOCKED);
                };
                target = PathBuf::from(format!("\\\\?\\{}:\\", char::from(drive)));
            }
            Component::RootDir if raw.is_absolute() => {
                #[cfg(unix)]
                {
                    target = PathBuf::from("/");
                }
            }
            Component::Normal(name) => {
                #[cfg(windows)]
                if name.to_str().is_none_or(|s| s.contains([':', '/', '\\'])) {
                    return Err(BLOCKED);
                }
                descended = true;
                target.push(name);
            }
            Component::ParentDir if !descended && target.pop() => within(&target, boundary)?,
            _ => return Err(BLOCKED),
        }
    }
    within(&target, boundary)?;
    Ok(target)
}

fn feed(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
}

fn local_directory(path: &Path, parent: &Metadata) -> Check<Metadata> {
    let info = directory(path).map_err(|_| BLOCKED)?;
    if !same_volume(parent, &info) {
        return Err(BLOCKED);
    }
    Ok(info)
}

fn exact(path: &Path, scope: Option<&Scope>) -> Check<()> {
    if scope.is_some_and(|s| !path.starts_with(&s.root)) {
        return Err(OUTSIDE);
    }
    if exact_path(path).map_err(|_| BLOCKED)?.as_os_str() != path.as_os_str() {
        return Err(BLOCKED);
    }
    Ok(())
}

fn admin_at(path: &Path, folder: &Metadata, boundary: Option<&Path>) -> Check<PathBuf> {
    let marker = path.join(".git");
    let info = fs::symlink_metadata(&marker).map_err(|_| BLOCKED)?;
    if info.is_dir() && ordinary(&info) && same_volume(folder, &info) {
        return Ok(marker);
    }
    let admin = pointer(path, &file(&marker, folder)?, "gitdir: ", boundary)?;
    if !parent(&admin)?.ends_with(".git/worktrees") || admin.file_name().is_none() {
        return Err(BLOCKED);
    }
    Ok(admin)
}

pub(in super::super) struct Layout {
    pub(in super::super) common: PathBuf,
    pub(in super::super) selected_admin: PathBuf,
    // Only candidate metadata is resolved during discovery. When opening
    // a log we also need the exact, in-scope sibling inventory.
    pub(in super::super) paths: BTreeMap<PathBuf, PathBuf>,
    shared: Sha256,
    boundary: Option<PathBuf>,
}

impl Layout {
    // Keep this presentation hint separate from the decision. A family
    // error alone never proves that the selected folder is a usable main.
    #[cfg(target_os = "macos")]
    pub(crate) fn main_hint(reason: &str) -> bool {
        matches!(reason, BLOCKED | LINKED_ENDPOINT | LINKED_RECORD)
    }

    pub(in super::super) fn inspect(
        path: &Path,
        expected_admin: Option<&Path>,
        scope: Option<&Scope>,
        full: bool,
        boundary: Option<&Path>,
    ) -> Check<Self> {
        let _phase = metrics::start(Kind::Layout);
        // Practice is a restriction from the host, independent of the saved
        // profile and discovery proof. Never derive it from the checkout.
        let boundary = boundary.map(exact_path).transpose()?;
        let limit = boundary.as_deref();
        within(path, limit)?;
        if let Some(admin) = expected_admin {
            within(admin, limit)?;
        }
        if let Some(scope) = scope {
            within(&scope.root, limit)?;
        }
        exact(path, scope)?;
        let folder = directory(path)?;
        if let Some(root) = limit {
            if path == root || !same_volume(&directory(root)?, &folder) {
                return Err(OUTSIDE_PRACTICE);
            }
        }
        let selected_admin = admin_at(path, &folder, limit)?;
        if expected_admin.is_some_and(|dir| dir.as_os_str() != selected_admin.as_os_str()) {
            return Err(CHANGED);
        }
        let common = if selected_admin == path.join(".git") {
            selected_admin.clone()
        } else {
            parent(parent(&selected_admin)?)?.to_owned()
        };
        let main = parent(&common)?;
        within(main, limit)?;
        exact(main, scope)?;
        let info = local_directory(&common, &folder)?;
        let owner = read_member_generation(main, &common).map_err(|_| BLOCKED)?;
        let mut shared = Sha256::new();
        shared.update(b"super-git.workspace.v1\0");
        feed(&mut shared, owner.as_bytes());
        feed(&mut shared, &file(&common.join("config"), &info)?);
        let local = small_file(&common.join("config.worktree"), &info, MAX_CONFIG)?;
        shared.update([u8::from(local.is_some())]);
        feed(&mut shared, &local.unwrap_or_default());
        if let Some(scope) = scope {
            let root = read_member_generation(&scope.root, &scope.root).map_err(|_| BLOCKED)?;
            feed(&mut shared, root.as_bytes());
            feed(&mut shared, scope.proof.as_bytes());
        }
        let mut paths = BTreeMap::from([(common.clone(), main.to_owned())]);
        let records = common.join("worktrees");
        let slots = if full {
            match fs::symlink_metadata(&records) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
                Ok(_) => {
                    local_directory(&records, &info)?;
                    let mut slots = Vec::new();
                    for entry in fs::read_dir(&records).map_err(|_| BLOCKED)? {
                        if slots.len() == 99 {
                            return Err(TOO_MANY);
                        }
                        slots.push(entry.map_err(|_| BLOCKED)?.path());
                    }
                    slots.sort();
                    slots
                }
                Err(_) => return Err(BLOCKED),
            }
        } else if selected_admin != common {
            local_directory(&records, &info)?;
            vec![selected_admin.clone()]
        } else {
            Vec::new()
        };
        for admin in slots {
            let dir = local_directory(&admin, &info)?;
            let refs = admin.join("refs");
            match fs::symlink_metadata(&refs) {
                Ok(_) => guard_store(&refs, &dir)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(BLOCKED),
            }
            let back = file(&admin.join("gitdir"), &dir)?;
            let common_dir = file(&admin.join("commondir"), &dir)?;
            let marker = pointer(&admin, &back, "", limit)?;
            if !marker.ends_with(".git") || pointer(&admin, &common_dir, "", limit)? != common {
                return Err(LINKED_RECORD);
            }
            let target = parent(&marker)?;
            within(target, limit)?;
            if scope.is_some_and(|s| !target.starts_with(&s.root)) {
                return Err(OUTSIDE);
            }
            // An approved direct family may not silently acquire a new
            // external endpoint. Scoped scans bind only their own record.
            if scope.is_none() || admin == selected_admin {
                let generation = read_member_generation(&common, &admin).map_err(|_| BLOCKED)?;
                feed(&mut shared, generation.as_bytes());
                feed(&mut shared, &back);
                feed(&mut shared, &common_dir);
                let local = small_file(&admin.join("config.worktree"), &dir, MAX_CONFIG)?;
                shared.update([u8::from(local.is_some())]);
                feed(&mut shared, &local.unwrap_or_default());
            }
            if paths.values().any(|known| known == target) {
                return Err(BLOCKED);
            }
            paths.insert(admin, target.to_owned());
        }
        if paths
            .get(&selected_admin)
            .is_none_or(|p| p.as_os_str() != path.as_os_str())
        {
            return Err(CHANGED);
        }
        for store in ["objects", "refs"] {
            guard_store(&common.join(store), &info)?;
        }
        Ok(Self {
            common,
            selected_admin,
            paths,
            shared,
            boundary,
        })
    }

    pub(in super::super) fn identity(
        &self,
        path: &Path,
        admin: &Path,
        member_id: &str,
    ) -> Check<String> {
        let _phase = metrics::start(Kind::Identity);
        if self
            .paths
            .get(admin)
            .is_none_or(|p| p.as_os_str() != path.as_os_str())
        {
            return Err(CHANGED);
        }
        exact(path, None)?;
        let folder = directory(path)?;
        if admin_at(path, &folder, self.boundary.as_deref())?.as_os_str() != admin.as_os_str()
            || read_member_generation(path, admin).map_err(|_| CHANGED)? != member_id
        {
            return Err(CHANGED);
        }
        let mut hash = self.shared.clone();
        feed(&mut hash, member_id.as_bytes());
        if admin != self.common {
            feed(&mut hash, &file(&path.join(".git"), &folder)?);
        }
        Ok(format!("{:x}", hash.finalize()))
    }

    pub(in super::super) fn validate_endpoints(&self) -> Check<()> {
        let _phase = metrics::start(Kind::Layout);
        let common = directory(&self.common)?;
        let mut parents = Vec::new();
        for (admin, path) in &self.paths {
            let root = parent(path)?;
            if !parents.contains(&root) {
                parents.push(root);
                if parents.len() > 32 {
                    return Err(TOO_MANY);
                }
            }
            let linked = admin != &self.common;
            let folder_error = |reason| if linked { LINKED_ENDPOINT } else { reason };
            exact(path, None).map_err(folder_error)?;
            let folder = local_directory(path, &common).map_err(folder_error)?;
            let actual = admin_at(path, &folder, self.boundary.as_deref()).map_err(|reason| {
                if linked && matches!(reason, BLOCKED | UNAVAILABLE | STANDALONE) {
                    LINKED_RECORD
                } else {
                    reason
                }
            })?;
            if actual.as_os_str() != admin.as_os_str() {
                return Err(if linked { LINKED_RECORD } else { BLOCKED });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let main = root.join("north/repo");
        let common = main.join(".git");
        let admin = common.join("worktrees/side");
        let linked = root.join("south/별빛 정원");
        for dir in [
            &admin,
            &linked,
            &common.join("refs"),
            &common.join("objects"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(common.join("config"), "[core]\n bare = false\n").unwrap();
        fs::write(admin.join("commondir"), "../..\n").unwrap();
        fs::write(
            admin.join("gitdir"),
            "../../../../../south/별빛 정원/.git\n",
        )
        .unwrap();
        fs::write(
            linked.join(".git"),
            "gitdir: ../../north/repo/.git/worktrees/side\n",
        )
        .unwrap();
        (scratch, main, linked, admin)
    }

    #[test]
    fn registration_diagnostic_does_not_accept_a_missing_or_mismatched_link() {
        let (_scratch, main, linked, admin) = fixture();
        let layout = Layout::inspect(&main, None, None, true, None).unwrap();
        layout.validate_endpoints().unwrap();

        let parked = linked.with_file_name("parked");
        fs::rename(&linked, &parked).unwrap();
        assert_eq!(layout.validate_endpoints(), Err(LINKED_ENDPOINT));
        fs::rename(&parked, &linked).unwrap();

        fs::write(
            linked.join(".git"),
            "gitdir: ../../north/repo/.git/worktrees/other\n",
        )
        .unwrap();
        assert_eq!(layout.validate_endpoints(), Err(LINKED_RECORD));

        fs::remove_file(linked.join(".git")).unwrap();
        assert_eq!(layout.validate_endpoints(), Err(LINKED_RECORD));
        fs::write(admin.join("commondir"), "../other\n").unwrap();
        assert!(matches!(
            Layout::inspect(&main, None, None, true, None),
            Err(LINKED_RECORD)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn registration_diagnostic_classifies_unsafe_settings_without_echoing_values() {
        use crate::reader::Library;
        let (_scratch, main, _linked, _admin) = fixture();
        // The core refuses the include before executing Git. No include
        // target is created or read.
        let value = "private-setting-value";
        fs::write(
            main.join(".git/config"),
            format!("[core]\n bare = false\n[include]\n path = {value}\n"),
        )
        .unwrap();
        let error = Library::preview_family(&main, None).unwrap_err();
        assert!(error.starts_with("Unsupported or unsafe Git settings"));
        assert!(!error.contains(value));
    }

    #[test]
    fn scoped_candidate_does_not_follow_an_outside_sibling() {
        use crate::reader::{Checkout, Library};

        let (_scratch, main, linked, admin) = fixture();
        let scope = Scope {
            root: main.parent().unwrap().to_owned(),
            proof: "test".into(),
        };
        let preview = Layout::inspect(&main, None, Some(&scope), false, None).unwrap();
        assert_eq!(preview.paths.len(), 1);
        assert!(matches!(
            Layout::inspect(&main, None, Some(&scope), true, None),
            Err(OUTSIDE)
        ));
        assert!(matches!(
            Layout::inspect(&linked, None, Some(&scope), false, None),
            Err(OUTSIDE)
        ));
        let member_id = read_member_generation(&main, &preview.common).unwrap();
        let candidate = Checkout {
            identity: preview
                .identity(&main, &preview.common, &member_id)
                .unwrap(),
            member_id,
            path: main.clone(),
            git_dir: preview.common,
            family: "test".into(),
            instance: "test".into(),
            name: "repo".into(),
            branch: "main".into(),
            main: true,
            scope: Some(scope),
        };
        assert_eq!(
            Library::verify_registration(&candidate),
            Err(OUTSIDE.into())
        );
        assert!(Library::review_family(&candidate, None).is_err());
        let direct = Layout::inspect(&linked, Some(&admin), None, true, None).unwrap();
        assert_eq!(direct.paths.len(), 2);
        direct.validate_endpoints().unwrap();
        fs::write(admin.join("gitdir"), "../other/.git\n").unwrap();
        assert!(Layout::inspect(&linked, Some(&admin), None, true, None).is_err());
    }

    #[test]
    fn practice_refuses_external_links_before_resolving_the_destination() {
        use crate::reader::{Checkout, Library};

        let (_scratch, main, linked, admin) = fixture();
        let north = main.parent().unwrap();
        let south = linked.parent().unwrap();
        let root = north.parent().unwrap();
        let preview = Layout::inspect(&main, None, None, true, Some(root)).unwrap();
        preview.validate_endpoints().unwrap();
        let linked_inside = Layout::inspect(&linked, Some(&admin), None, true, Some(root)).unwrap();
        linked_inside.validate_endpoints().unwrap();
        for (selected, boundary) in [(&main, north), (&linked, south)] {
            assert!(matches!(
                Layout::inspect(selected, None, None, true, Some(boundary)),
                Err(OUTSIDE_PRACTICE)
            ));
        }
        let member_id = read_member_generation(&main, &preview.common).unwrap();
        let stored = Checkout {
            identity: preview
                .identity(&main, &preview.common, &member_id)
                .unwrap(),
            member_id,
            path: main.clone(),
            git_dir: preview.common,
            family: "test".into(),
            instance: "test".into(),
            name: "repo".into(),
            branch: "main".into(),
            main: true,
            scope: None,
        };
        // Neither fixture has HEAD. Reaching Git would produce an ordinary
        // invalid-repository error rather than the Practice boundary error.
        let outside = |result: Result<Vec<Checkout>, String>| {
            assert_eq!(result, Err(OUTSIDE_PRACTICE.into()));
        };
        outside(Library::preview_family(&main, Some(north)));
        outside(Library::preview_family(&linked, Some(south)));
        outside(Library::review_family(&stored, Some(north)));
        assert_eq!(
            Library::checkout_bound(&stored, 0, Some(north)).err(),
            Some(OUTSIDE_PRACTICE.into())
        );
        // A broken pointer to an absent endpoint must fail at the same
        // lexical check, without turning absence into an existence oracle.
        let missing = root.join("not present");
        outside(Library::preview_family(&missing, Some(north)));
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", missing.join(".git").display()),
        )
        .unwrap();
        outside(Library::preview_family(&main, Some(north)));
        fs::write(
            linked.join(".git"),
            format!(
                "gitdir: {}\n",
                missing.join(".git/worktrees/data").display()
            ),
        )
        .unwrap();
        outside(Library::preview_family(&linked, Some(south)));
    }

    #[test]
    fn grants_bind_local_generation_configuration_and_original_pointers() {
        let (_scratch, main, linked, admin) = fixture();
        let member = read_member_generation(&linked, &admin).unwrap();
        let read = || {
            Layout::inspect(&linked, Some(&admin), None, true, None)
                .and_then(|layout| layout.identity(&linked, &admin, &member))
        };
        let initial = read().unwrap();
        fs::write(main.join(".git/config"), "[core]\n bare=false\n").unwrap();
        let changed = read().unwrap();
        assert_ne!(initial, changed);
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", linked.join(".git").display()),
        )
        .unwrap();
        assert_ne!(changed, read().unwrap());
        let moved = linked.with_file_name("old");
        fs::rename(&linked, &moved).unwrap();
        fs::create_dir(&linked).unwrap();
        fs::copy(moved.join(".git"), linked.join(".git")).unwrap();
        assert!(read().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reject_pointer_detours_and_private_ref_aliases() {
        let (_scratch, main, linked, admin) = fixture();
        assert!(pointer(&linked, b"dir/../.git", "", None).is_err());
        assert!(pointer(&linked, b"/tmp/invalid\nsecond", "", None).is_err());
        std::os::unix::fs::symlink(main.join(".git/refs"), admin.join("refs")).unwrap();
        assert!(Layout::inspect(&linked, Some(&admin), None, true, None).is_err());
    }
}

// The partial-family metadata model is deliberately not a registration or
// worker route. It cannot construct a Checkout or authorize a Git command.
#[cfg(all(test, target_os = "macos"))]
mod partial_model;
