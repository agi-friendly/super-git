//! A single reviewed family and remote. No command accepts a user refspec.
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::command::Git;
use super::log::{overview, worktree_generation, LogCommit};

mod client;
mod https;
mod provenance;
mod transport;

pub use https::Credential;

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(super) enum Source {
    Local(PathBuf),
    Https(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourcePolicy {
    Configured,
    HttpsOnly,
}

#[derive(PartialEq, Eq, Serialize)]
enum Binding {
    Local(u64, u64),
    Https(String),
}

// Prefer the toolchain binary over a launcher that can resolve Xcode
// plugins or create caches inside an otherwise isolated temporary HOME.
pub(super) fn git_program() -> &'static str {
    let tools = "/Library/Developer/CommandLineTools/usr/bin/git";
    if cfg!(target_os = "macos") && Path::new(tools).is_file() {
        tools
    } else {
        "/usr/bin/git"
    }
}

const STALE: &str = "The checkout or fetch settings changed. Review again.";
const ZERO: &str = "0000000000000000000000000000000000000000";

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub branch: String,
    pub head: String,
    pub upstream: String,
    pub upstream_tip: Option<String>,
}

#[derive(Serialize)]
pub struct Transfer {
    pub mode: &'static str,
    pub advertisement_bytes: u64,
    pub response_bytes: u64,
    pub pack_bytes: u64,
    pub objects: u64,
    pub haves: usize,
}

#[derive(Serialize)]
pub struct Report {
    plan_id: String,
    origin_id: String,
    source: Source,
    transport: &'static str,
    demo: bool,
    remote: String,
    state: &'static str,
    updates: Vec<Update>,
    incremental: bool,
    base_saved: bool,
    transfer: Option<Transfer>,
}

impl Report {
    pub fn plan_id(&self) -> &str {
        &self.plan_id
    }

    pub fn origin_id(&self) -> &str {
        &self.origin_id
    }

    /// Native review only. Never persist this value in an activity record.
    pub fn source(&self) -> Option<&str> {
        match &self.source {
            Source::Local(path) => path.to_str(),
            Source::Https(url) => Some(url),
        }
    }

    pub fn transport(&self) -> &str {
        self.transport
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    pub fn remote(&self) -> &str {
        &self.remote
    }

    pub fn state(&self) -> &str {
        self.state
    }

    pub fn updates(&self) -> &[Update] {
        &self.updates
    }

    pub fn incremental(&self) -> bool {
        self.incremental
    }

    pub fn base_saved(&self) -> bool {
        self.base_saved
    }

    pub fn transfer(&self) -> Option<&Transfer> {
        self.transfer.as_ref()
    }
}

#[derive(Serialize)]
pub struct Update {
    pub upstream: String,
    pub before: Option<String>,
    pub after: String,
    pub count: u64,
    pub commits: Vec<LogCommit>,
}

#[derive(Serialize)]
pub struct Failure {
    pub message: &'static str,
    pub outcome: &'static str,
}

impl From<&'static str> for Failure {
    fn from(message: &'static str) -> Self {
        Self {
            message,
            outcome: "failed",
        }
    }
}

fn unknown() -> Failure {
    Failure {
        message: "Tracking ref publication could not be confirmed. Check local refs before another review.",
        outcome: "unknown",
    }
}

struct Plan {
    report: Report,
    common: PathBuf,
    // Captures configuration and the source instance independently of tips,
    // which necessarily differ after a successful publication.
    settings: (String, Binding),
    // Multiple local branches can track the same upstream.
    branches: Vec<String>,
    unique: Vec<usize>,
    bases: Option<Vec<String>>,
}

// The common repository, branch and admin name can survive replacement
// of a linked checkout. Guard every selected member, even when several
// checkouts share one tracking ref and only one transfer is needed.
fn verify_members(targets: &[Target]) -> Result<(), &'static str> {
    for target in targets {
        let id = worktree_generation(&target.path, &target.git_dir).map_err(|_| STALE)?;
        if id != target.member_id {
            return Err(STALE);
        }
    }
    Ok(())
}

fn plan(targets: &[Target]) -> Result<Plan, &'static str> {
    plan_with_policy(targets, SourcePolicy::Configured)
}

fn plan_with_policy(targets: &[Target], policy: SourcePolicy) -> Result<Plan, &'static str> {
    if !(1..=4).contains(&targets.len()) {
        return Err("Review between one and four worktrees.");
    }
    if let Some(root) = std::env::var_os("SUPER_GIT_DEMO_ROOT") {
        let root = fs::canonicalize(root).map_err(|_| "Demo folder unavailable.")?;
        for entry in targets {
            for path in [&entry.path, &entry.git_dir] {
                if !path.starts_with(&root)
                    || path
                        .components()
                        .any(|part| part == std::path::Component::ParentDir)
                {
                    return Err("Only the disposable demo folders may be fetched.");
                }
            }
        }
    }
    verify_members(targets)?;
    let mut seen = HashSet::new();
    let mut branches = Vec::<String>::new();
    let mut unique = Vec::new();
    let mut clients = Vec::new();
    for (index, target) in targets.iter().enumerate() {
        if !seen.insert(&target.git_dir) {
            return Err("A worktree was supplied twice.");
        }
        let client = client::inspect(target, policy)?;
        for existing in &branches {
            client::check_spelling(existing, &client.branch)?;
        }
        if !branches.contains(&client.branch) {
            unique.push(index);
            branches.push(client.branch.clone());
        }
        clients.push(client);
    }
    let first = &clients[0];
    if clients.iter().any(|it| {
        it.common != first.common
            || it.source != first.source
            || it.remote != first.remote
            || it.config_id != first.config_id
    }) {
        return Err("Review each repository family and remote separately.");
    }
    if let Some(root) = std::env::var_os("SUPER_GIT_DEMO_ROOT") {
        let root = fs::canonicalize(root).map_err(|_| "Demo folder unavailable.")?;
        if !first.common.starts_with(&root)
            || matches!(&first.source, Source::Local(path) if !path.starts_with(root.join("remotes")))
            || targets.iter().any(|it| !it.path.starts_with(&root))
        {
            return Err("Fetch in this demo is restricted to its disposable repositories.");
        }
    }
    // Preview is offline. The exact URL and trust material are part of
    // approval. Login data never enters the approval hash or result.
    let (binding, transport, demo) = match &first.source {
        Source::Local(path) => {
            let metadata =
                fs::metadata(path).map_err(|_| "The local bare remote is unavailable.")?;
            (
                Binding::Local(metadata.dev(), metadata.ino()),
                "local",
                false,
            )
        }
        Source::Https(url) => {
            let trust = https::Trust::read(url)?;
            (Binding::Https(trust.id()), "https", trust.is_demo())
        }
    };
    // A cached attempt must not be attributed to a different origin
    // reusing the same remote name or branch after a configuration edit.
    let origin = serde_json::to_vec(&("super-git.origin.v1", &first.source, &binding))
        .map_err(|_| "Cannot identify the fetch destination.")?;
    let origin_id = format!("{:x}", Sha256::digest(origin));
    // Disclosure is all-or-nothing for the selected set. A review for a
    // full transfer cannot later start offering local IDs on its own.
    let bases = if transport == "https" {
        provenance::confirmed(&origin_id, targets, &unique)
    } else {
        None
    };
    let input = serde_json::to_vec(&(
        "super-git.space-fetch.v4",
        &bases,
        targets,
        &first.config_id,
        &first.common,
        &first.remote,
        &first.source,
        &binding,
        &branches,
    ))
    .map_err(|_| "Cannot prepare a fetch review.")?;
    // Inspecting later members or loading trust material may take time.
    // Recheck the whole group before returning a plan or using a review.
    verify_members(targets)?;
    Ok(Plan {
        report: Report {
            origin_id,
            incremental: bases.is_some(),
            base_saved: false,
            transfer: None,
            plan_id: format!("{:x}", Sha256::digest(input)),
            source: first.source.clone(),
            transport,
            demo,
            remote: first.remote.clone(),
            state: "ready",
            updates: Vec::new(),
        },
        common: first.common.clone(),
        settings: (first.config_id.clone(), binding),
        branches,
        unique,
        bases,
    })
}

pub fn preview(targets: &[Target]) -> Result<Report, Failure> {
    Ok(plan(targets)?.report)
}

/// Offline review for a checkout-only grant in an isolated desktop worker.
/// The grant does not cover a local sender or a demo trust directory.
pub fn preview_https(targets: &[Target]) -> Result<Report, Failure> {
    if !matches!(client::demo_origin(), Ok(None)) {
        return Err("Test trust settings are unavailable in this review.".into());
    }
    Ok(plan_with_policy(targets, SourcePolicy::HttpsOnly)?.report)
}

fn review_again(targets: &[Target], approval: &str) -> Result<Plan, &'static str> {
    let current = plan(targets)?;
    if current.report.plan_id != approval {
        return Err(STALE);
    }
    Ok(current)
}

fn changes(repo: &Path, target: &Target, after: &str) -> Result<Update, &'static str> {
    let git = Git::default();
    let before = target.upstream_tip.as_deref();
    if let Some(old) = before {
        // Never apply the '+' in a clone's wildcard refspec. A rewrite
        // deserves a separate decision and must not affect sibling refs.
        if !git
            .try_run_in(
                repo,
                [
                    "--no-lazy-fetch",
                    "--no-replace-objects",
                    "merge-base",
                    "--is-ancestor",
                    old,
                    after,
                ],
            )
            .is_ok_and(|r| r.success)
        {
            return Err("The remote branch did not fast-forward. No tracking refs were published.");
        }
    }
    let mut args = vec![
        "--no-lazy-fetch",
        "--no-replace-objects",
        "rev-list",
        "--count",
        after,
    ];
    if let Some(old) = before {
        args.extend(["--not", old]);
    }
    args.push("--");
    let count = git
        .run_in(repo, args)
        .ok()
        .and_then(|output| output.stdout.trim().parse::<u64>().ok())
        .ok_or("Could not count the fetched commits.")?;
    let commits = overview::commits(&git, repo, after, before)
        .map_err(|_| "Could not read the fetched commits.")?;
    if commits.len() as u64 != count.min(50) {
        return Err("The fetched history is incomplete.");
    }
    Ok(Update {
        upstream: target.upstream.clone(),
        before: target.upstream_tip.clone(),
        after: after.into(),
        count,
        commits,
    })
}

pub fn execute(
    targets: &[Target],
    approval: &str,
    confirmed: bool,
    credential: Option<Credential>,
) -> Result<Report, Failure> {
    if !confirmed || approval.is_empty() {
        return Err("Review and confirm the tracking refs first.".into());
    }
    let mut current = review_again(targets, approval)?;
    let fetched = match &current.report.source {
        Source::Local(path) => {
            if credential.is_some() {
                return Err("Local remotes cannot use a credential.".into());
            }
            Some(transport::download(path, &current.branches)?)
        }
        Source::Https(url) => {
            let trust = https::Trust::read(url)?;
            if current.settings.1 != Binding::Https(trust.id()) {
                return Err(STALE.into());
            }
            verify_members(targets)?;
            let connection = https::Connection::new(url, trust, credential)?;
            // DNS resolution can outlive the checkout the user approved.
            verify_members(targets)?;
            let cached = current
                .unique
                .iter()
                .map(|&i| targets[i].upstream_tip.clone())
                .collect::<Option<Vec<_>>>();
            let (download, transfer) = transport::download_https(
                &connection,
                &current.branches,
                &current.common,
                current.bases.as_deref(),
                cached.as_deref(),
                || review_again(targets, approval).map(|_| ()),
            )?;
            current.report.transfer = Some(transfer);
            download
        }
    };
    if let Some(received) = &fetched {
        if received.tips.len() != current.unique.len() {
            return Err("The remote did not provide every reviewed branch.".into());
        }
        for (&index, after) in current.unique.iter().zip(&received.tips) {
            current
                .report
                .updates
                .push(changes(received.repository(), &targets[index], after)?);
        }
    } else {
        // Only an exact advertisement match and a validated local object
        // closure may finish without a pack. Never synthesize a new tip.
        for &index in &current.unique {
            let tip = targets[index].upstream_tip.as_ref().ok_or(STALE)?;
            current.report.updates.push(Update {
                upstream: targets[index].upstream.clone(),
                before: Some(tip.clone()),
                after: tip.clone(),
                count: 0,
                commits: Vec::new(),
            });
        }
    }
    review_again(targets, approval)?;
    let changed = current
        .report
        .updates
        .iter()
        .any(|it| it.before.as_ref() != Some(&it.after));
    if changed {
        for update in &current.report.updates {
            let path = current.common.join(format!("{}.lock", update.upstream));
            if path.try_exists().unwrap_or(true) {
                return Err("A tracking ref is busy. Check its lock and review again.".into());
            }
        }
        // Verified packs can remain unreachable after a subsequent refusal.
        // Never delete objects that another Git process could now be using.
        verify_members(targets)?;
        fetched.as_ref().ok_or(STALE)?.import(&current.common)?;
        review_again(targets, approval)?;
        publish(&current, targets)?;
    }

    // A lost reply is not permission to replay the write. Only show a
    // confirmed result after re-reading every reviewed checkout and tip.
    let mut expected = targets.to_vec();
    for target in &mut expected {
        let update = current
            .report
            .updates
            .iter()
            .find(|it| it.upstream == target.upstream)
            .ok_or_else(unknown)?;
        target.upstream_tip = Some(update.after.clone());
    }
    let observed = plan(&expected).map_err(|_| unknown())?;
    if observed.settings != current.settings
        || observed.common != current.common
        || observed.report.source != current.report.source
        || observed.report.remote != current.report.remote
    {
        return Err(unknown());
    }
    if current.report.transport == "https" {
        // Losing an optimization record does not turn a verified publication
        // into a failed fetch. The next review can use the bounded full path.
        current.report.base_saved =
            provenance::remember(&current.report.origin_id, &expected, &current.unique);
    }
    current.report.state = if changed { "updated" } else { "unchanged" };
    Ok(current.report)
}

// Cross-worktree HEAD names are not accepted by update-ref transactions.
// Hold each checkout's current branch and HEAD in a verify-only transaction.
// Closing stdin always aborts a prepared transaction that has not committed.
struct Prepared {
    child: Child,
    replies: BufReader<ChildStdout>,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

impl Prepared {
    fn start(path: &Path, commands: &str) -> Result<Self, Failure> {
        let mut child = Command::new(git_program())
            .current_dir(path)
            .args(crate::git::command::INDEX_OVERRIDES)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_COMMITTER_NAME", "Super Git")
            .env("GIT_COMMITTER_EMAIL", "fetch@example.invalid")
            .args([
                "--no-lazy-fetch",
                "--no-replace-objects",
                "-c",
                "core.hooksPath=/dev/null",
                "update-ref",
                "--no-deref",
                "--stdin",
                "-m",
                "Super Git reviewed fetch",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not start tracking ref publication.")?;
        let replies = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut tx = Self { child, replies };
        if !tx.send(&format!("start\n{commands}prepare\n"))
            || !tx.reply("start: ok\n")
            || !tx.reply("prepare: ok\n")
        {
            return Err("Git refused to lock the reviewed refs. Check branches and locks.".into());
        }
        Ok(tx)
    }

    fn send(&mut self, commands: &str) -> bool {
        self.child
            .stdin
            .as_mut()
            .is_some_and(|stream| stream.write_all(commands.as_bytes()).is_ok())
    }

    fn reply(&mut self, expected: &str) -> bool {
        let mut line = String::new();
        self.replies.read_line(&mut line).is_ok() && line == expected
    }

    fn commit(mut self) -> Result<(), Failure> {
        if !self.send("commit\n") || !self.reply("commit: ok\n") {
            return Err(unknown());
        }
        drop(self.child.stdin.take());
        if !self.child.wait().is_ok_and(|status| status.success()) {
            return Err(unknown());
        }
        Ok(())
    }
}

fn publish(plan: &Plan, targets: &[Target]) -> Result<(), Failure> {
    // On some Git versions committing a verify of the checked-out branch
    // appends an empty HEAD reflog entry. These guards must only abort.
    // Preparing them locks the branch and its matching symbolic HEAD.
    let mut guards = Vec::new();
    for target in targets {
        let command = format!("verify refs/heads/{} {}\n", target.branch, target.head);
        guards.push(Prepared::start(&target.path, &command)?);
        if !target.git_dir.join("HEAD.lock").is_file() {
            return Err("Git could not guard this checkout's HEAD.".into());
        }
    }
    let mut commands = String::new();
    for update in &plan.report.updates {
        let old = update.before.as_deref().unwrap_or(ZERO);
        if old == update.after {
            commands.push_str(&format!("verify {} {old}\n", update.upstream));
        } else {
            commands.push_str(&format!(
                "update {} {} {old}\n",
                update.upstream, update.after
            ));
        }
    }
    let tx = Prepared::start(&targets[0].path, &commands)?;
    review_again(targets, &plan.report.plan_id)?;
    tx.commit()
}
