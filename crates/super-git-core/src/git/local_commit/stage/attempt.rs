//! An approved plan describes content, not a unique installation. A lost
//! reply may be attributed only to an independently issued native attempt.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;

use rustix::fs::{mkdirat, open, openat, unlinkat, AtFlags, Mode, OFlags};
use serde::Deserialize;

use super::{
    authorize, exists, hash, install, invalid, unique_branch, verified_target, Result, StageInput,
    StageReceipt,
};
use crate::git::desktop_index::Snapshot;

const UNKNOWN: &str =
    "Cannot verify this staging attempt. Inspect the index and receipts. Do not retry.";
const DIRECTORY: &str = "super-git-stage";
const PENDING: &str = "pending.json";
const MAX_RECORD: usize = 1024 * 1024;

fn validate(plan: &str, attempt: &str) -> Result<()> {
    let hex = |b: u8| b.is_ascii_hexdigit() && !b.is_ascii_uppercase();
    if plan.len() != 64
        || !plan.bytes().all(hex)
        || attempt.len() != 36
        || !attempt.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            14 => b == b'4',
            19 => matches!(b, b'8' | b'9' | b'a' | b'b'),
            _ => hex(b),
        })
    {
        return Err(invalid("A full stage plan and fresh native attempt ID are required.").into());
    }
    Ok(())
}

/// After dispatch, an error does not prove that the index was unchanged.
/// The caller persists the native UUID before dispatch and never resubmits it.
pub fn execute_attempt(
    input: &StageInput,
    plan_id: &str,
    confirmed: bool,
    replace_staged: bool,
    attempt: &str,
) -> Result<StageReceipt> {
    validate(plan_id, attempt)?;
    authorize(input, plan_id, confirmed, replace_staged)?;
    let receipt = install::execute(input, plan_id, Some(attempt))?;
    if reconcile_attempt(input, plan_id, attempt)? != receipt {
        return Err(invalid(UNKNOWN).into());
    }
    Ok(receipt)
}

/// A completed installation is recoverable only while its exact index is
/// current. Later working-file edits are independent and must not be restored.
pub fn reconcile_attempt(input: &StageInput, plan_id: &str, attempt: &str) -> Result<StageReceipt> {
    validate(plan_id, attempt)?;
    input.verify_member()?;
    let admin = File::from(
        open(&input.git_dir, flags() | OFlags::DIRECTORY, Mode::empty())
            .map_err(io::Error::from)?,
    );
    let claim = Claim::open(input, plan_id, attempt, &admin)?;
    let receipt = claim.completed(input, plan_id)?;
    let page = verified_target(input, false)?;
    unique_branch(input, &page)?;
    if page.path.as_os_str() != input.path.as_os_str()
        || page.git_dir.as_os_str() != input.git_dir.as_os_str()
        || page.family != input.family
        || claim.completed(input, plan_id)? != receipt
    {
        return Err(invalid(UNKNOWN).into());
    }
    input.verify_member()?;
    Ok(receipt)
}

fn flags() -> OFlags {
    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    receipt: StageReceipt,
    backup: String,
    binding: String,
}

pub(super) struct Claim {
    dir: File,
    issued: String,
    completed: String,
    digest: String,
}

impl Claim {
    fn open(input: &StageInput, plan: &str, attempt: &str, admin: &File) -> Result<Self> {
        let dir = File::from(
            openat(admin, DIRECTORY, flags() | OFlags::DIRECTORY, Mode::empty())
                .map_err(io::Error::from)?,
        );
        let meta = dir.metadata()?;
        let owner = admin.metadata()?;
        if meta.dev() != owner.dev() || meta.uid() != owner.uid() || meta.mode() & 0o022 != 0 {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(Self {
            dir,
            issued: format!("attempt-{attempt}.issued"),
            completed: format!("attempt-{attempt}.json"),
            digest: hash(&serde_json::to_vec(&(
                "super-git.stage-attempt.v1",
                attempt,
                plan,
                input,
            ))?),
        })
    }

    // Consume once, under index.lock and before the locked plan rebuild.
    // Even a later refusal must leave this attempt ineligible for reuse.
    pub(super) fn issue(
        input: &StageInput,
        plan: &str,
        attempt: &str,
        admin: &File,
    ) -> Result<Self> {
        input.verify_member()?;
        match mkdirat(admin, DIRECTORY, Mode::RWXU) {
            Ok(()) => admin.sync_all()?,
            Err(rustix::io::Errno::EXIST) => (),
            Err(err) => return Err(io::Error::from(err).into()),
        }
        let claim = Self::open(input, plan, attempt, admin)?;
        if exists(&input.git_dir.join(DIRECTORY).join(&claim.completed))? {
            return Err(invalid(UNKNOWN).into());
        }
        claim.create(&claim.issued, claim.digest.as_bytes())?;
        claim.verify(input)?;
        Ok(claim)
    }

    fn create(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let mode = Mode::RUSR | Mode::WUSR;
        let flags =
            OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::CREATE | OFlags::EXCL;
        let mut file = File::from(openat(&self.dir, name, flags, mode).map_err(io::Error::from)?);
        file.write_all(bytes)?;
        file.sync_all()?;
        self.dir.sync_all()?;
        Ok(())
    }

    fn read(&self, name: &str, limit: usize) -> Result<Vec<u8>> {
        let file =
            File::from(openat(&self.dir, name, flags(), Mode::empty()).map_err(io::Error::from)?);
        let meta = file.metadata()?;
        let dir = self.dir.metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.len() > limit as u64
            || meta.dev() != dir.dev()
            || meta.uid() != dir.uid()
            || meta.mode() & 0o077 != 0
        {
            return Err(invalid(UNKNOWN).into());
        }
        let mut bytes = Vec::new();
        (&file).take(meta.len() + 1).read_to_end(&mut bytes)?;
        let now = file.metadata()?;
        if bytes.len() as u64 != meta.len()
            || now.nlink() != 1
            || (now.ctime(), now.ctime_nsec()) != (meta.ctime(), meta.ctime_nsec())
        {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(bytes)
    }

    fn check_owner(&self, input: &StageInput) -> Result<()> {
        input.verify_member()?;
        let live = fs::symlink_metadata(input.git_dir.join(DIRECTORY))?;
        let held = self.dir.metadata()?;
        if (live.dev(), live.ino()) != (held.dev(), held.ino())
            || live.mode() & 0o022 != 0
            || self.read(&self.issued, 64)? != self.digest.as_bytes()
        {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(())
    }

    pub(super) fn bind_pending(&self, mut data: serde_json::Value) -> serde_json::Value {
        data["issued"] = serde_json::Value::String(self.issued.clone());
        data
    }

    pub(super) fn verify(&self, input: &StageInput) -> Result<()> {
        self.check_owner(input)?;
        if exists(&input.git_dir.join(DIRECTORY).join(&self.completed))? {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(())
    }

    fn verify_backup(&self, backup: &str, receipt: &StageReceipt) -> Result<()> {
        let valid = backup
            .strip_prefix("before-")
            .and_then(|s| s.strip_suffix(".index"))
            .is_some_and(|s| {
                !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        if !valid
            || receipt.previous_index == receipt.staged_index
            || hash(&self.read(backup, 8 * 1024 * 1024)?) != receipt.previous_index
        {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(())
    }

    pub(super) fn verify_pending(
        &self,
        input: &StageInput,
        backup: &str,
        receipt: &StageReceipt,
        pending: &[u8],
    ) -> Result<()> {
        self.verify(input)?;
        self.verify_backup(backup, receipt)?;
        if self.read(PENDING, MAX_RECORD)? != pending {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(())
    }

    // The hash detects damaged or misplaced records on a trusted host.
    // Bind the live inode and change time as well as bytes: two attempts
    // can independently produce the same staging result.
    fn binding(&self, input: &StageInput, backup: &str, receipt: &StageReceipt) -> Result<String> {
        let stamp = || {
            let index = fs::symlink_metadata(input.git_dir.join("index"))?;
            Ok::<_, io::Error>((index.dev(), index.ino(), index.ctime(), index.ctime_nsec()))
        };
        let before = stamp()?;
        let live = Snapshot::capture(&input.git_dir)?;
        live.verify(input.head.len() / 2, false)?;
        if hash(live.bytes()) != receipt.staged_index || stamp()? != before {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(hash(&serde_json::to_vec(&(
            "super-git.stage-complete.v1",
            &self.digest,
            backup,
            receipt,
            before,
        ))?))
    }

    pub(super) fn publish(
        &self,
        input: &StageInput,
        backup: &str,
        receipt: &StageReceipt,
        pending: &[u8],
    ) -> Result<()> {
        self.verify_pending(input, backup, receipt, pending)?;
        let binding = self.binding(input, backup, receipt)?;
        let data = serde_json::to_vec(&serde_json::json!({
            "backup": backup, "receipt": receipt, "binding": binding,
        }))?;
        self.create(&self.completed, &data)?;
        if self.read(&self.completed, MAX_RECORD)? != data
            || self.read(PENDING, MAX_RECORD)? != pending
        {
            return Err(invalid(UNKNOWN).into());
        }
        self.check_owner(input)
    }

    pub(super) fn clear_pending(&self) -> Result<()> {
        unlinkat(&self.dir, PENDING, AtFlags::empty()).map_err(io::Error::from)?;
        self.dir.sync_all()?;
        Ok(())
    }

    fn require_idle(&self, input: &StageInput) -> Result<()> {
        self.check_owner(input)?;
        let dir = input.git_dir.join("super-git-commits");
        if exists(&input.git_dir.join("index.lock"))?
            || exists(&input.git_dir.join("HEAD.lock"))?
            || exists(&input.git_dir.join(DIRECTORY).join(PENDING))?
            || (exists(&dir)?
                && (!fs::symlink_metadata(&dir)?.is_dir() || exists(&dir.join(PENDING))?))
        {
            return Err(invalid(UNKNOWN).into());
        }
        Ok(())
    }

    fn completed(&self, input: &StageInput, plan: &str) -> Result<StageReceipt> {
        self.require_idle(input)?;
        let record: Record = serde_json::from_slice(&self.read(&self.completed, MAX_RECORD)?)?;
        let receipt = record.receipt;
        let mut paths = input.selected.clone();
        paths.sort();
        if receipt.plan_id != plan
            || receipt.paths != paths
            || self.binding(input, &record.backup, &receipt)? != record.binding
        {
            return Err(invalid(UNKNOWN).into());
        }
        self.verify_backup(&record.backup, &receipt)?;
        self.require_idle(input)?;
        Ok(receipt)
    }
}
