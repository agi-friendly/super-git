//! Committed-file attribution only. No worktree bytes, revision expressions,
//! external drivers, or user-supplied Git options.
use super::*;
use crate::git::command::metrics::{self, Kind};
use crate::git::command::trace::TraceCommand;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::process::Stdio;
use std::time::{Duration, Instant};

pub mod range_trace;

const MAX_LINES: usize = 2_000;
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(15);
const INVALID: &str = "Cannot verify committed line attribution. Refresh Files.";
const OBJECTS: &str = "Cannot verify the ordinary local object store for Blame.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlameRequest {
    pub query: RefRequest,
    pub member_id: String,
    pub token: String,
    pub range: Option<LineRange>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LineRange {
    pub first: usize,
    pub last: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attribution {
    pub line: usize,
    pub origin_line: usize,
    pub revision: String,
    pub origin_token: String,
    pub origin_label: String,
    pub author: String,
    pub authored_at: i64,
    pub text: String,
}

/// A refusal/unsupported preview contains no invented attribution. A range
/// contains only the origins Git reported for those committed lines; it is
/// NOT the history of all edits to that range.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blame {
    pub selection: String,
    pub token: String,
    pub label: String,
    pub total_lines: Option<usize>,
    pub range: Option<LineRange>,
    pub lines: Vec<Attribution>,
    pub notice: Option<String>,
}

pub fn inspect(input: BlameRequest) -> Result<Blame> {
    let selection = input
        .query
        .selection
        .clone()
        .filter(|id| full_id(id))
        .ok_or_else(|| invalid(INVALID))?;
    if input.query.offset >= 200_000
        || input
            .query
            .scope
            .snapshot
            .as_ref()
            .is_none_or(String::is_empty)
        || input.query.git_dir != input.query.path.join(".git")
    {
        return Err(invalid("Choose a current standalone Files snapshot.").into());
    }
    let path = decode(&input.token)?;
    if path.is_empty() {
        return Err(invalid(INVALID_PATH).into());
    }
    let request = Request {
        query: input.query,
        member_id: input.member_id,
        token: input.token.clone(),
        action: Action::Blob,
        revision: None,
        parent: None,
    };
    let shallow = verify_row(&request, &selection)?;
    let repo = &request.query.path;
    let mut result = Blame {
        selection: selection.clone(),
        token: input.token,
        label: display(&path),
        total_lines: None,
        range: None,
        lines: vec![],
        notice: None,
    };
    let objects = request.query.git_dir.join("objects");
    let object_stamp = guard_objects(&objects)?;
    let entry = lookup(repo, &selection, &path)?;
    if entry.kind != "blob" {
        result.notice =
            Some("Blame supports regular committed files only; links are not followed.".into());
    } else if shallow {
        result.notice =
            Some("Blame unavailable for shallow history; origins could be incomplete.".into());
    } else {
        let mut preview = Files::default();
        blob(repo, &entry, &mut preview)?;
        if let Some(text) = preview.text {
            let lines: Vec<&str> = text.split_terminator('\n').collect();
            result.total_lines = Some(lines.len());
            if lines.is_empty() {
                if input.range.is_some() {
                    return Err(invalid("Choose a range in a nonempty committed file.").into());
                }
                result.notice = Some("Empty committed file.".into());
            } else if lines.len() > MAX_LINES {
                result.notice =
                    Some("Blame limited to committed files with at most 2,000 lines.".into());
            } else {
                let range = input.range.unwrap_or(LineRange {
                    first: 1,
                    last: lines.len(),
                });
                if range.first == 0 || range.last < range.first || range.last > lines.len() {
                    return Err(
                        invalid("Choose an inclusive line range inside this snapshot.").into(),
                    );
                }
                result.range = Some(range);
                if guard_objects(&objects)? != object_stamp {
                    return Err(invalid(OBJECTS).into());
                }
                let bare = Bare::new(&objects, selection.len())?;
                let mut git = bare.command();
                git.args([
                    "blame",
                    "--line-porcelain",
                    "--no-textconv",
                    "--root",
                    "--no-progress",
                    "--diff-algorithm=myers",
                    "-L",
                ])
                .arg(format!("{},{}", range.first, range.last))
                .args([selection.as_str(), "--"])
                .arg(argument(&path)?);
                let data = bounded_blame(git)?;
                result.lines = parse(&data, &lines, range, selection.len())?;
            }
        } else {
            result.notice = preview.notice;
        }
    }
    if guard_objects(&objects)? != object_stamp {
        return Err(invalid(OBJECTS).into());
    }
    verify_row(&request, &selection)?;
    if serde_json::to_vec(&result)?.len() as u64 > MAX_OUTPUT {
        return Err(invalid("Blame exceeds the display limit. Choose a narrower range.").into());
    }
    Ok(result)
}

// No real checkout config/index or working-tree files are visible to blame.
// This private minimal bare control directory references the already scoped
// object store read-only, not arbitrary command-line paths or Git config.
struct Bare {
    // Keep the verified private control paths pinned while Git runs, then
    // release these BEFORE the TempDir attempts automatic cleanup.
    #[cfg(windows)]
    _dos_control: super::super::windows_identity::GitDosDirectory,
    #[cfg(windows)]
    _private_files: Vec<super::super::windows_identity::Held>,
    _root: tempfile::TempDir,
    control: PathBuf,
    objects: PathBuf,
    empty: PathBuf,
    #[cfg(windows)]
    _dos_objects: super::super::windows_identity::GitDosDirectory,
}

impl Bare {
    fn new(objects: &Path, width: usize) -> Result<Self> {
        // Git for Windows does not resolve an extended path in
        // GIT_OBJECT_DIRECTORY as its verified ordinary DOS equivalent.
        // Convert only after a real raw DOS Win32 handle proves the same
        // native directory; keep both handles and ancestors through blame.
        #[cfg(windows)]
        let dos_objects = super::super::windows_identity::git_dos_directory(objects)?;
        #[cfg(windows)]
        let objects = dos_objects.path.clone();
        #[cfg(not(windows))]
        let objects = objects.to_owned();
        let root = tempfile::tempdir()?;
        let path = root.path();
        fs::create_dir(path.join("refs"))?;
        fs::create_dir(path.join("objects"))?;
        let head = b"ref: refs/heads/unused\n";
        fs::write(path.join("HEAD"), head)?;
        let config = match width {
            40 => "[core]\n repositoryformatversion=0\n bare=true\n",
            64 => "[core]\n repositoryformatversion=1\n bare=true\n[extensions]\n objectFormat=sha256\n",
            _ => return Err(invalid(INVALID).into()),
        };
        fs::write(path.join("config"), config)?;
        fs::write(path.join("empty"), b"")?;
        // Native desktop worker TEMP is itself a verified verbatim path.
        // Git for Windows also needs the private GIT_DIR, HOME and empty
        // config/mailmap paths in proven ordinary DOS spelling.
        #[cfg(windows)]
        let dos_control = super::super::windows_identity::git_dos_created_directory(path)?;
        #[cfg(windows)]
        let private_files = {
            let mut files = Vec::new();
            for (name, expected) in [
                ("HEAD", head.as_slice()),
                ("config", config.as_bytes()),
                ("empty", b"".as_slice()),
            ] {
                let held = super::super::windows_identity::read_exact(
                    &dos_control.canonical().join(name),
                )?;
                if held.read_bounded(64 * 1024)?.as_slice() != expected {
                    return Err(invalid(INVALID).into());
                }
                files.push(held);
            }
            files
        };
        #[cfg(windows)]
        let control = dos_control.path.clone();
        #[cfg(not(windows))]
        let control = path.to_owned();
        let empty = control.join("empty");
        Ok(Self {
            #[cfg(windows)]
            _dos_control: dos_control,
            #[cfg(windows)]
            _private_files: private_files,
            _root: root,
            control,
            objects,
            empty,
            #[cfg(windows)]
            _dos_objects: dos_objects,
        })
    }

    fn command(&self) -> Command {
        let root = self.control.as_path();
        let mut git = command(root);
        git.env_clear();
        // Keep only executable discovery / Windows system-loader essentials.
        // No inherited Git configuration, alternate store, mailmap, hooks,
        // trace destinations, attribute source or external diff settings.
        for key in ["PATH", "SystemRoot", "WINDIR"] {
            if let Some(value) = std::env::var_os(key) {
                git.env(key, value);
            }
        }
        git.current_dir(root)
            .env("TMPDIR", root)
            .env("TMP", root)
            .env("TEMP", root)
            .env("LC_ALL", "C")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_PAGER", "cat")
            .env("GIT_DIR", root)
            .env("GIT_OBJECT_DIRECTORY", &self.objects)
            .env("HOME", root)
            .env("USERPROFILE", root)
            .env("XDG_CONFIG_HOME", root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", &self.empty)
            .env("GIT_CONFIG_SYSTEM", &self.empty)
            .args(["-c", "core.attributesFile="])
            .arg("-c")
            .arg("mailmap.blob=")
            .arg("-c")
            .arg(format!("mailmap.file={}", self.empty.display()));
        git
    }
}

// Existing readers perform repository preflight; this operation additionally
// walks only the scoped object namespace. Reject reparse/symlink/hardlink,
// alternate/promisor storage and oversized enumeration. This is not an OS
// sandbox against a concurrent adversarial filesystem owner.
fn guard_objects(root: &Path) -> Result<[u8; 32]> {
    let _phase = metrics::start(Kind::Store);
    let mut pending = vec![(root.to_owned(), 0usize)];
    let mut remaining = 16_384usize;
    let deadline = Instant::now() + DEADLINE;
    let mut hash = Sha256::new();
    let admin = root.parent().ok_or_else(|| invalid(OBJECTS))?;
    let volume = object_identity(admin, &fs::symlink_metadata(admin)?, &mut Sha256::new())?;
    while let Some((path, depth)) = pending.pop() {
        if depth > 32 || Instant::now() >= deadline {
            return Err(invalid(OBJECTS).into());
        }
        let meta = fs::symlink_metadata(&path)?;
        if !meta.is_dir() || object_identity(&path, &meta, &mut hash)? != volume {
            return Err(invalid(OBJECTS).into());
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(&path)? {
            if remaining == 0 || Instant::now() >= deadline {
                return Err(invalid(OBJECTS).into());
            }
            remaining -= 1;
            entries.push(entry?.path());
        }
        entries.sort();
        for child in entries {
            let meta = fs::symlink_metadata(&child)?;
            if object_identity(&child, &meta, &mut hash)? != volume
                || child.file_name().is_some_and(|name| {
                    name.eq_ignore_ascii_case("alternates")
                        || name.eq_ignore_ascii_case("http-alternates")
                        || name
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .ends_with(".promisor")
                })
            {
                return Err(invalid(OBJECTS).into());
            }
            if meta.is_dir() {
                pending.push((child, depth + 1));
            }
        }
    }
    Ok(hash.finalize().into())
}
fn stamp_path(path: &Path, meta: &fs::Metadata, hash: &mut Sha256) -> Result<()> {
    let raw = path.as_os_str().as_encoded_bytes();
    hash.update((raw.len() as u64).to_be_bytes());
    hash.update(raw);
    hash.update(meta.len().to_be_bytes());
    hash.update([u8::from(meta.is_dir())]);
    // Include exact native time even before the Unix epoch.
    let time = meta.modified()?;
    let (sign, duration) = match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (0, d),
        Err(e) => (1, e.duration()),
    };
    hash.update([sign]);
    hash.update(duration.as_secs().to_be_bytes());
    hash.update(duration.subsec_nanos().to_be_bytes());
    Ok(())
}
#[cfg(unix)]
fn object_identity(path: &Path, meta: &fs::Metadata, hash: &mut Sha256) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    if !meta.is_dir() && !(meta.is_file() && meta.nlink() == 1) {
        return Err(invalid(OBJECTS).into());
    }
    stamp_path(path, meta, hash)?;
    hash.update(meta.dev().to_be_bytes());
    hash.update(meta.ino().to_be_bytes());
    hash.update(meta.ctime().to_be_bytes());
    hash.update(meta.ctime_nsec().to_be_bytes());
    Ok(meta.dev())
}

#[cfg(windows)]
fn object_identity(path: &Path, meta: &fs::Metadata, hash: &mut Sha256) -> Result<u64> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    if meta.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(invalid(OBJECTS).into());
    }
    let (canonical, _, id) = super::super::windows_identity::checked(path, false)?;
    if canonical.as_os_str() != path.as_os_str()
        || id.directory != meta.is_dir()
        || (!id.directory && id.links != 1)
    {
        return Err(invalid(OBJECTS).into());
    }
    stamp_path(path, meta, hash)?;
    hash.update(id.volume.to_be_bytes());
    hash.update(id.id);
    hash.update(id.created.to_be_bytes());
    hash.update(id.size.to_be_bytes());
    Ok(id.volume)
}

fn bounded_blame(command: Command) -> Result<Vec<u8>> {
    bounded_command_until(command, Instant::now() + DEADLINE)
}
fn bounded_command_until(mut command: Command, deadline: Instant) -> Result<Vec<u8>> {
    if Instant::now() >= deadline {
        return Err(invalid("Blame operation timed out.").into());
    }
    let (mut child, execution) = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .measured_spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| invalid(INVALID))?;
    let stderr = child.stderr.take().ok_or_else(|| invalid(INVALID))?;
    let out = std::thread::spawn(move || {
        let mut data = Vec::new();
        stdout
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let err =
        std::thread::spawn(move || std::io::copy(&mut stderr.take(4097), &mut std::io::sink()));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(execution);
    let data = out.join().map_err(|_| invalid(INVALID))??;
    let warnings = err.join().map_err(|_| invalid(INVALID))??;
    if !status.success() || warnings != 0 || data.len() as u64 > MAX_OUTPUT {
        return Err(
            invalid("Blame exceeded its limits or Git returned an incomplete result.").into(),
        );
    }
    Ok(data)
}

// Git's -c core.quotePath=true emits byte-preserving C strings for unusual
// paths. Decode octal and known escapes, rejecting ambiguous forms.
fn filename(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.first() != Some(&b'"') {
        check_path(raw)?;
        return Ok(raw.to_vec());
    }
    let raw = raw
        .strip_prefix(b"\"")
        .and_then(|r| r.strip_suffix(b"\""))
        .ok_or_else(|| invalid(INVALID))?;
    let mut output = vec![];
    let mut bytes = raw.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            if byte == b'"' {
                return Err(invalid(INVALID).into());
            }
            output.push(byte);
            continue;
        }
        let escaped = bytes.next().ok_or_else(|| invalid(INVALID))?;
        let decoded = match escaped {
            b'\\' | b'"' => escaped,
            b'a' => 7,
            b'b' => 8,
            b't' => 9,
            b'n' => 10,
            b'v' => 11,
            b'f' => 12,
            b'r' => 13,
            b'0'..=b'3' => {
                let b = bytes
                    .next()
                    .filter(|b| (b'0'..=b'7').contains(b))
                    .ok_or_else(|| invalid(INVALID))?;
                let c = bytes
                    .next()
                    .filter(|b| (b'0'..=b'7').contains(b))
                    .ok_or_else(|| invalid(INVALID))?;
                (escaped - b'0') * 64 + (b - b'0') * 8 + (c - b'0')
            }
            _ => return Err(invalid(INVALID).into()),
        };
        output.push(decoded);
    }
    check_path(&output)?;
    Ok(output)
}

fn parse(
    data: &[u8],
    expected: &[&str],
    range: LineRange,
    width: usize,
) -> Result<Vec<Attribution>> {
    let _phase = metrics::start(Kind::Parsing);
    let data = data.strip_suffix(b"\n").ok_or_else(|| invalid(INVALID))?;
    let mut records = data.split(|b| *b == b'\n');
    let mut lines = vec![];
    for line in range.first..=range.last {
        let header = std::str::from_utf8(records.next().ok_or_else(|| invalid(INVALID))?)
            .map_err(|_| invalid(INVALID))?;
        let parts: Vec<_> = header.split(' ').collect();
        if !(3..=4).contains(&parts.len())
            || parts[0].len() != width
            || !full_id(parts[0])
            || parts[0].bytes().all(|b| b == b'0')
        {
            return Err(invalid(INVALID).into());
        }
        let origin_line = parts[1].parse::<usize>().map_err(|_| invalid(INVALID))?;
        if origin_line == 0
            || parts[2].parse::<usize>().ok() != Some(line)
            || (parts.len() == 4
                && parts[3]
                    .parse::<usize>()
                    .ok()
                    .is_none_or(|n| n == 0 || n > range.last - line + 1))
        {
            return Err(invalid(INVALID).into());
        }
        let mut path: Option<Vec<u8>> = None;
        let mut author = None;
        let mut authored_at = None;
        loop {
            let record = records.next().ok_or_else(|| invalid(INVALID))?;
            if let Some(text) = record.strip_prefix(b"\t") {
                if text != expected[line - 1].as_bytes() {
                    return Err(invalid(INVALID).into());
                }
                let origin = path.ok_or_else(|| invalid(INVALID))?;
                lines.push(Attribution {
                    line,
                    origin_line,
                    revision: parts[0].to_owned(),
                    origin_token: encode(&origin),
                    origin_label: display(&origin),
                    author: author.ok_or_else(|| invalid(INVALID))?,
                    authored_at: authored_at.ok_or_else(|| invalid(INVALID))?,
                    text: expected[line - 1].to_owned(),
                });
                break;
            }
            if let Some(raw) = record.strip_prefix(b"filename ") {
                if path.is_some() {
                    return Err(invalid(INVALID).into());
                }
                path = Some(filename(raw)?);
            } else if let Some(raw) = record.strip_prefix(b"author ") {
                if author.is_some() || raw.len() > 4096 {
                    return Err(invalid(INVALID).into());
                }
                author = Some(
                    std::str::from_utf8(raw)
                        .map_err(|_| invalid(INVALID))?
                        .to_owned(),
                );
            } else if let Some(raw) = record.strip_prefix(b"author-time ") {
                if authored_at.is_some() {
                    return Err(invalid(INVALID).into());
                }
                authored_at = Some(
                    std::str::from_utf8(raw)
                        .map_err(|_| invalid(INVALID))?
                        .parse::<i64>()
                        .map_err(|_| invalid(INVALID))?,
                );
            } else if record == b"boundary" || record == b"ignored" || record == b"unblamable" {
                return Err(invalid("Blame contains an incomplete or ignored origin.").into());
            }
        }
    }
    if records.next().is_some() {
        return Err(invalid(INVALID).into());
    }
    Ok(lines)
}

#[cfg(all(test, unix))]
mod tests;

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::git::log::refs::Scope;
    use crate::git::log::{read_desktop_log, LogRequest};

    fn git(root: &Path, args: &[&str]) -> String {
        let result = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Native Blame Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env("GIT_TEMPLATE_DIR", "")
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn real_windows_old_revision_blame_uses_verified_dos_object_directory() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        git(&root, &["init", "-q", "-b", "main", "--template="]);
        let name = "안내 Guide.txt";
        fs::write(root.join(name), b"first\r\nsecond\r\nthird").unwrap();
        git(&root, &["add", "--", name]);
        git(&root, &["commit", "-qm", "first"]);
        let old = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join(name), b"first\r\nchanged\r\nthird").unwrap();
        git(&root, &["add", "--", name]);
        git(&root, &["commit", "-qm", "second"]);
        fs::write(root.join(name), b"uncommitted\n").unwrap();
        let index = fs::read(root.join(".git/index")).unwrap();
        let bare = Bare::new(&root.join(".git/objects"), 40).unwrap();
        let scratch = bare._root.path().to_owned();
        assert!(bare.control.is_dir() && scratch.is_dir());
        drop(bare);
        assert!(
            !scratch.exists(),
            "private bare cleanup must release all native handles first"
        );
        let page = read_desktop_log(LogRequest {
            path: root.clone(),
            family: None,
            git_dir: None,
            cursor: None,
            selection: None,
            metadata_only: false,
            include_changes: false,
        })
        .unwrap();
        let request = BlameRequest {
            query: RefRequest {
                path: page.path,
                git_dir: page.git_dir,
                family: page.family,
                instance: page.instance,
                selection: Some(old.clone()),
                head: page.head,
                branch: page.branch,
                scope: Scope {
                    kind: "head".into(),
                    name: None,
                    snapshot: page.snapshot,
                },
                offset: 0,
            },
            member_id: page.member_id,
            token: encode(name.as_bytes()),
            range: Some(LineRange { first: 2, last: 3 }),
        };
        let result = inspect(request).unwrap();
        assert_eq!(result.total_lines, Some(3));
        assert_eq!(result.lines.len(), 2);
        assert_eq!(result.lines[0].text, "second\r");
        assert_eq!(result.lines[0].revision, old);
        assert_eq!(result.lines[1].text, "third");
        assert_eq!(result.lines[1].origin_token, encode(name.as_bytes()));
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        assert_eq!(fs::read(root.join(name)).unwrap(), b"uncommitted\n");
    }
}
