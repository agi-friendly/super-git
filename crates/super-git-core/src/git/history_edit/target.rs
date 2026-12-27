//! A history edit belongs to a checkout, not merely to a commit or branch.
//! Recheck the same evidence after Git locks the ref. In particular, a new
//! symbolic ref could otherwise redirect a valid old-OID comparison to a tag.
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Stdio};

use crate::config::store::repository_id;
use crate::git::command::Git;
use crate::git::log::worktree_generation;
use crate::git::worktree::parse_worktree_list;
use crate::model::HistoryEditPlanRepository;
use crate::{Result, SuperGitError};

pub(crate) fn capture(git: &Git, path: &Path) -> Result<HistoryEditPlanRepository> {
    let worktree_root = super::worktree_root(git, path)?;
    let git_common_dir = super::git_common_dir(git, &worktree_root)?;
    let git_dir = git.run_path_in(&worktree_root, ["rev-parse", "--absolute-git-dir"])?;
    let generation = worktree_generation(&worktree_root, &git_dir)?;
    Ok(HistoryEditPlanRepository {
        family_id: repository_id(&git_common_dir),
        git_common_dir,
        git_dir,
        worktree_root,
        worktree_generation: generation,
    })
}

pub(crate) struct BranchTarget<'a> {
    pub repository: &'a HistoryEditPlanRepository,
    pub branch: &'a str,
}

pub(crate) enum MoveFailure {
    Refused,
    Uncertain,
}

impl MoveFailure {
    pub fn error(self, undo: bool) -> SuperGitError {
        match self {
            Self::Uncertain => io::Error::other(
                "Branch update outcome unknown. Inspect the ref and execution record before recovery.",
            ).into(),
            Self::Refused => {
                let field = "branch_ref_compare_and_swap".to_string();
                let expected = "same checkout, exclusive local branch and expected tip".to_string();
                let actual = "Git could not verify and lock this target".to_string();
                if undo {
                    SuperGitError::UndoPreconditionMismatch { field, expected, actual }
                } else {
                    SuperGitError::ExecutePreconditionMismatch { field, expected, actual }
                }
            }
        }
    }
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

impl BranchTarget<'_> {
    pub fn verified(&self, git: &Git, tip: &str) -> Result<bool> {
        let root = &self.repository.worktree_root;
        let Some(short) = self.branch.strip_prefix("refs/heads/") else {
            return Ok(false);
        };
        if !oid(tip)
            || self.repository.worktree_generation.is_empty()
            || !git
                .try_run_in(root, ["check-ref-format", self.branch])?
                .success
            || capture(git, root)? != *self.repository
        {
            return Ok(false);
        }

        // Default symbolic-ref recursively resolves chains. HEAD must point
        // straight at the approved branch, and that branch must be a direct ref.
        let head = git.run_bytes_in(root, ["symbolic-ref", "--quiet", "--no-recurse", "HEAD"])?;
        let branch = git.try_run_in(
            root,
            ["symbolic-ref", "--quiet", "--no-recurse", self.branch],
        )?;
        if !head.stderr.is_empty()
            || head.stdout != format!("{}\n", self.branch).as_bytes()
            || branch.status != Some(1)
            || !branch.stdout.is_empty()
            || !branch.stderr.is_empty()
        {
            return Ok(false);
        }
        let object = git.run_in(root, ["show-ref", "--verify", "--hash", self.branch])?;
        if !object.stderr.is_empty() || object.stdout != format!("{tip}\n") {
            return Ok(false);
        }

        let list = git.run_bytes_in(root, ["worktree", "list", "--porcelain", "-z"])?;
        if !list.stderr.is_empty() || !list.stdout.ends_with(b"\0\0") {
            return Ok(false);
        }
        let entries = parse_worktree_list(&list.stdout);
        let mut owners = entries
            .iter()
            .filter(|entry| entry.branch.as_deref() == Some(short));
        Ok(owners.next().is_some_and(|owner| {
            owner.path == *root
                && owner.head.as_deref() == Some(tip)
                && !owner.prunable
                && !owner.bare
                && !owner.detached
        }) && owners.next().is_none())
    }

    pub fn move_ref(
        &self,
        git: &Git,
        old: &str,
        new: &str,
    ) -> std::result::Result<(), MoveFailure> {
        if !oid(new) || !matches!(self.verified(git, old), Ok(true)) {
            return Err(MoveFailure::Refused);
        }
        let mut tx = Prepared::new(git, &self.repository.worktree_root, self.branch, old, new)
            .map_err(|_| MoveFailure::Refused)?;
        if !matches!(self.verified(git, old), Ok(true)) {
            return Err(MoveFailure::Refused);
        }
        // After sending commit, missing evidence must not release the replay guard.
        tx.exchange("commit\n", "commit: ok\n")
            .map_err(|_| MoveFailure::Uncertain)?;
        if !tx.child.wait().is_ok_and(|status| status.success()) {
            return Err(MoveFailure::Uncertain);
        }
        Ok(())
    }
}

// Forgetting a prepared transaction closes stdin. Git aborts and drops its
// locks without writing the ref unless it received an explicit commit.
struct Prepared {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Prepared {
    fn new(git: &Git, root: &Path, branch: &str, old: &str, new: &str) -> io::Result<Self> {
        let mut child = git
            .write_command()
            .arg("-C")
            .arg(root)
            .args(["update-ref", "--no-deref", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = BufReader::new(child.stdout.take().expect("piped output"));
        let mut tx = Self { child, output };
        tx.exchange("start\n", "start: ok\n")?;
        tx.exchange(
            &format!("update {branch} {new} {old}\nprepare\n"),
            "prepare: ok\n",
        )?;
        Ok(tx)
    }

    fn exchange(&mut self, request: &str, expected: &str) -> io::Result<()> {
        self.child
            .stdin
            .as_mut()
            .expect("piped input")
            .write_all(request.as_bytes())?;
        let mut reply = String::new();
        self.output.read_line(&mut reply)?;
        if reply != expected {
            return Err(io::Error::other(
                "Git did not acknowledge the ref transaction.",
            ));
        }
        Ok(())
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
