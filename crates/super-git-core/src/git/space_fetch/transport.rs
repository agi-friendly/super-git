//! Both transports validate a private bare receiver before importing objects.
//! No Git process sees a source URL, credentials or a remote configuration.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempDir};

use super::client::valid_branch;

mod baseline;
mod smart;
#[cfg(test)]
mod tests;

type Check<T> = Result<T, &'static str>;
const SOURCE: &str =
    "Use a complete local SHA-1 bare repository without hooks, links or custom settings.";
const INVALID: &str = "The requested branch or its Git objects could not be verified.";
const STORE: &str = "The local object store cannot safely receive a verified pack.";
const TEMP: &str = "Could not prepare private storage for the local fetch.";
const SIZE_LIMIT: u64 = 512 * 1024 * 1024;
const LIMIT: &str = "The bare repository exceeds the local fetch inspection limit.";

pub(super) struct Download {
    _private: TempDir,
    receiver: PathBuf,
    pub(super) tips: Vec<String>,
    pack: Artifact,
    index: Artifact,
    // A second branch can fast-forward to another approved baseline tip
    // without transferring an object. Its validated empty pack stays private.
    empty: bool,
}

impl Download {
    pub(super) fn repository(&self) -> &Path {
        &self.receiver
    }

    pub(super) fn import(&self, common: &Path) -> Check<()> {
        if self.empty {
            return Ok(());
        }
        let objects = common.join("objects");
        let directory = objects.join("pack");
        if !canonical_dir(common) || !canonical_dir(&objects) || !canonical_dir(&directory) {
            return Err(STORE);
        }
        check_objects(&objects, None).map_err(|_| STORE)?;
        let (pack, index) = match (
            self.pack.prepare(&directory)?,
            self.index.prepare(&directory)?,
        ) {
            (None, None) => return Ok(()),
            (Some(pack), Some(index)) => (pack, index),
            _ => return Err(STORE),
        };
        // Git discovers packs through the .idx. Publish the durable data
        // first, leaving at worst an inert .pack if interrupted in between.
        self.pack.publish(pack, &directory)?;
        self.index.publish(index, &directory)
    }
}

pub(super) fn download_https(
    connection: &super::https::Connection,
    branches: &[String],
    common: &Path,
    bases: Option<&[String]>,
    cached: Option<&[String]>,
    revalidate: impl FnOnce() -> Check<()>,
) -> Check<(Option<Download>, super::Transfer)> {
    smart::download(
        branches,
        common,
        bases,
        cached,
        revalidate,
        || connection.advertise(),
        |request, destination| connection.receive(request, destination),
    )
}

fn private_directory(base: &Path) -> Check<TempDir> {
    let private = tempfile::tempdir_in(base).map_err(|_| TEMP)?;
    fs::set_permissions(private.path(), fs::Permissions::from_mode(0o700)).map_err(|_| TEMP)?;
    Ok(private)
}

// Bootstrap a matching clone without asking the server for a full pack.
pub(super) fn verify_local(common: &Path, tips: &[String]) -> Check<()> {
    let base = fs::canonicalize(std::env::temp_dir()).map_err(|_| TEMP)?;
    let private = private_directory(&base)?;
    baseline::prepare(common, tips, &private.path().join("baseline.git"))
}

pub(super) fn download(remote: &Path, branches: &[String]) -> Check<Download> {
    if !canonical_dir(remote)
        || !(1..=4).contains(&branches.len())
        || !branches.iter().all(|name| valid_branch(name))
    {
        return Err(SOURCE);
    }
    let base = fs::canonicalize(std::env::temp_dir()).map_err(|_| TEMP)?;
    if base.starts_with(remote) {
        return Err(TEMP);
    }
    let private = private_directory(&base)?;
    let sender = private.path().join("sender.git");
    let receiver = private.path().join("receiver.git");
    bare(&sender, &branches[0])?;
    bare(&receiver, &branches[0])?;

    let tips = project(remote, &sender, branches)?;
    let mut fetch = git(&receiver);
    fetch
        .env("GIT_ALLOW_PROTOCOL", "file")
        .args([
            "-c",
            "fetch.fsckObjects=true",
            "-c",
            "fetch.unpackLimit=1",
            "-c",
            "pack.writeReverseIndex=false",
            "fetch",
            "--quiet",
            "--atomic",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-auto-maintenance",
            "--no-write-fetch-head",
            "--no-prune",
            "--no-write-commit-graph",
            "--no-progress",
            "--refmap=",
            "--",
        ])
        .arg(&sender);
    for name in branches {
        fetch.arg(format!("refs/heads/{name}:refs/heads/{name}"));
    }
    if !fetch.status().map_err(|_| INVALID)?.success() {
        return Err("Git could not fetch the reviewed branches into private storage.");
    }
    verified_download(private, receiver, branches, tips)
}

fn verified_download(
    private: TempDir,
    receiver: PathBuf,
    branches: &[String],
    tips: Vec<String>,
) -> Check<Download> {
    if tips.len() != branches.len() {
        return Err(INVALID);
    }
    for (name, id) in branches.iter().zip(&tips) {
        let tip = output(git(&receiver).args([
            "show-ref",
            "--verify",
            "--hash",
            &format!("refs/heads/{name}"),
        ]))?;
        if tip.trim_end() != id
            || output(git(&receiver).args(["cat-file", "-t", id]))? != "commit\n"
        {
            return Err(INVALID);
        }
    }

    // Both routes must produce one self-contained pack, even for a single
    // commit. Never import loose, partial or extra packs.
    let files = pack_files(&receiver.join("objects/pack"))?;
    let [data, idx] = files.as_slice() else {
        return Err(INVALID);
    };
    let pack = Artifact::capture(data)?;
    let index = Artifact::capture(idx)?;
    check_integrity(&receiver, true)?;
    Ok(Download {
        _private: private,
        receiver,
        tips,
        pack,
        index,
        empty: false,
    })
}

fn git(repo: &Path) -> Command {
    let mut command = Command::new(super::git_program());
    command
        .current_dir(repo)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", repo)
        .env("TMPDIR", repo.parent().unwrap_or(repo))
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TRACE2", "0")
        .env("GIT_TRACE2_EVENT", "0")
        .env("GIT_TRACE2_PERF", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .arg("--git-dir")
        .arg(repo)
        .args([
            "--no-pager",
            "--no-lazy-fetch",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
        ]);
    command
}

fn output(command: &mut Command) -> Check<String> {
    let result = command
        .stdout(Stdio::piped())
        .output()
        .map_err(|_| INVALID)?;
    if !result.status.success() {
        return Err(INVALID);
    }
    String::from_utf8(result.stdout).map_err(|_| INVALID)
}

fn bare(repo: &Path, head: &str) -> Check<()> {
    for subdir in ["objects/pack", "objects/info", "refs/heads"] {
        fs::create_dir_all(repo.join(subdir)).map_err(|_| TEMP)?;
    }
    fs::write(
        repo.join("config"),
        "[core]\nrepositoryformatversion = 0\nbare = true\n",
    )
    .map_err(|_| TEMP)?;
    fs::write(repo.join("HEAD"), format!("ref: refs/heads/{head}\n")).map_err(|_| TEMP)
}

fn canonical_dir(path: &Path) -> bool {
    path.is_absolute()
        && path.is_dir()
        && fs::canonicalize(path).is_ok_and(|actual| actual.as_os_str() == path.as_os_str())
}

fn hex(name: &str, length: usize) -> bool {
    name.len() == length
        && name
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn open_file(path: &Path) -> Check<File> {
    let before = fs::symlink_metadata(path).map_err(|_| SOURCE)?;
    if !before.is_file()
        || before.nlink() != 1
        || fs::canonicalize(path).map_err(|_| SOURCE)? != path
    {
        return Err(SOURCE);
    }
    let file = File::open(path).map_err(|_| SOURCE)?;
    let opened = file.metadata().map_err(|_| SOURCE)?;
    if opened.dev() != before.dev() || opened.ino() != before.ino() || opened.nlink() != 1 {
        return Err(SOURCE);
    }
    Ok(file)
}

fn text_file(path: &Path) -> Check<String> {
    let mut text = String::new();
    open_file(path)?
        .take(256 * 1024 + 1)
        .read_to_string(&mut text)
        .map_err(|_| SOURCE)?;
    if text.len() > 256 * 1024 || text.contains('\0') {
        return Err(SOURCE);
    }
    Ok(text)
}

fn config(remote: &Path, sender: &Path) -> Check<()> {
    // Parse the bytes as an inert data file. Includes and command-valued
    // settings are rejected, and this file is never installed as Git config.
    let raw = text_file(&remote.join("config"))?;
    let copy = sender.join("source-settings");
    fs::write(&copy, raw).map_err(|_| TEMP)?;
    let fields = output(
        git(sender)
            .args(["config", "--no-includes", "-z", "--file"])
            .arg(copy)
            .arg("--list"),
    )?;
    let mut keys = BTreeSet::new();
    for field in fields.split_terminator('\0') {
        let (key, value) = field.split_once('\n').ok_or(SOURCE)?;
        if !keys.insert(key) {
            return Err(SOURCE);
        }
        match key {
            "core.repositoryformatversion" if value == "0" => {}
            "core.bare" if value == "true" => {}
            "core.filemode" | "core.ignorecase" | "core.precomposeunicode" | "core.symlinks"
                if matches!(value, "true" | "false") => {}
            "user.name" | "user.email" => {}
            _ => return Err(SOURCE),
        }
    }
    if !keys.contains("core.bare") || !keys.contains("core.repositoryformatversion") {
        return Err(SOURCE);
    }
    Ok(())
}

fn project(remote: &Path, sender: &Path, branches: &[String]) -> Check<Vec<String>> {
    config(remote, sender)?;
    let head = text_file(&remote.join("HEAD"))?;
    if !head
        .strip_suffix('\n')
        .and_then(|value| value.strip_prefix("ref: refs/heads/"))
        .is_some_and(valid_branch)
        || !canonical_dir(&remote.join("refs"))
    {
        return Err(SOURCE);
    }
    let mut loose = BTreeMap::new();
    let mut packed = BTreeMap::new();
    for entry in fs::read_dir(remote).map_err(|_| SOURCE)? {
        let path = entry.map_err(|_| SOURCE)?.path();
        match filename(&path)? {
            "HEAD" | "config" => {}
            "objects" => check_objects(&path, Some(&sender.join("objects")))?,
            "description" | "gc.log" | "FETCH_HEAD" | "ORIG_HEAD" => {
                open_file(&path)?;
            }
            "packed-refs" => {
                for line in text_file(&path)?.lines() {
                    if line.starts_with("# pack-refs with:") {
                        continue;
                    }
                    if let Some(peeled) = line.strip_prefix('^') {
                        if !hex(peeled, 40) {
                            return Err(SOURCE);
                        }
                        continue;
                    }
                    let (id, name) = line.split_once(' ').ok_or(SOURCE)?;
                    if !hex(id, 40)
                        || !name.starts_with("refs/")
                        || name.starts_with("refs/replace/")
                        || packed.insert(name.to_owned(), id.to_owned()).is_some()
                    {
                        return Err(SOURCE);
                    }
                }
            }
            "refs" | "branches" | "hooks" | "logs" | "info" => {
                walk(&path, |file| {
                    let relative = file.strip_prefix(remote).map_err(|_| SOURCE)?;
                    if relative.starts_with("hooks")
                        && file.extension().is_none_or(|ext| ext != "sample")
                        || relative == Path::new("info/grafts")
                        || relative.starts_with("refs/replace")
                    {
                        return Err(SOURCE);
                    }
                    if relative.starts_with("refs/heads") {
                        let name = relative.to_str().ok_or(SOURCE)?;
                        let value = text_file(file)?;
                        let id = value.strip_suffix('\n').ok_or(SOURCE)?;
                        if !hex(id, 40) {
                            return Err(SOURCE);
                        }
                        loose.insert(name.to_owned(), id.to_owned());
                    }
                    Ok(())
                })?;
            }
            _ => return Err(SOURCE),
        }
    }
    let mut tips = Vec::new();
    for branch in branches {
        let name = format!("refs/heads/{branch}");
        let id = loose
            .get(&name)
            .or_else(|| packed.get(&name))
            .ok_or("Remote branch missing. Nothing pruned.")?;
        let path = sender.join(name);
        fs::create_dir_all(path.parent().ok_or(TEMP)?).map_err(|_| TEMP)?;
        let mut file = File::create_new(path).map_err(|_| SOURCE)?;
        writeln!(file, "{id}").map_err(|_| TEMP)?;
        tips.push(id.clone());
    }
    check_integrity(sender, false)?;
    Ok(tips)
}

fn walk(dir: &Path, mut visit: impl FnMut(&Path) -> Check<()>) -> Check<()> {
    let mut pending = vec![dir.to_owned()];
    let mut remaining = 100_000;
    while let Some(parent) = pending.pop() {
        if !canonical_dir(&parent) {
            return Err(SOURCE);
        }
        for entry in fs::read_dir(parent).map_err(|_| SOURCE)? {
            if remaining == 0 {
                return Err(LIMIT);
            }
            remaining -= 1;
            let path = entry.map_err(|_| SOURCE)?.path();
            let metadata = fs::symlink_metadata(&path).map_err(|_| SOURCE)?;
            if metadata.is_dir() {
                pending.push(path);
            } else if metadata.is_file() && metadata.nlink() == 1 {
                visit(&path)?;
            } else {
                return Err(SOURCE);
            }
        }
    }
    Ok(())
}

fn filename(path: &Path) -> Check<&str> {
    path.file_name().and_then(|s| s.to_str()).ok_or(SOURCE)
}

fn pack_files(directory: &Path) -> Check<Vec<PathBuf>> {
    if !canonical_dir(directory) {
        return Err(SOURCE);
    }
    let mut packs = BTreeSet::new();
    let mut indexes = BTreeSet::new();
    let mut sidecars = BTreeSet::new();
    for entry in fs::read_dir(directory).map_err(|_| SOURCE)? {
        let path = entry.map_err(|_| SOURCE)?.path();
        let (name, suffix) = filename(&path)?.split_once('.').ok_or(SOURCE)?;
        if !name.strip_prefix("pack-").is_some_and(|id| hex(id, 40)) {
            return Err(SOURCE);
        }
        match suffix {
            "idx" => {
                indexes.insert(name.to_owned());
            }
            "pack" => {
                packs.insert(name.to_owned());
            }
            "rev" | "bitmap" => {
                sidecars.insert(name.to_owned());
            }
            _ => return Err(SOURCE),
        }
    }
    if packs != indexes || !sidecars.is_subset(&packs) {
        return Err(SOURCE);
    }
    Ok(packs
        .iter()
        .flat_map(|name| {
            [
                directory.join(format!("{name}.pack")),
                directory.join(format!("{name}.idx")),
            ]
        })
        .collect())
}

fn check_objects(source: &Path, copy_to: Option<&Path>) -> Check<()> {
    // Snapshot only regular object data. Keep alternates, partial-clone
    // metadata and auxiliary indexes out of the sender's trust boundary.
    pack_files(&source.join("pack"))?;
    let mut remaining = SIZE_LIMIT;
    walk(source, |path| {
        let relative = path.strip_prefix(source).map_err(|_| SOURCE)?;
        let parent = relative
            .parent()
            .and_then(|dir| dir.to_str())
            .ok_or(SOURCE)?;
        let name = filename(path)?;
        match parent {
            "info" if matches!(name, "packs" | "commit-graph") => return Ok(()),
            "pack" if name.ends_with(".rev") || name.ends_with(".bitmap") => return Ok(()),
            "pack" if name.ends_with(".pack") || name.ends_with(".idx") => {}
            other if hex(other, 2) && hex(name, 38) => {}
            _ => return Err(SOURCE),
        }
        if let Some(dest) = copy_to {
            let file = open_file(path)?;
            let size = file.metadata().map_err(|_| SOURCE)?.len();
            remaining = remaining.checked_sub(size).ok_or(LIMIT)?;
            let output = dest.join(relative);
            fs::create_dir_all(output.parent().ok_or(TEMP)?).map_err(|_| TEMP)?;
            let mut target = File::create_new(output).map_err(|_| TEMP)?;
            if std::io::copy(&mut file.take(size + 1), &mut target).map_err(|_| TEMP)? != size {
                return Err(SOURCE);
            }
        }
        Ok(())
    })
}

// Bound local validation as well as transport. Always reap an unsuccessful
// child before allowing its private directory to disappear.
fn wait_for(mut child: Child, deadline: Instant) -> Check<()> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err(INVALID)
                }
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(INVALID);
            }
        }
    }
}

fn check_integrity(repo: &Path, only_reachable: bool) -> Check<()> {
    let mode = if only_reachable {
        "--unreachable"
    } else {
        "--no-dangling"
    };
    // A clean check is silent. Reject even the first diagnostic without
    // buffering unbounded or potentially private data from a broken store.
    let (mut reader, writer) = std::io::pipe().map_err(|_| TEMP)?;
    let mut check = git(repo)
        .args([
            "fsck",
            "--full",
            "--strict",
            "--no-progress",
            "--no-reflogs",
            mode,
        ])
        .stdout(writer.try_clone().map_err(|_| TEMP)?)
        .stderr(writer)
        .spawn()
        .map_err(|_| INVALID)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let (sender, result) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = sender.send(matches!(reader.read(&mut [0]), Ok(0)));
    });
    if result.recv_timeout(deadline.saturating_duration_since(Instant::now())) != Ok(true) {
        let _ = check.kill();
        let _ = check.wait();
        return Err(INVALID);
    }
    wait_for(check, deadline)
}

struct Artifact {
    source: PathBuf,
    digest: [u8; 32],
}

impl Artifact {
    fn capture(source: &Path) -> Check<Self> {
        Ok(Self {
            source: source.to_owned(),
            digest: Self::copy_and_hash(source, std::io::sink())?,
        })
    }

    fn copy_and_hash(path: &Path, mut destination: impl Write) -> Check<[u8; 32]> {
        let mut file = open_file(path).map_err(|_| STORE)?;
        let mut hash = Sha256::new();
        let mut remaining = SIZE_LIMIT;
        let mut bytes = [0u8; 65536];
        loop {
            let n = file.read(&mut bytes).map_err(|_| STORE)?;
            if n == 0 {
                break;
            }
            remaining = remaining.checked_sub(n as u64).ok_or(LIMIT)?;
            hash.update(&bytes[..n]);
            destination.write_all(&bytes[..n]).map_err(|_| STORE)?;
        }
        Ok(hash.finalize().into())
    }

    fn prepare(&self, directory: &Path) -> Check<Option<NamedTempFile>> {
        let destination = directory.join(filename(&self.source)?);
        match fs::symlink_metadata(&destination) {
            Ok(_) if Self::copy_and_hash(&destination, std::io::sink())? == self.digest => {
                return Ok(None)
            }
            Ok(_) => return Err(STORE),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(STORE),
        }
        let mut staged = NamedTempFile::new_in(directory).map_err(|_| STORE)?;
        if Self::copy_and_hash(&self.source, &mut staged)? != self.digest {
            return Err(STORE);
        }
        staged.as_file().sync_all().map_err(|_| STORE)?;
        Ok(Some(staged))
    }

    fn publish(&self, file: NamedTempFile, directory: &Path) -> Check<()> {
        if !canonical_dir(directory) {
            return Err(STORE);
        }
        let expected = file.as_file().metadata().map_err(|_| STORE)?;
        let actual = fs::symlink_metadata(file.path()).map_err(|_| STORE)?;
        if !actual.is_file()
            || actual.nlink() != 1
            || expected.dev() != actual.dev()
            || expected.ino() != actual.ino()
        {
            return Err(STORE);
        }
        let destination = directory.join(filename(&self.source)?);
        file.persist_noclobber(&destination).map_err(|_| STORE)?;
        if Self::copy_and_hash(&destination, std::io::sink())? != self.digest {
            return Err(STORE);
        }
        File::open(directory)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| STORE)
    }
}
