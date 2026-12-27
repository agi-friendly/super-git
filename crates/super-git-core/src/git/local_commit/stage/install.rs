use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::{
    exists, fingerprint, hash, inspect, invalid, prepare, Candidate, Git, Result, StageInput,
    StageReceipt,
};

struct IndexLock {
    file: File,
    path: PathBuf,
    installed: bool,
}

impl IndexLock {
    fn acquire(dir: &Path) -> Result<Self> {
        if !cfg!(unix) {
            return Err(invalid("Selective staging requires Unix file locks.").into());
        }
        let path = dir.join("index.lock");
        let file = File::create_new(&path)
            .map_err(|_| invalid("The index is busy. Check the other Git operation."))?;
        Ok(Self {
            file,
            path,
            installed: false,
        })
    }

    fn owned(&self) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (Ok(ours), Ok(now)) = (self.file.metadata(), fs::symlink_metadata(&self.path))
            else {
                return false;
            };
            (ours.dev(), ours.ino()) == (now.dev(), now.ino())
        }
        #[cfg(not(unix))]
        {
            false
        }
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        if self.owned() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(super) fn execute_locked(input: &StageInput, id: &str) -> Result<StageReceipt> {
    let mut lock = IndexLock::acquire(&input.git_dir)?;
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
        install(input, candidate, &mut lock)
    })();
    // Closing stdin also aborts if Git cannot accept an explicit abort.
    let _ = writeln!(request, "abort");
    drop(request);
    let _ = child.wait();
    result
}

fn install(input: &StageInput, candidate: Candidate, lock: &mut IndexLock) -> Result<StageReceipt> {
    let dir = input.git_dir.join("super-git-stage");
    if !exists(&dir)? {
        fs::create_dir(&dir)?;
    }
    if !fs::symlink_metadata(&dir)?.is_dir() {
        return Err(invalid("Invalid staging receipt directory.").into());
    }
    let index = input.git_dir.join("index");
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
    candidate.objects.store_blobs()?;
    let fresh = inspect(input)?;
    if fresh.working_hash != review.working_hash
        || fresh.overwrites != review.overwrites
        || fresh.remaining_staged != review.remaining_staged
    {
        return Err(invalid("The chosen versions changed. Review again.").into());
    }
    let mut record = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(
        &mut record,
        &serde_json::json!({
            "receipt": receipt, "backup": backup_name, "branch": input.branch, "head": input.head
        }),
    )?;
    record.as_file().sync_all()?;
    let (_, backup_path) = backup.keep().map_err(|e| e.error)?;
    record.persist_noclobber(&pending).map_err(|e| e.error)?;
    let install_result = (|| -> Result<()> {
        File::open(&dir)?.sync_all()?;
        if !lock.owned()
            || !input.git_dir.join("HEAD.lock").is_file()
            || fs::read(&index)? != old
            || fs::read(replacement.path())? != candidate.index
            || fingerprint(&input.path, &review.paths)? != review.working_hash
        {
            return Err(invalid("Staging cancelled. The reviewed state changed.").into());
        }
        replacement.persist(&index).map_err(|err| err.error)?;
        lock.installed = true;
        File::open(&input.git_dir)?.sync_all()?;
        if fs::read(&index)? != candidate.index {
            return Err(invalid("Index verification failed.").into());
        }
        fs::rename(&pending, backup_path.with_extension("json"))?;
        Ok(())
    })();
    if install_result.is_err() {
        if lock.installed {
            return Err(invalid("Staging outcome uncertain. Check the index and super-git-stage/pending.json. Do not retry.").into());
        }
        fs::remove_file(&pending)?;
    }
    install_result?;
    Ok(receipt)
}
