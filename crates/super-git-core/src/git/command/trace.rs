//! Separate opt-in observers for the commit journal and Manager diagnostics.
//! Only fixed labels cross this boundary. Never copy arguments or output.
use std::cell::RefCell;
use std::io;
use std::process::{Child, Command, ExitStatus, Output};
use std::time::Instant;

use serde::Serialize;

use super::metrics::{self, Kind, Span};

#[derive(Serialize)]
pub struct Entry {
    command: &'static str,
    exit_code: Option<i32>,
    elapsed_ms: u64,
}

thread_local! {
    static RECORDS: RefCell<Option<Vec<Entry>>> = const { RefCell::new(None) };
}

pub fn capture<T>(operation: impl FnOnce() -> T) -> (T, Vec<Entry>) {
    let previous = RECORDS.replace(Some(Vec::new()));
    let result = operation();
    let entries = RECORDS.replace(previous).unwrap_or_default();
    (result, entries)
}

fn label(command: &Command) -> Option<&'static str> {
    if command.get_program() != "git" {
        return None;
    }
    let mut args = command.get_args();
    // Only parse the global options our builders use. An option value, path
    // or branch that looks like a Git verb must never be mistaken for one.
    let verb = loop {
        match args.next()?.to_str()? {
            "-C" | "-c" | "--git-dir" | "--work-tree" => {
                args.next()?;
            }
            "--no-lazy-fetch" | "--no-replace-objects" | "--literal-pathspecs" => {}
            verb => break verb,
        }
    };
    let mut flags = args.take_while(|arg| *arg != "--");
    Some(match verb {
        "rev-parse" => "git rev-parse",
        "worktree" if flags.next()? == "list" => "git worktree list",
        "ls-files" => "git ls-files",
        "status" => "git status",
        "symbolic-ref" => "git symbolic-ref",
        "var" => "git var",
        "config" => "git config",
        "diff" if flags.any(|arg| arg == "--cached") => "git diff --cached",
        "diff" => "git diff",
        "diff-index" => "git diff-index",
        "diff-tree" => "git diff-tree",
        "read-tree" => "git read-tree",
        "update-index" => "git update-index",
        "write-tree" => "git write-tree",
        "commit-tree" => "git commit-tree",
        "cat-file" => "git cat-file",
        "check-ref-format" => "git check-ref-format",
        "update-ref" if flags.any(|arg| arg == "--stdin") => "git update-ref --stdin",
        "show-ref" => "git show-ref",
        "hash-object" if flags.any(|arg| arg == "--stdin") => "git hash-object --stdin",
        _ => return None,
    })
}

// These builders already select the Git executable (including absolute
// toolchain paths). Diagnostics need only its verb, never its location,
// environment, or the values following options. Keep this vocabulary
// separate from the user-visible Work History allowlist in label().
fn git_kind(command: &Command) -> Kind {
    let mut args = command.get_args();
    while let Some(arg) = args.next() {
        match arg.as_encoded_bytes() {
            b"-C" | b"-c" | b"--git-dir" | b"--work-tree" => {
                let _ = args.next();
            }
            b"--no-lazy-fetch"
            | b"--no-replace-objects"
            | b"--literal-pathspecs"
            | b"--no-pager"
            | b"--bare" => {}
            opt if opt.starts_with(b"--git-dir=") || opt.starts_with(b"--work-tree=") => {}
            b"rev-parse" => return Kind::RevParse,
            b"worktree" if args.next().is_some_and(|sub| sub == "list") => {
                return Kind::WorktreeList;
            }
            b"symbolic-ref" => return Kind::SymbolicRef,
            b"for-each-ref" => return Kind::ForEachRef,
            b"log" => return Kind::Log,
            b"ls-tree" => return Kind::LsTree,
            b"cat-file" => return Kind::CatFile,
            b"blame" => return Kind::Blame,
            b"rev-list" => return Kind::RevList,
            b"diff" => return Kind::Diff,
            b"diff-tree" => return Kind::DiffTree,
            b"status" => return Kind::Status,
            b"ls-files" => return Kind::LsFiles,
            b"config" => return Kind::Config,
            _ => return Kind::OtherGit,
        }
    }
    Kind::OtherGit
}

fn measure(command: &Command) -> Option<Span> {
    metrics::enabled().then(|| metrics::start(git_kind(command)))
}

pub(crate) trait TraceCommand {
    fn measured_output(&mut self) -> io::Result<Output>;
    fn measured_spawn(&mut self) -> io::Result<(Child, Option<Span>)>;
    fn traced_output(&mut self) -> io::Result<Output>;
    fn traced_spawn(&mut self) -> io::Result<(Child, Timer)>;
}

impl TraceCommand for Command {
    fn measured_output(&mut self) -> io::Result<Output> {
        let _execution = measure(self);
        self.output()
    }

    fn measured_spawn(&mut self) -> io::Result<(Child, Option<Span>)> {
        let execution = measure(self);
        Ok((self.spawn()?, execution))
    }

    fn traced_output(&mut self) -> io::Result<Output> {
        let start = Instant::now();
        let output = self.measured_output()?;
        Timer::started(self, start, None).finish(output.status);
        Ok(output)
    }

    fn traced_spawn(&mut self) -> io::Result<(Child, Timer)> {
        let start = Instant::now();
        let (child, execution) = self.measured_spawn()?;
        Ok((child, Timer::started(self, start, execution)))
    }
}

pub(crate) struct Timer {
    start: Instant,
    slot: Option<usize>,
    exit_code: Option<i32>,
    _execution: Option<Span>,
}

impl Timer {
    fn started(command: &Command, start: Instant, execution: Option<Span>) -> Self {
        // Record launch order: update-ref can remain alive while a second
        // review runs. A failed spawn has no row. An unknown exit stays null.
        let slot = RECORDS.with_borrow_mut(|records| {
            let rows = records.as_mut()?;
            rows.push(Entry {
                command: label(command)?,
                exit_code: None,
                elapsed_ms: 0,
            });
            Some(rows.len() - 1)
        });
        Self {
            start,
            slot,
            exit_code: None,
            _execution: execution,
        }
    }

    pub(crate) fn finish(mut self, status: ExitStatus) {
        self.exit_code = status.code();
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(slot) = self.slot {
            RECORDS.with_borrow_mut(|records| {
                if let Some(entry) = records.as_mut().and_then(|rows| rows.get_mut(slot)) {
                    entry.exit_code = self.exit_code;
                    entry.elapsed_ms = self.start.elapsed().as_millis() as u64;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[test]
    fn diagnostics_recognize_fixed_git_verbs_after_builder_options() {
        for (verb, kind) in [
            ("rev-parse", Kind::RevParse),
            ("symbolic-ref", Kind::SymbolicRef),
            ("for-each-ref", Kind::ForEachRef),
            ("log", Kind::Log),
            ("ls-tree", Kind::LsTree),
            ("cat-file", Kind::CatFile),
            ("blame", Kind::Blame),
            ("rev-list", Kind::RevList),
            ("diff", Kind::Diff),
            ("diff-tree", Kind::DiffTree),
            ("status", Kind::Status),
            ("ls-files", Kind::LsFiles),
            ("config", Kind::Config),
        ] {
            let mut command = Command::new("/usr/bin/git");
            command.env("GIT_DIR", "log").args([
                "-c",
                "core.fsmonitor=false",
                "-C",
                "status",
                "--no-pager",
                "--no-lazy-fetch",
                "--no-replace-objects",
                "--literal-pathspecs",
                "--git-dir=blame",
                "--work-tree=diff",
                verb,
                "--",
                "config",
            ]);
            assert_eq!(git_kind(&command), kind);
            assert_eq!(label(&command), None);
        }
        let mut command = Command::new("git");
        command.args([
            "--git-dir",
            "blame",
            "--work-tree",
            "diff",
            "worktree",
            "list",
        ]);
        assert_eq!(git_kind(&command), Kind::WorktreeList);
    }

    #[test]
    fn diagnostics_do_not_guess_from_unknown_options_or_operand_values() {
        for args in [
            &["-C", "log"][..],
            &["-c", "status", "--git-dir"],
            &["--unknown", "blame"],
            &["worktree", "prune", "list"],
            &["worktree", "--", "list"],
            &["show", "status"],
        ] {
            assert_eq!(git_kind(Command::new("git").args(args)), Kind::OtherGit);
        }
    }

    #[test]
    fn manager_diagnostics_leave_work_history_empty_and_retain_only_a_kind() {
        let mut command = Command::new("git");
        command.args(["-C", "synthetic-location", "log", "--", "synthetic-name"]);
        assert!(measure(&command).is_none());
        let recording = metrics::Recording::begin().unwrap();
        let (_, journal) = capture(|| drop(measure(&command)));
        let costs = recording.finish().unwrap();
        assert!(journal.is_empty());
        assert_eq!(costs.len(), 1);
        assert_eq!(costs[&Kind::Log].count, 1);
        let json = serde_json::to_string(&costs).unwrap();
        assert!(!json.contains("synthetic-"));
        assert!(measure(&command).is_none());
    }

    #[test]
    fn labels_never_treat_values_or_file_names_as_commands_and_flags() {
        let mut cmd = Command::new("git");
        cmd.args([
            "-C",
            "commit-tree",
            "--git-dir",
            "write-tree",
            "-c",
            "x.y=secret",
        ]);
        cmd.args([
            "--no-lazy-fetch",
            "--literal-pathspecs",
            "diff",
            "--",
            "--cached",
        ]);
        assert_eq!(label(&cmd), Some("git diff"));
        assert_eq!(
            label(Command::new("git").args(["diff", "--cached", "--", "secret"])),
            Some("git diff --cached")
        );
        assert_eq!(
            label(Command::new("git").args(["unknown", "write-tree"])),
            None
        );
        assert_eq!(label(Command::new("other").arg("status")), None);
    }

    #[test]
    fn records_real_exit_codes_in_launch_order_without_arguments_or_output() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("sensitive");
        std::fs::write(&file, "[example]\nname=secret\n").unwrap();
        let (_, entries) = capture(|| {
            let (mut child, timer) = Command::new("git")
                .current_dir(temp.path())
                .args(["check-ref-format", "refs/heads/private"])
                .stdout(Stdio::null())
                .traced_spawn()
                .unwrap();
            let read = |name: &str| {
                Command::new("git")
                    .current_dir(temp.path())
                    .args(["config", "--file"])
                    .arg(&file)
                    .args(["--get", name])
                    .traced_output()
                    .unwrap()
            };
            assert_eq!(read("example.name").stdout, b"secret\n");
            assert_eq!(read("example.missing").status.code(), Some(1));
            timer.finish(child.wait().unwrap());
            assert!(Command::new("git")
                .current_dir(temp.path().join("missing"))
                .arg("status")
                .traced_spawn()
                .is_err());
        });
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].command, "git check-ref-format");
        assert_eq!(entries[0].exit_code, Some(0));
        assert_eq!(entries[1].command, "git config");
        assert_eq!(entries[1].exit_code, Some(0));
        assert_eq!(entries[2].exit_code, Some(1));
        let json = serde_json::to_string(&entries).unwrap();
        for value in ["private", "example", "secret", "sensitive", "missing"] {
            assert!(!json.contains(value));
        }
        assert!(capture(|| ()).1.is_empty());
    }
}
