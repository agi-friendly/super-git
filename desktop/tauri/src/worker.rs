//! A single request per process keeps the Git environment out of the GUI.
//! The parent owns both the grant and the lifetime of the Git process tree.
use std::env;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::reader::{Library, Page, ReadRequest, Repository};

const INPUT: usize = 64 * 1024;
const OUTPUT: usize = 5 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(45);
const FAILED: &str = "The isolated history reader could not complete this request.";
const GIT: &str = "Git was not found in a supported installation directory on PATH.";
const LIMIT: &str = "The request or history exceeds the reader limits.";
const CANCELLED: &str = "History request cancelled.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Source {
    Practice(PathBuf),
    Folder(PathBuf),
}

impl Source {
    pub fn practice(&self) -> bool {
        matches!(self, Self::Practice(_))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Operation {
    Catalog,
    Read {
        identity: String,
        request: ReadRequest,
    },
}

pub fn catalog(source: &Source, cancel: &AtomicBool) -> Result<Vec<Repository>, String> {
    invoke(source, Operation::Catalog, cancel)
}

pub fn read(
    source: &Source,
    identity: &str,
    request: ReadRequest,
    cancel: &AtomicBool,
) -> Result<Page, String> {
    invoke(
        source,
        Operation::Read {
            identity: identity.to_owned(),
            request,
        },
        cancel,
    )
}

const OFFLINE: &[(&str, &str)] = &[
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_ATTR_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_PAGER", "cat"),
    ("GIT_TRACE2", "0"),
    ("GIT_TRACE2_EVENT", "0"),
    ("GIT_TRACE2_PERF", "0"),
];

fn git_path() -> Result<OsString, String> {
    // Discard empty entries, the working directory, user shims and unrelated
    // tools. A missing Git must fail here before the OS tries another lookup.
    let supplied = env::var_os("PATH").ok_or(GIT)?;
    env::split_paths(&supplied)
        .find(|dir| platform::trusted_git(dir))
        .map(PathBuf::into_os_string)
        .ok_or_else(|| GIT.to_string())
}

fn command(home: &Path) -> Result<Command, String> {
    let mut command = Command::new(env::current_exe().map_err(|_| FAILED)?);
    command
        .arg("--worker")
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_clear()
        .env("PATH", git_path()?)
        // Core removes explicit Git config paths. Empty HOME + XDG prevent
        // falling back to the user's global settings in that case too.
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("TMPDIR", home)
        .env("LC_ALL", "C")
        .envs(OFFLINE.iter().copied());
    platform::configure(&mut command, home)?;
    Ok(command)
}

fn bytes(input: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    input
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| FAILED)?;
    if data.len() > limit {
        return Err(LIMIT.into());
    }
    Ok(data)
}

// A caller may set TMPDIR to a subdirectory of the very checkout we are
// about to read. Refuse before creating even a transient worker home there.
fn check_scratch(path: &Path) -> Result<(), String> {
    for parent in path.ancestors() {
        if parent
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
        {
            return Err(FAILED.into());
        }
        match std::fs::symlink_metadata(parent.join(".git")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            _ => return Err(FAILED.into()),
        }
    }
    Ok(())
}

fn invoke<T: DeserializeOwned>(
    source: &Source,
    operation: Operation,
    cancel: &AtomicBool,
) -> Result<T, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let data = serde_json::to_vec(&(source, operation)).map_err(|_| FAILED)?;
    if data.len() > INPUT {
        return Err(LIMIT.into());
    }
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let temp = env::temp_dir().canonicalize().map_err(|_| FAILED)?;
    check_scratch(&temp)?;
    let home = builder
        .prefix("sg-history-")
        .tempdir_in(&temp)
        .map_err(|_| FAILED)?;
    let child = command(home.path())?.spawn().map_err(|_| FAILED)?;
    exchange(child, data, cancel)
}

fn exchange<T: DeserializeOwned>(
    mut child: Child,
    data: Vec<u8>,
    cancel: &AtomicBool,
) -> Result<T, String> {
    // No request bytes are sent until the whole tree can be stopped.
    let tree = match platform::Tree::attach(&child) {
        Ok(tree) => tree,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    let mut input = child.stdin.take().expect("piped stdin");
    let output = child.stdout.take().expect("piped stdout");
    let response = thread::scope(|threads| {
        // Either pipe can exceed OS capacity. Keep the supervising thread
        // free to stop an unresponsive reader even during the initial write.
        let writer = threads.spawn(move || input.write_all(&data));
        let reader = threads.spawn(move || bytes(output, OUTPUT));
        let started = Instant::now();
        loop {
            let abort = if cancel.load(Ordering::Acquire) {
                CANCELLED
            } else if started.elapsed() >= TIMEOUT {
                "History request timed out. Retry or choose a narrower branch."
            } else {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => break,
                    Ok(Some(_)) => return Err(FAILED.to_string()),
                    Ok(None) => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => FAILED,
                }
            };
            // The group leader is still ours and has not been reaped.
            tree.stop();
            let _ = child.kill();
            let _ = child.wait();
            return Err(abort.to_string());
        }
        writer.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
        reader.join().map_err(|_| FAILED)?
    })?;
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    serde_json::from_slice::<Result<T, String>>(&response).map_err(|_| FAILED)?
}

fn reply(value: Result<impl Serialize, String>) -> Result<(), String> {
    let response = serde_json::to_vec(&value).map_err(|_| FAILED)?;
    if response.len() > OUTPUT {
        return Err(LIMIT.into());
    }
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(&response)
        .and_then(|_| stdout.flush())
        .map_err(|_| FAILED.into())
}

/// Private child path, before GUI initialization. Only reader-owned display
/// errors cross the pipe. Never serialize process diagnostics or OS errors.
pub fn serve() -> Result<(), String> {
    if OFFLINE
        .iter()
        .any(|(k, v)| env::var_os(k).as_deref() != Some(std::ffi::OsStr::new(v)))
        || env::vars_os().any(|(key, _)| {
            let name = key.to_string_lossy().to_ascii_uppercase();
            name.starts_with("GIT_") && !OFFLINE.iter().any(|(allowed, _)| name == *allowed)
        })
        || env::var_os("PATH") != Some(git_path()?)
        || env::var_os("HOME") != env::var_os("XDG_CONFIG_HOME")
        || env::var_os("HOME").is_none()
    {
        return Err(FAILED.into());
    }
    let input = bytes(io::stdin().lock(), INPUT)?;
    let (source, operation): (Source, Operation) =
        serde_json::from_slice(&input).map_err(|_| FAILED)?;
    let library = match (&source, &operation) {
        (Source::Practice(root), Operation::Catalog) => Library::practice(root),
        (Source::Folder(path), Operation::Catalog) => Library::folder(path),
        (Source::Practice(root), Operation::Read { identity, request }) => {
            Library::practice_member(root, request.repo, identity)
        }
        (Source::Folder(path), Operation::Read { identity, .. }) => {
            Library::folder_bound(path, identity)
        }
    };
    match operation {
        Operation::Catalog => reply(library.map(|lib| lib.catalog())),
        Operation::Read { identity, request } => {
            reply(library.and_then(|lib| lib.read_bound(request, &identity)))
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::process::{kill_process_group, Pid, Signal};
    use std::os::unix::process::CommandExt;

    pub fn trusted_git(dir: &Path) -> bool {
        let Some(root) = dir.to_str().and_then(|path| match path {
            "/opt/homebrew/bin" => Some("/opt/homebrew/Cellar/git"),
            "/usr/local/bin" => Some("/usr/local/Cellar/git"),
            "/usr/bin" | "/Library/Developer/CommandLineTools/usr/bin" => Some(path),
            _ => None,
        }) else {
            return false;
        };
        dir.join("git")
            .canonicalize()
            .is_ok_and(|path| path.starts_with(root) && path.is_file())
    }

    pub fn configure(command: &mut Command, _: &Path) -> Result<(), String> {
        command.process_group(0);
        Ok(())
    }

    pub struct Tree(Pid);

    impl Tree {
        pub fn attach(child: &Child) -> Result<Self, String> {
            Ok(Self(Pid::from_child(child)))
        }

        pub fn stop(&self) {
            let _ = kill_process_group(self.0, Signal::KILL);
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    pub fn trusted_git(dir: &Path) -> bool {
        let Some(name) = dir.to_str() else {
            return false;
        };
        if ![
            r"C:\Program Files\Git\cmd",
            r"C:\Program Files\Git\bin",
            r"C:\Program Files (x86)\Git\cmd",
            r"C:\Program Files (x86)\Git\bin",
        ]
        .iter()
        .any(|entry| name.eq_ignore_ascii_case(entry))
        {
            return false;
        }
        let git = dir.join("git.exe");
        git.is_file()
            && git.canonicalize().is_ok_and(|resolved| {
                resolved.to_str().is_some_and(|path| {
                    path.eq_ignore_ascii_case(&format!(r"\\?\{}", git.display()))
                })
            })
    }

    pub fn configure(command: &mut Command, home: &Path) -> Result<(), String> {
        // The executable directory may precede PATH in Windows lookup.
        let exe = env::current_exe().map_err(|_| FAILED)?;
        if exe
            .with_file_name("git.exe")
            .try_exists()
            .map_err(|_| FAILED)?
        {
            return Err(FAILED.into());
        }
        let system = env::var_os("SystemRoot").ok_or(FAILED)?;
        if !system
            .to_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(r"C:\Windows"))
        {
            return Err(FAILED.into());
        }
        command
            .creation_flags(CREATE_NO_WINDOW)
            .env("SystemRoot", system)
            .env("NoDefaultCurrentDirectoryInExePath", "1")
            .env("USERPROFILE", home)
            .env("TEMP", home)
            .env("TMP", home);
        Ok(())
    }

    pub struct Tree(OwnedHandle);

    impl Tree {
        pub fn attach(child: &Child) -> Result<Self, String> {
            // SAFETY: no inherited job handle or name; OwnedHandle is the
            // sole owner. All structures and handles outlive these calls.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return Err(FAILED.into());
                }
                let job = OwnedHandle::from_raw_handle(handle);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of_val(&limits) as u32,
                ) == 0
                    || AssignProcessToJobObject(handle, child.as_raw_handle()) == 0
                {
                    return Err(FAILED.into());
                }
                Ok(Self(job))
            }
        }

        pub fn stop(&self) {
            // SAFETY: the owned job stays open for the entire call.
            unsafe {
                TerminateJobObject(self.0.as_raw_handle(), 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_pipe_limit_and_oversize_rejection() {
        assert_eq!(bytes(&b"abc"[..], 3).unwrap(), b"abc");
        assert_eq!(bytes(&b"abcd"[..], 3).unwrap_err(), LIMIT);
        let source = Source::Folder(PathBuf::from("x".repeat(INPUT)));
        assert_eq!(
            catalog(&source, &AtomicBool::new(false)).unwrap_err(),
            LIMIT
        );
    }

    #[test]
    fn cancellation_precedes_worker_launch() {
        let source = Source::Practice(PathBuf::new());
        assert_eq!(
            catalog(&source, &AtomicBool::new(true)).unwrap_err(),
            CANCELLED
        );
    }

    #[test]
    fn no_relative_path_or_tool_shims() {
        for entry in ["", ".", "..", "bin", "/tmp/bin", "git", r"C:\Tools\Git\cmd"] {
            assert!(!platform::trusted_git(Path::new(entry)));
        }
    }
    #[test]
    fn temporary_home_cannot_live_under_a_checkout() {
        let temp = tempfile::tempdir().unwrap();
        let child = temp.path().join("nested");
        std::fs::create_dir(&child).unwrap();
        std::fs::write(temp.path().join(".git"), "invalid").unwrap();
        assert!(check_scratch(&child).is_err());
    }

    #[test]
    fn cancel_live_worker() {
        // This copy of the test binary serves as a deliberately stalled
        // child. No Git operation or pre-existing process is involved.
        const CHILD: &str = "SUPER_GIT_LOG_TEST_CHILD";
        if env::var_os(CHILD).is_some() {
            thread::sleep(Duration::from_secs(10));
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args(["--exact", "worker::tests::cancel_live_worker"])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        platform::configure(&mut command, home.path()).unwrap();
        let child = command.spawn().unwrap();
        let token = AtomicBool::new(false);
        let start = Instant::now();
        thread::scope(|threads| {
            threads.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                token.store(true, Ordering::Release);
            });
            let result: Result<String, _> = exchange(child, vec![0; INPUT], &token);
            assert_eq!(result.unwrap_err(), CANCELLED);
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
