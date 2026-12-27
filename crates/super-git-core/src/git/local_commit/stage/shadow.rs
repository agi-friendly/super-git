use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use super::{invalid, Git, Result, StageInput, StageReview};
use crate::git::log::{bounded_output, filters::WorktreeGit};

// Let Git apply its normal file mode and line-ending rules, but give it a
// disposable index and object database. Even write-tree stays private.
pub(super) struct Shadow {
    _temp: tempfile::TempDir,
    root: PathBuf,
    admin: PathBuf,
    index: PathBuf,
    objects: PathBuf,
    alternate: PathBuf,
    blobs: BTreeSet<String>,
    original_time: SystemTime,
    pub(super) index_time: SystemTime,
}

// Git uses the index file timestamp to detect same-size edits made within
// its timestamp resolution. A fresh copy can make a dirty entry look clean.
fn write_index(path: &std::path::Path, data: &[u8], time: SystemTime) -> Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(data)?;
    file.set_modified(time)?;
    Ok(())
}

impl Shadow {
    pub(super) fn new(input: &StageInput, old: &[u8]) -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let index = temp.path().join("index");
        let original_time = fs::metadata(input.git_dir.join("index"))?.modified()?;
        write_index(&index, old, original_time)?;
        let objects = temp.path().join("objects");
        fs::create_dir(&objects)?;
        let alternate = Git::default().run_path_in(
            &input.path,
            [
                "--no-lazy-fetch",
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ],
        )?;
        std::env::join_paths([&alternate]).map_err(|_| invalid("Unsupported object directory."))?;
        Ok(Self {
            _temp: temp,
            root: input.path.clone(),
            admin: input.git_dir.clone(),
            index,
            objects,
            alternate,
            original_time,
            index_time: original_time,
            blobs: BTreeSet::new(),
        })
    }

    fn command(&self) -> Command {
        let mut cmd = Git::default().write_command();
        cmd.arg("-C")
            .arg(&self.root)
            .arg("--git-dir")
            .arg(&self.admin)
            .arg("--work-tree")
            .arg(&self.root)
            .args([
                "--no-lazy-fetch",
                "--no-replace-objects",
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.splitIndex=false",
                "-c",
                "core.untrackedCache=false",
                "-c",
                "gc.auto=0",
            ])
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .env("GIT_INDEX_FILE", &self.index)
            .env("GIT_OBJECT_DIRECTORY", &self.objects)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.alternate);
        cmd
    }

    fn run(&self, args: &[&str], paths: &[String]) -> Result<Vec<u8>> {
        let out = self.command().args(args).args(paths).output()?;
        if !out.status.success() {
            return Err(invalid(format!(
                "Cannot review the exact selection with git {}. Reload the target.",
                args[0]
            ))
            .into());
        }
        Ok(out.stdout)
    }

    fn tree(&self) -> Result<String> {
        let result = self.run(&["write-tree"], &[])?;
        let id = std::str::from_utf8(&result).unwrap_or("").trim();
        if !matches!(id.len(), 40 | 64) || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid("Expected a Git tree ID.").into());
        }
        Ok(id.to_owned())
    }

    fn delta(&self, from: &str, to: &str) -> Result<BTreeSet<String>> {
        let names = self.run(
            &[
                "diff-tree",
                "-r",
                "--no-renames",
                "--ignore-submodules=none",
                "--no-commit-id",
                "--name-only",
                "-z",
                from,
                to,
                "--",
            ],
            &[],
        )?;
        let text = std::str::from_utf8(&names).map_err(|_| invalid("Non-UTF-8 Git path."))?;
        Ok(text.split_terminator('\0').map(str::to_owned).collect())
    }

    fn patch(&self, from: &str, to: &str) -> Result<String> {
        let mut child = self
            .command()
            .args([
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--ignore-submodules=none",
                from,
                to,
                "--",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()?;
        let mut data = Vec::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut data);
        if read.is_err() || data.len() > 1024 * 1024 {
            let _ = child.kill();
        }
        let status = child.wait()?;
        read?;
        if !status.success() || data.len() > 1024 * 1024 {
            return Err(invalid("Cannot show a complete staging diff within 1 MiB.").into());
        }
        let text = String::from_utf8(data).map_err(|_| invalid("Non-UTF-8 patch."))?;
        if text.contains('\0') || text.lines().any(|s| s.starts_with("Binary files ")) {
            return Err(invalid("Binary changes cannot be staged here.").into());
        }
        Ok(text)
    }

    fn entries(&self, paths: &[String]) -> Result<BTreeSet<String>> {
        let bytes = self.run(&["ls-files", "--stage", "-z", "--"], paths)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid("Non-UTF-8 path."))?;
        let mut blobs = BTreeSet::new();
        for row in text.split_terminator('\0') {
            let (meta, name) = row
                .split_once('\t')
                .ok_or_else(|| invalid("Malformed index entry."))?;
            let fields: Vec<_> = meta.split(' ').collect();
            if fields.len() != 3
                || fields[2] != "0"
                || !paths.iter().any(|p| p == name)
                || !matches!(fields[0], "100644" | "100755")
                || !fields[1].bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(invalid("Only individual regular files are supported.").into());
            }
            blobs.insert(fields[1].to_owned());
        }
        Ok(blobs)
    }

    pub(super) fn stage(&mut self, old: &[u8], review: &mut StageReview) -> Result<Vec<u8>> {
        let paths = &review.paths;
        let view = WorktreeGit::new(&self.root, &self.admin, Some(&review.head))?;
        self.entries(paths)?;
        review.before_tree = self.tree()?;
        // Never install a cache-tree that points to the temporary object store.
        write_index(&self.index, old, self.original_time)?;
        // Never reopen the original config after checking attributes. Keep
        // the add confined to the private index and disposable blob store.
        let mut add = Git::default().write_command();
        view.isolate(&mut add);
        add.arg("-C")
            .arg(&self.root)
            .args([
                "--no-lazy-fetch",
                "--no-replace-objects",
                "--literal-pathspecs",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.splitIndex=false",
                "-c",
                "core.untrackedCache=false",
                "-c",
                "gc.auto=0",
                "add",
                "--all",
                "--",
            ])
            .args(paths)
            .env("GIT_INDEX_FILE", &self.index)
            .env("GIT_OBJECT_DIRECTORY", &self.objects)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &self.alternate);
        bounded_output(add, None, 0)?;
        view.recheck()?;
        self.index_time = fs::metadata(&self.index)?.modified()?;
        let candidate = fs::read(&self.index)?;
        self.blobs = self.entries(paths)?;
        review.after_tree = self.tree()?;
        let expected: BTreeSet<_> = paths.iter().cloned().collect();
        if self.delta(&review.before_tree, &review.after_tree)? != expected {
            return Err(invalid("The staged delta would change a different path set.").into());
        }
        let staged = self.delta(&review.head, &review.after_tree)?;
        if !expected.is_subset(&staged) {
            return Err(invalid(
                "This choice would unstage an existing change. Keep the staged version.",
            )
            .into());
        }
        review.patch = self.patch(&review.before_tree, &review.after_tree)?;
        if review
            .patch
            .lines()
            .filter(|line| line.starts_with("diff --git "))
            .count()
            != paths.len()
        {
            return Err(invalid("The staging patch is incomplete.").into());
        }
        Ok(candidate)
    }

    pub(super) fn store_blobs(&self) -> Result<()> {
        // Promote only the bytes reviewed above; never reread a changing
        // working file into the live index. Git verifies the object IDs.
        for oid in &self.blobs {
            let data = self.run(&["cat-file", "blob", oid], &[])?;
            let mut child = self
                .command()
                .env_remove("GIT_OBJECT_DIRECTORY")
                .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
                .args(["hash-object", "-w", "--stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let sent = child.stdin.take().unwrap().write_all(&data);
            let out = child.wait_with_output()?;
            sent?;
            if !out.status.success() || out.stdout != format!("{oid}\n").as_bytes() {
                return Err(invalid(
                    "Could not verify a staged blob. The index was not installed.",
                )
                .into());
            }
        }
        Ok(())
    }
}
