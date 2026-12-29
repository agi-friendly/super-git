//! AppKit owns the original directory. Hold its existing sibling lock and
//! an immutable, private in-memory copy until the new directory is published.
use super::{guarded_file, platform, verify_directory, FileState, Store};
use crate::changes::settings::require_local;
use crate::workspace::{State, Workspace};
use rustix::fs::{renameat_with, RenameFlags};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

const LIMIT: u64 = 512 * 1024;
const SOURCE: &str =
    "Choose a closed private AppKit profile with only session.json and session.lock.";
const CHANGED: &str = "The AppKit profile changed. Leave the original in place and start again.";
const SAVE: &str =
    "Could not publish a verified copy. The original and other profiles are unchanged.";

const WRONG_COPY: &str =
    "Workspace copy ID missing or mismatched. Keep both profiles and make a new copy from AppKit.";

impl Store {
    // AppKit import assigns the ID before the exclusive directory rename.
    // A valid workspace from another copy must fail even when its complete
    // directory, including the sibling lock, was moved into this slot.
    pub(in crate::workspace) fn verify_copy(&self, state: &State) -> Result<(), String> {
        let expected = self
            .dir
            .parent()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .and_then(|s| {
                s.strip_prefix("local-copy-")
                    .or_else(|| s.strip_prefix(".pending-"))
            });
        if state.copy_id.as_deref() != expected {
            return Err(WRONG_COPY.into());
        }
        Ok(())
    }
}

pub(super) fn is_copy(parent: &Path) -> Result<bool, String> {
    let Some(id) = parent
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("local-copy-"))
    else {
        return Ok(false);
    };
    if !uuid::Uuid::try_parse(id).is_ok_and(|value| value.to_string() == id) {
        return Err(WRONG_COPY.into());
    }
    require_local(&parent.join("profile")).map_err(|_| SAVE)?;
    Ok(true)
}

fn private(path: &Path) -> Result<String, String> {
    require_local(path).map_err(|_| SOURCE)?;
    verify_directory(path, true)
}

fn source_directory(path: &Path) -> Result<String, String> {
    let id = private(path)?;
    // A journal, checkpoint store or other sidecar needs its own migration.
    let mut names = Vec::new();
    for file in fs::read_dir(path).map_err(|_| SOURCE)?.take(3) {
        names.push(file.map_err(|_| SOURCE)?.file_name());
    }
    names.sort();
    if names != ["session.json", "session.lock"] {
        return Err(SOURCE.into());
    }
    Ok(id)
}

fn session(dir: &Path) -> Result<FileState, String> {
    let file = guarded_file(&dir.join("session.json"), false)?;
    let id = platform::id(&file)?;
    let len = file.metadata().map_err(|_| SOURCE)?.len();
    if !(1..=LIMIT).contains(&len) {
        return Err(SOURCE.into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| SOURCE)?;
    if bytes.len() as u64 != len {
        return Err(CHANGED.into());
    }
    Ok(FileState { id, bytes })
}

pub(in crate::workspace) struct Closed<'a> {
    source: &'a Path,
    base: &'a Path,
    source_id: String,
    base_id: String,
    lock: File,
    saved: FileState,
}

impl<'a> Closed<'a> {
    pub fn open(source: &'a Path, base: &'a Path) -> Result<Self, String> {
        if !base.ends_with("organizer/v1")
            || base.ends_with("primary-logs/organizer/v1")
            || base.ends_with("primary-quarantine/organizer/v1")
            || base.ends_with("primary-refs/organizer/v1")
            || base.ends_with("primary-refs-large/organizer/v1")
            || base.ends_with("writer-lab/organizer/v1")
            || base.ends_with("fetch-lab/organizer/v1")
            || source.starts_with(base)
            || base.starts_with(source)
        {
            return Err(SOURCE.into());
        }
        let base_id = private(base)?;
        let source_id = source_directory(source)?;
        // Open read-only and never create or replace AppKit's lock.
        let lock = guarded_file(&source.join("session.lock"), false)?;
        if lock.metadata().map_err(|_| SOURCE)?.len() != 0 {
            return Err(SOURCE.into());
        }
        lock.try_lock()
            .map_err(|_| "Close AppKit before copying this profile.")?;
        let saved = session(source)?;
        let snapshot = Self {
            source,
            base,
            source_id,
            base_id,
            lock,
            saved,
        };
        snapshot.recheck()?;
        Ok(snapshot)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.saved.bytes
    }

    pub fn recheck(&self) -> Result<(), String> {
        if source_directory(self.source)? != self.source_id
            || private(self.base)? != self.base_id
            || platform::id(&guarded_file(&self.source.join("session.lock"), false)?)?
                != platform::id(&self.lock)?
            || self.lock.metadata().map_err(|_| CHANGED)?.len() != 0
            || session(self.source)? != self.saved
        {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub fn publish(&self, mut state: State) -> Result<String, String> {
        self.recheck()?;
        let id = uuid::Uuid::new_v4().to_string();
        if state.copy_id.replace(id.clone()).is_some() {
            return Err(WRONG_COPY.into());
        }
        let pending = format!(".pending-{id}");
        let root = self.base.join(&pending);
        let base = File::open(self.base).map_err(|_| SAVE)?;
        let expected = serde_json::to_vec(&state).map_err(|_| SAVE)?;
        // A crash may leave a private .pending directory. Never silently
        // resume or recursively delete data at a path that might have moved.
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .map_err(|_| SAVE)?;
        let root_id = private(&root)?;
        let profile = root.join("profile");
        let mut new = Workspace::open(&profile)?;
        if new.store.bytes().is_some() {
            return Err(SAVE.into());
        }
        new.persist(state)?;
        let generation = new.store.generation.clone();
        drop(new);

        let reopened = Workspace::open(&profile)?;
        if reopened.store.generation != generation
            || reopened.store.bytes() != Some(expected.as_slice())
            || serde_json::to_vec(&reopened.state).map_err(|_| SAVE)? != expected
            || private(&root)? != root_id
        {
            return Err(SAVE.into());
        }
        File::open(&root)
            .and_then(|d| d.sync_all())
            .map_err(|_| SAVE)?;
        self.recheck()?;
        reopened.store.verified_directory()?;
        renameat_with(
            &base,
            &pending,
            &base,
            format!("local-copy-{id}"),
            RenameFlags::NOREPLACE,
        )
        .map_err(|_| SAVE)?;
        base.sync_all().map_err(|_| format!(
            "Copy {id} was published but durability is uncertain. Reopen it before considering another copy."
        ))?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn folders() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap();
        let (source, base) = (path.join("appkit"), path.join("organizer/v1"));
        for dir in [&base, &source] {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(dir)
                .unwrap();
        }
        for (name, contents) in [("session.lock", ""), ("session.json", "{}")] {
            let file = source.join(name);
            fs::write(&file, contents).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
        }
        (temp, source, base)
    }

    #[test]
    fn lab_roots_cannot_receive_appkit_copies() {
        let (temp, source, _) = folders();
        for lab in [
            "writer-lab",
            "fetch-lab",
            "primary-logs",
            "primary-quarantine",
            "primary-refs",
            "primary-refs-large",
        ] {
            let base = temp
                .path()
                .canonicalize()
                .unwrap()
                .join(lab)
                .join("organizer/v1");
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(&base)
                .unwrap();
            assert!(Closed::open(&source, &base).is_err());
            assert_eq!(fs::read_dir(base).unwrap().count(), 0);
        }
    }

    #[test]
    fn locked_or_replaced_source_cannot_publish_even_identical_bytes() {
        let (_temp, source, base) = folders();
        let closed = Closed::open(&source, &base).unwrap();
        assert!(Closed::open(&source, &base).is_err());
        let replacement = source.join("new.json");
        fs::write(&replacement, b"{}").unwrap();
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o600)).unwrap();
        fs::rename(replacement, source.join("session.json")).unwrap();
        assert!(closed.publish(State::new()).is_err());
        assert_eq!(fs::read_dir(&base).unwrap().count(), 0);
    }

    #[test]
    fn interrupted_copy_leaves_source_intact_and_never_resumes_a_pending_directory() {
        let (_temp, source, base) = folders();
        let closed = Closed::open(&source, &base).unwrap();
        let failed = base.join(".pending-abandoned");
        fs::create_dir(&failed).unwrap();
        fs::write(failed.join("bytes"), b"prior interruption").unwrap();
        fs::set_permissions(&base, fs::Permissions::from_mode(0o500)).unwrap();
        let result = closed.publish(State::new());
        fs::set_permissions(&base, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(result.is_err());
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
        drop(closed);
        let fresh = Closed::open(&source, &base).unwrap();
        let id = fresh.publish(State::new()).unwrap();
        assert!(base
            .join(format!("local-copy-{id}/profile/workspace.json"))
            .is_file());
        assert_eq!(
            fs::read(failed.join("bytes")).unwrap(),
            b"prior interruption"
        );
        assert_eq!(fs::read(source.join("session.json")).unwrap(), b"{}");
    }

    #[test]
    fn copy_id_survives_regular_edits_and_cannot_be_adopted_or_dropped() {
        let (_temp, source, base) = folders();
        let closed = Closed::open(&source, &base).unwrap();
        let id = closed.publish(State::new()).unwrap();
        let dir = base.join(format!("local-copy-{id}/profile"));
        let file = dir.join("workspace.json");
        let mut workspace = Workspace::open(&dir).unwrap();
        workspace
            .apply(0, crate::workspace::Action::Sort { path_order: true })
            .unwrap();
        drop(workspace);
        let mut restored = Workspace::open(&dir).unwrap();
        assert!(restored.snapshot().path_order);
        assert_eq!(restored.state.copy_id.as_deref(), Some(id.as_str()));
        let saved = fs::read(&file).unwrap();
        assert!(restored.persist(State::new()).is_err());
        assert!(closed.publish(restored.state.clone()).is_err());
        assert_eq!(fs::read(&file).unwrap(), saved);

        // A closed ordinary profile (or an older copy with no ID) must not
        // acquire the name of this copy even with valid workspace JSON.
        drop(restored);
        let ordinary = base.join("local/profile");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(ordinary.parent().unwrap())
            .unwrap();
        let mut original = Workspace::open(&ordinary).unwrap();
        original.persist(State::new()).unwrap();
        drop(original);
        let normal = ordinary.join("workspace.json");
        let other = fs::read(&normal).unwrap();
        fs::write(&normal, &saved).unwrap();
        fs::write(&file, &other).unwrap();
        assert!(Workspace::open(&dir).is_err());
        assert!(Workspace::open(&ordinary).is_err());
        assert_eq!(fs::read(normal).unwrap(), saved);
        assert_eq!(fs::read(file).unwrap(), other);
        assert_eq!(fs::read(source.join("session.json")).unwrap(), b"{}");
    }

    #[test]
    fn missing_published_directory_lock_or_session_never_starts_empty() {
        let (_temp, source, base) = folders();
        let closed = Closed::open(&source, &base).unwrap();
        let id = closed.publish(State::new()).unwrap();
        let dir = base.join(format!("local-copy-{id}/profile"));
        for name in ["workspace.json", "workspace.lock"] {
            fs::rename(dir.join(name), dir.join("other")).unwrap();
            assert!(Workspace::open(&dir).is_err());
            assert!(!dir.join(name).exists());
            fs::rename(dir.join("other"), dir.join(name)).unwrap();
        }
        fs::rename(&dir, dir.with_file_name("other")).unwrap();
        assert!(Workspace::open(&dir).is_err());
        assert!(!dir.exists());
    }
}
