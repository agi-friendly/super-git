use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::{
    exists, fingerprint, hash, inspect, invalid, prepare, verified_target, Candidate, Git, Result,
    StageInput, StageReceipt,
};

struct IndexLock {
    admin: File,
    file: File,
    path: PathBuf,
    installed: bool,
}

impl IndexLock {
    #[cfg(unix)]
    fn acquire(dir: &Path) -> Result<Self> {
        use rustix::fs::{openat, Mode, OFlags};

        let admin = File::open(dir)?;
        let file = openat(
            &admin,
            "index.lock",
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(|_| invalid("The index is busy. Check the other Git operation."))?;
        Ok(Self {
            admin,
            file: File::from(file),
            path: dir.to_owned(),
            installed: false,
        })
    }

    #[cfg(not(unix))]
    fn acquire(_: &Path) -> Result<Self> {
        Err(invalid("Selective staging requires Unix file locks.").into())
    }

    fn owned(&self) -> bool {
        still_ours(&self.admin, &self.path) && still_ours(&self.file, &self.path.join("index.lock"))
    }

    #[cfg(unix)]
    fn replace(&mut self, replacement: &mut tempfile::NamedTempFile) -> Result<()> {
        // Both names must resolve in the directory we locked, even if the
        // original path is reoccupied between the final check and rename.
        let name = replacement
            .path()
            .file_name()
            .ok_or_else(|| invalid("The staging file is unavailable."))?;
        rustix::fs::renameat(&self.admin, name, &self.admin, "index")
            .map_err(std::io::Error::from)?;
        replacement.disable_cleanup(true);
        self.installed = true;
        self.admin.sync_all()?;
        Ok(())
    }

    #[cfg(not(unix))]
    fn replace(&mut self, _: &mut tempfile::NamedTempFile) -> Result<()> {
        Err(invalid("Selective staging requires Unix file locks.").into())
    }
}

// A directory moved during installation can expose another operation's
// lock or pending receipt at the same name. Never clean up by name alone.
fn still_ours(file: &File, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(ours), Ok(now)) = (file.metadata(), fs::symlink_metadata(path)) else {
            return false;
        };
        (ours.dev(), ours.ino()) == (now.dev(), now.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = (file, path);
        false
    }
}

#[cfg(unix)]
impl Drop for IndexLock {
    fn drop(&mut self) {
        use rustix::fs::{fstat, statat, unlinkat, AtFlags};

        let (Ok(ours), Ok(now)) = (
            fstat(&self.file),
            statat(&self.admin, "index.lock", AtFlags::SYMLINK_NOFOLLOW),
        ) else {
            return;
        };
        if (ours.st_dev, ours.st_ino) == (now.st_dev, now.st_ino) {
            let _ = unlinkat(&self.admin, "index.lock", AtFlags::empty());
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_reused_directory_name_never_transfers_lock_or_receipt_ownership() {
    let temp = tempfile::tempdir().unwrap();
    let initial = temp.path().join("admin");
    let moved = temp.path().join("moved");
    fs::create_dir(&initial).unwrap();
    let lock = IndexLock::acquire(&initial).unwrap();
    let pending = initial.join("pending.json");
    let our_record = File::create_new(&pending).unwrap();
    assert!(lock.owned() && still_ours(&our_record, &pending));
    fs::rename(&initial, &moved).unwrap();
    fs::create_dir(&initial).unwrap();
    fs::write(initial.join("index.lock"), "busy").unwrap();
    fs::write(&pending, "other").unwrap();
    assert!(!lock.owned() && !still_ours(&our_record, &pending));
    drop(lock);
    assert_eq!(fs::read(initial.join("index.lock")).unwrap(), b"busy");
    assert_eq!(fs::read(&pending).unwrap(), b"other");
    assert!(!moved.join("index.lock").exists());
}

pub(super) fn execute_locked(input: &StageInput, id: &str) -> Result<StageReceipt> {
    execute(
        input,
        id,
        #[cfg(target_os = "macos")]
        None,
    )
}

pub(super) fn execute(
    input: &StageInput,
    id: &str,
    #[cfg(target_os = "macos")] attempt: Option<&str>,
) -> Result<StageReceipt> {
    let mut lock = IndexLock::acquire(&input.git_dir)?;
    #[cfg(target_os = "macos")]
    let claim = if let Some(token) = attempt {
        if !lock.owned() {
            return Err(invalid("The index lock changed. Review again.").into());
        }
        Some(super::attempt::Claim::issue(input, id, token, &lock.admin)?)
    } else {
        None
    };
    let candidate = prepare(input)?;
    if candidate.plan.plan_id != id || !candidate.plan.review.blockers.is_empty() {
        return Err(invalid("Staging review expired while acquiring the index lock.").into());
    }
    // Git holds both HEAD and its referent from prepare until abort. This
    // transaction verifies only; staging must never advance a branch.
    let mut child = Git::default()
        .desktop_write_command()
        .arg("-C")
        .arg(&input.path)
        .arg("--git-dir")
        .arg(&input.git_dir)
        .arg("--work-tree")
        .arg(&input.path)
        .args([
            "--no-lazy-fetch",
            "--no-replace-objects",
            "update-ref",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut request = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let result = (|| -> Result<StageReceipt> {
        writeln!(request, "start\nverify HEAD {}\nprepare", input.head)?;
        request.flush()?;
        for expected in ["start: ok\n", "prepare: ok\n"] {
            let mut response = String::new();
            output.read_line(&mut response)?;
            if response != expected {
                return Err(invalid("The branch is busy or changed.").into());
            }
        }
        install(
            input,
            candidate,
            &mut lock,
            #[cfg(target_os = "macos")]
            claim.as_ref(),
        )
    })();
    // Closing stdin also aborts if Git cannot accept an explicit abort.
    let _ = writeln!(request, "abort");
    drop(request);
    let _ = child.wait();
    result
}

fn install(
    input: &StageInput,
    candidate: Candidate,
    lock: &mut IndexLock,
    #[cfg(target_os = "macos")] claim: Option<&super::attempt::Claim>,
) -> Result<StageReceipt> {
    // The ref transaction may have waited after the locked plan rebuild.
    verified_target(input, false)?;
    if !lock.owned() {
        return Err(invalid("The index lock changed. Review again.").into());
    }
    let dir = input.git_dir.join("super-git-stage");
    #[cfg(target_os = "macos")]
    if let Some(claim) = claim {
        claim.verify(input)?;
    }
    if !exists(&dir)? {
        fs::create_dir(&dir)?;
    }
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(invalid("Invalid staging receipt directory.").into());
    }
    let index = input.git_dir.join("index");
    let original = File::open(&index)?;
    let old = fs::read(&index)?;
    let plan = candidate.plan;
    let review = plan.review;
    if hash(&old) != review.index_hash {
        return Err(invalid("The index changed. Review again.").into());
    }

    // Preserve the exact previous index for manual recovery, especially an
    // overwritten partial version. Never restore over a later Git operation.
    let mut backup = tempfile::Builder::new()
        .prefix("before-")
        .suffix(".index")
        .tempfile_in(&dir)?;
    backup.write_all(&old)?;
    backup.as_file().sync_all()?;
    let backup_name = backup
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let pending = dir.join("pending.json");
    let receipt = StageReceipt {
        plan_id: plan.plan_id,
        paths: review.paths.clone(),
        previous_index: review.index_hash.clone(),
        staged_index: hash(&candidate.index),
    };
    // Install from a sibling so index.lock also excludes background Git
    // refreshes until both the readback and the receipt are complete.
    let mut replacement = tempfile::NamedTempFile::new_in(&input.git_dir)?;
    replacement
        .as_file()
        .set_permissions(fs::metadata(&index)?.permissions())?;
    replacement.write_all(&candidate.index)?;
    // Carry Git's own racy-entry boundary across the atomic installation.
    replacement
        .as_file()
        .set_modified(candidate.objects.index_time)?;
    replacement.as_file().sync_all()?;
    verified_target(input, false)?;
    candidate.objects.store_blobs()?;
    let fresh = inspect(input)?;
    if fresh.working_hash != review.working_hash
        || fresh.overwrites != review.overwrites
        || fresh.remaining_staged != review.remaining_staged
    {
        return Err(invalid("The chosen versions changed. Review again.").into());
    }
    let mut record = tempfile::NamedTempFile::new_in(&dir)?;
    let pending_data = serde_json::json!({
        "receipt": receipt, "backup": backup_name, "branch": input.branch, "head": input.head
    });
    #[cfg(target_os = "macos")]
    let pending_data = match claim {
        Some(claim) => claim.bind_pending(pending_data),
        None => pending_data,
    };
    let pending_bytes = serde_json::to_vec(&pending_data)?;
    record.write_all(&pending_bytes)?;
    record.as_file().sync_all()?;
    verified_target(input, false)?;
    let (_, backup_path) = backup.keep().map_err(|e| e.error)?;
    let intent = record.persist_noclobber(&pending).map_err(|e| e.error)?;
    let install_result = (|| -> Result<()> {
        File::open(&dir)?.sync_all()?;
        #[cfg(target_os = "macos")]
        if let Some(claim) = claim {
            // Read the backup before the final working-file check, so a
            // slow receipt volume cannot extend the approval window.
            claim.verify_pending(input, &backup_name, &receipt, &pending_bytes)?;
        }
        if fs::read(&index)? != old
            || fs::read(replacement.path())? != candidate.index
            || fingerprint(&input.path, &review.paths)? != review.working_hash
        {
            return Err(invalid("Staging cancelled. The reviewed state changed.").into());
        }
        verified_target(input, false)?;
        if !lock.owned()
            || !input.git_dir.join("HEAD.lock").is_file()
            || !still_ours(&original, &index)
            || !still_ours(replacement.as_file(), replacement.path())
            || !still_ours(&intent, &pending)
        {
            return Err(invalid("Staging cancelled. The staging locks or receipt changed.").into());
        }
        lock.replace(&mut replacement)?;
        if !lock.owned()
            || !still_ours(&intent, &pending)
            || !still_ours(replacement.as_file(), &index)
            || fs::read(&index)? != candidate.index
        {
            return Err(invalid("Index verification failed.").into());
        }
        input.verify_member()?;
        #[cfg(target_os = "macos")]
        if let Some(claim) = claim {
            claim.publish(input, &backup_name, &receipt, &pending_bytes)?;
            // Publishing durable evidence may wait on the filesystem.
            // Never remove a successor's intent by its name alone.
            if !lock.owned()
                || !input.git_dir.join("HEAD.lock").is_file()
                || !still_ours(replacement.as_file(), &index)
                || !still_ours(&intent, &pending)
            {
                return Err(invalid("Staging changed during receipt publication.").into());
            }
            return claim.clear_pending();
        }
        fs::rename(&pending, backup_path.with_extension("json"))?;
        Ok(())
    })();
    if install_result.is_err() {
        if lock.installed {
            return Err(invalid("Staging outcome uncertain. Check the index and super-git-stage/pending.json. Do not retry.").into());
        }
        if still_ours(&intent, &pending) {
            fs::remove_file(&pending)?;
        }
    }
    install_result?;
    Ok(receipt)
}
