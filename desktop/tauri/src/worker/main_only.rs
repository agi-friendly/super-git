//! The native Organizer can ask about one main checkout. Its request is
//! deliberately not a variant of the ordinary worker or the sealed trial.
use super::{
    bytes, command, cost, exchange_observed, reply, scratch, verify_environment, CANCELLED, FAILED,
    INPUT, LIMIT,
};
use crate::changes::settings::require_local;
use rustix::fs::{fstat, FileType};
use rustix::process::{geteuid, getpgrp, getpid, getppid, Pid};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::env;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use super_git_core::git::log::{
    catalog::{inspect_primary, Primary},
    primary_page::{self, Page, Seed, Witness},
};

const UNAVAILABLE: &str = "Cannot verify the main checkout and its local refs.";
const HISTORY: &str = "Cannot verify this HEAD history within the isolated reader limits (128 MiB stored, 200,000 objects).";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    owner: u32,
    task: Task,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Task {
    Inspect { path: PathBuf },
    History { grant: Box<Primary>, read: Read },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Read {
    Count,
    Page { offset: usize, oldest: bool },
    Seed,
    Proof,
}

pub(crate) fn main_inspect(path: &Path, cancel: &AtomicBool) -> Result<Primary, String> {
    let grant: Primary = invoke(Task::Inspect { path: path.into() }, cancel)?;
    if grant.path.as_os_str() != path.as_os_str()
        || grant.git_dir.as_os_str() != path.join(".git").as_os_str()
    {
        return Err(UNAVAILABLE.into());
    }
    Ok(grant)
}

pub(crate) fn main_count(grant: &Primary, cancel: &AtomicBool) -> Result<usize, String> {
    history(grant, Read::Count, cancel)
}

pub(crate) fn main_page(
    grant: &Primary,
    offset: usize,
    oldest: bool,
    cancel: &AtomicBool,
) -> Result<Page, String> {
    history(grant, Read::Page { offset, oldest }, cancel)
}

pub(crate) fn main_seed(grant: &Primary, cancel: &AtomicBool) -> Result<Seed, String> {
    history(grant, Read::Seed, cancel)
}

pub(crate) fn main_proof(grant: &Primary, cancel: &AtomicBool) -> Result<Witness, String> {
    history(grant, Read::Proof, cancel)
}

fn history<T: DeserializeOwned>(
    grant: &Primary,
    read: Read,
    cancel: &AtomicBool,
) -> Result<T, String> {
    invoke(
        Task::History {
            grant: Box::new(grant.clone()),
            read,
        },
        cancel,
    )
}

fn invoke<T: DeserializeOwned>(task: Task, cancel: &AtomicBool) -> Result<T, String> {
    if !crate::STANDARD_ORGANIZER || crate::timing::active() {
        return Err(FAILED.into());
    }
    let current = || {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.to_owned());
        }
        Ok(())
    };
    current()?;
    let data = serde_json::to_vec(&Request {
        owner: std::process::id(),
        task,
    })
    .map_err(|_| FAILED)?;
    if data.len() > INPUT {
        return Err(LIMIT.into());
    }
    let home = scratch(true)?;
    let mut cmd = command(home.path(), "--main-reader")?;
    current()?;
    let child = cmd.spawn().map_err(|_| FAILED)?;
    let span = crate::timing::Span::start("worker", "primary-log");
    exchange_observed(child, data, cancel, current, &span)
}

// Match kernel-reported executable paths without following any pathname
// from the request. The installed executable itself is a trust assumption.
fn executable(pid: Pid) -> Result<Vec<u8>, String> {
    unsafe extern "C" {
        fn proc_pidpath(pid: i32, buffer: *mut std::ffi::c_void, size: u32) -> i32;
    }
    // Darwin PROC_PIDPATHINFO_MAXSIZE.
    let mut path = [0u8; 4096];
    // SAFETY: proc_pidpath writes at most the supplied buffer length and
    // retains no pointer. Reject absent or unterminated paths.
    if unsafe {
        proc_pidpath(
            pid.as_raw_pid(),
            path.as_mut_ptr().cast(),
            path.len() as u32,
        )
    } <= 0
    {
        return Err(FAILED.into());
    }
    let result = std::ffi::CStr::from_bytes_until_nul(&path)
        .map_err(|_| FAILED)?
        .to_bytes();
    if !result.starts_with(b"/") {
        return Err(FAILED.into());
    }
    Ok(result.to_owned())
}

fn owner() -> Result<Pid, String> {
    let parent = getppid().ok_or(FAILED)?;
    if !crate::STANDARD_ORGANIZER
        || parent.is_init()
        || getpgrp() != getpid()
        || executable(parent)? != executable(getpid())?
        || FileType::from_raw_mode(fstat(io::stdin()).map_err(|_| FAILED)?.st_mode)
            != FileType::Fifo
        || FileType::from_raw_mode(fstat(io::stdout()).map_err(|_| FAILED)?.st_mode)
            != FileType::Fifo
    {
        return Err(FAILED.into());
    }
    Ok(parent)
}

fn verify_home(home: &Path) -> Result<(), String> {
    require_local(home)?;
    let meta = std::fs::symlink_metadata(home).map_err(|_| FAILED)?;
    if !home
        .file_name()
        .is_some_and(|s| s.as_encoded_bytes().starts_with(b"sg-history-"))
        || !meta.is_dir()
        || meta.uid() != geteuid().as_raw()
        || meta.mode() & 0o077 != 0
        || home.read_dir().map_err(|_| FAILED)?.next().is_some()
    {
        return Err(FAILED.into());
    }
    Ok(())
}

pub(crate) fn serve_main() -> Result<(), String> {
    // A caller launching this mode from a shell cannot authorize a read by
    // manufacturing an environment, path, PID or JSON approval.
    let parent = owner()?;
    verify_environment(false)?;
    let home = env::current_dir().map_err(|_| FAILED)?;
    if env::var_os(cost::SWITCH).is_some()
        || ["HOME", "TMPDIR", "XDG_CONFIG_HOME"]
            .iter()
            .any(|key| env::var_os(key).as_deref() != Some(home.as_os_str()))
    {
        return Err(FAILED.into());
    }
    verify_home(&home)?;
    let input = bytes(io::stdin().lock(), INPUT)?;
    let request: Request = serde_json::from_slice(&input).map_err(|_| FAILED)?;
    if request.owner != parent.as_raw_pid() as u32 || getppid() != Some(parent) {
        return Err(FAILED.into());
    }
    match request.task {
        Task::Inspect { path } => reply(inspect(&path)),
        Task::History { grant, read } => {
            // The core repeats the grant proof on both sides of the read.
            // No working-tree or user Git settings reach the private store.
            local_main(&grant.path)?;
            match read {
                Read::Count => reply(primary_page::count(&grant).map_err(|_| HISTORY.into())),
                Read::Page { offset, oldest } => {
                    reply(primary_page::read(&grant, offset, oldest).map_err(|_| HISTORY.into()))
                }
                Read::Seed => reply(primary_page::build_index(&grant).map_err(|_| HISTORY.into())),
                Read::Proof => reply(primary_page::observe(&grant).map_err(|_| HISTORY.into())),
            }
        }
    }
}

fn local_main(root: &Path) -> Result<(), String> {
    require_local(root)
        .and_then(|_| require_local(&root.join(".git")))
        .map_err(|_| UNAVAILABLE.into())
}

fn inspect(path: &Path) -> Result<Primary, String> {
    local_main(path)?;
    let grant = inspect_primary(path).map_err(|_| UNAVAILABLE)?;
    // Even a valid observation must fit in the next request with its
    // framing and page coordinates. Never trim a ref or linked record.
    if serde_json::to_vec(&grant).map_err(|_| FAILED)?.len() > INPUT - 256 {
        return Err(LIMIT.into());
    }
    Ok(grant)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::process::Stdio;

    #[test]
    fn main_only_is_a_separate_pipe_protocol() {
        let request = Request {
            owner: std::process::id(),
            task: Task::Inspect {
                path: "untrusted".into(),
            },
        };
        let packet = serde_json::to_vec(&request).unwrap();
        assert!(
            serde_json::from_slice::<(crate::worker::Source, crate::worker::Operation)>(&packet)
                .is_err()
        );
        let ordinary = br#"[{"Folder":"untrusted"},"Catalog"]"#;
        assert!(serde_json::from_slice::<Request>(ordinary).is_err());
        for task in [
            serde_json::json!({"Inspect":{"path":"untrusted", "accepted":true}}),
            serde_json::json!({"PrimarySeed":{}}),
            serde_json::json!({"History":{"read":"Count","path":"untrusted"}}),
            serde_json::json!({"Catalog":{}}),
        ] {
            assert!(serde_json::from_value::<Task>(task).is_err());
        }
        assert!(main_inspect(Path::new("untrusted"), &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn same_binary_child_also_needs_the_owners_pipes() {
        const CHECK: &str = "SG_TEST_MAIN_PIPE";
        if let Some(child) = env::var_os(CHECK) {
            let approved = crate::STANDARD_ORGANIZER && child == "piped";
            assert_eq!(owner().is_ok(), approved);
            verify_environment(false).unwrap();
            verify_home(&env::current_dir().unwrap()).unwrap();
            return;
        }
        // Use the test executable in its own group. No repository or app
        // profile is needed to verify the platform's provenance checks.
        for role in ["piped", "null"] {
            let home = scratch(true).unwrap();
            let mut child = command(home.path(), "--exact").unwrap();
            child
                .arg("worker::main_only::tests::same_binary_child_also_needs_the_owners_pipes")
                .env(CHECK, role);
            if role == "null" {
                child.stdin(Stdio::null());
            }
            let result = child.output().unwrap();
            assert!(result.status.success(), "child failed for {role}");
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
        }
    }

    #[test]
    fn scratch_and_git_directory_must_be_private_or_local_as_required() {
        let home = scratch(true).unwrap();
        let root = home.path();
        verify_home(root).unwrap();
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o750)).unwrap();
        assert!(verify_home(root).is_err());
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let destination = root.join("other");
        std::fs::create_dir(&destination).unwrap();
        assert!(verify_home(root).is_err());
        assert!(local_main(root).is_err());
        let marker = root.join(".git");
        symlink(&destination, &marker).unwrap();
        assert!(local_main(root).is_err());
        assert!(inspect(root).is_err());
        let redirected = root.join("alias");
        std::fs::create_dir(destination.join(".git")).unwrap();
        symlink(&destination, &redirected).unwrap();
        assert!(local_main(&redirected).is_err());
        local_main(&destination).unwrap();
    }
}
