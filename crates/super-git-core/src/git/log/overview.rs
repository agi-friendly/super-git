//! An offline checkout snapshot. Upstream means a locally stored ref.
//! No repository operation here contacts a remote or refreshes the index.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::refs::graph_boundary;
use super::{
    bounded_read, changes, full_id, invalid, parse_log, read_log, worktree_generation, LogCommit,
    LogPage, LogRequest, LOG_FORMAT,
};
use crate::git::command::Git;
use crate::git::{state, status};
use crate::model::Operation;
use crate::Result;

#[cfg(test)]
mod tests;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverviewRequest {
    pub path: PathBuf,
    pub family: Option<String>,
    pub git_dir: Option<PathBuf>,
    pub instance: Option<String>,
    pub member_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Overview {
    pub path: PathBuf,
    pub git_dir: PathBuf,
    pub family: String,
    pub instance: String,
    pub member_id: String,
    pub name: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub operation: Option<String>,
    pub staged: Option<u64>,
    pub unstaged: Option<u64>,
    pub untracked: Option<u64>,
    pub conflicts: Option<u64>,
    pub status_error: Option<String>,
    pub tracking: String,
    pub upstream: Option<String>,
    pub upstream_tip: Option<String>,
    pub ahead: Option<u64>,
    pub behind: Option<u64>,
    pub ref_updated_at: Option<i64>,
    pub comparison_error: Option<String>,
    pub incoming: Vec<LogCommit>,
    pub recent: Vec<LogCommit>,
}

pub fn inspect(input: OverviewRequest) -> Result<Overview> {
    snapshot(input, true)
}

/// Revalidate incoming history without opening the working files again.
pub fn inspect_history(input: OverviewRequest) -> Result<Overview> {
    snapshot(input, false)
}

#[derive(Debug, PartialEq, Eq)]
struct Tracking {
    kind: &'static str,
    reference: Option<String>,
    tip: Option<String>,
}

impl Tracking {
    fn unavailable(kind: &'static str) -> Self {
        Self {
            kind,
            reference: None,
            tip: None,
        }
    }
}

fn checkout(input: &OverviewRequest) -> Result<LogPage> {
    if !input.path.is_absolute() {
        return Err(invalid("Expected an absolute worktree root.").into());
    }
    // An explicit, first lookup can start with a path. Never downgrade a
    // saved checkout to that lookup or inspect a replacement's working files.
    const CHANGED: &str = "Worktree identity changed. Reopen the exact root.";
    match (
        &input.git_dir,
        &input.family,
        &input.instance,
        &input.member_id,
    ) {
        (None, None, None, None) => {}
        (Some(dir), Some(_), Some(_), Some(id))
            if worktree_generation(&input.path, dir).is_ok_and(|actual| actual == *id) => {}
        _ => return Err(invalid(CHANGED).into()),
    }
    let page = read_log(LogRequest {
        path: input.path.clone(),
        family: input.family.clone(),
        git_dir: input.git_dir.clone(),
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })?;
    if page.path.as_os_str() != input.path.as_os_str()
        || page.instance.is_empty()
        || page.member_id.is_empty()
        || input
            .member_id
            .as_ref()
            .is_some_and(|id| id != &page.member_id)
        || input
            .instance
            .as_ref()
            .is_some_and(|id| id != &page.instance)
    {
        return Err(invalid(CHANGED).into());
    }
    Ok(page)
}

fn snapshot(input: OverviewRequest, include_status: bool) -> Result<Overview> {
    let git = Git::default();
    let page = checkout(&input)?;
    let before = tracking(&git, &page);
    let current_operation = operation(&git, &page.path)?;
    let counts = if include_status {
        changes::status(&git, &page, true)
            .and_then(|bytes| {
                // The shared byte counter tolerates partial records. A desktop
                // overview must never turn malformed status into zero counts.
                changes::parse(&bytes)?;
                Ok(status::classify_porcelain_z(&bytes))
            })
            .map_err(|error| error.to_string())
    } else {
        Err("Working status was not requested.".into())
    };
    let mut output = Overview {
        path: page.path.clone(),
        git_dir: page.git_dir.clone(),
        family: page.family.clone(),
        instance: page.instance.clone(),
        member_id: page.member_id.clone(),
        name: page.name,
        branch: page.branch,
        head: page.head,
        operation: current_operation,
        staged: counts.as_ref().ok().map(|c| c.staged.into()),
        unstaged: counts.as_ref().ok().map(|c| c.unstaged.into()),
        untracked: counts.as_ref().ok().map(|c| c.untracked.into()),
        conflicts: counts.as_ref().ok().map(|c| c.conflict_count().into()),
        status_error: counts.err(),
        tracking: before.kind.into(),
        upstream: before.reference.clone(),
        upstream_tip: before.tip.clone(),
        ahead: None,
        behind: None,
        ref_updated_at: None,
        comparison_error: None,
        incoming: Vec::new(),
        recent: Vec::new(),
    };
    // Parent overrides invalidate both local and incoming rows. Keep
    // independently verified working status and tracking information.
    match graph_boundary(&git, &output.path) {
        Ok(boundary) => {
            if let Err(message) = histories(&git, &mut output) {
                output.comparison_error = Some(message.into());
            }
            if graph_boundary(&git, &output.path)? != boundary {
                return Err(invalid("History changed while reading. Reload the overview.").into());
            }
        }
        Err(_) => {
            output.comparison_error = Some("Cannot verify the local history boundary.".into())
        }
    }

    ensure_current(&git, &input, &output, &before)?;
    Ok(output)
}

fn ensure_current(
    git: &Git,
    input: &OverviewRequest,
    output: &Overview,
    before: &Tracking,
) -> Result<()> {
    // A ref can move between counts and log queries even if the checkout
    // stays on the same branch. Never combine observations from two tips.
    let after = checkout(input)?;
    if output.family != after.family
        || output.instance != after.instance
        || output.member_id != after.member_id
        || output.git_dir != after.git_dir
        || output.head != after.head
        || output.branch != after.branch
        || *before != tracking(git, &after)
        || output.operation != operation(git, &after.path)?
    {
        return Err(
            invalid("Worktree or upstream changed while reading. Reload the overview.").into(),
        );
    }
    Ok(())
}

fn operation(git: &Git, path: &Path) -> Result<Option<String>> {
    let name = match state::detect_operation(git, path)? {
        Operation::None => return Ok(None),
        Operation::Merging => "merging",
        Operation::Rebasing => "rebasing",
        Operation::Applying => "applying",
        Operation::CherryPicking => "cherry-picking",
        Operation::Reverting => "reverting",
        Operation::Bisecting => "bisecting",
    };
    Ok(Some(name.into()))
}

fn tracking(git: &Git, page: &LogPage) -> Tracking {
    let Some(head) = &page.head else {
        return Tracking::unavailable("unborn");
    };
    let Some(branch) = &page.branch else {
        return Tracking::unavailable("detached");
    };
    resolve(git, &page.path, branch, head).unwrap_or_else(|| Tracking::unavailable("unknown"))
}

fn resolve(git: &Git, path: &Path, branch: &str, head: &str) -> Option<Tracking> {
    let merge = git
        .try_run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "config",
                "-z",
                "--get-all",
                &format!("branch.{branch}.merge"),
            ],
        )
        .ok()?;
    if merge.status == Some(1) {
        return Some(Tracking::unavailable("none"));
    }
    if !merge.success || merge.stdout.split_terminator('\0').count() != 1 {
        return None;
    }
    // Let Git apply its fetch refspec locally, including custom mappings.
    // Constructing origin/<branch> by hand would silently choose the wrong ref.
    let reference = format!("refs/heads/{branch}");
    let row = git
        .run_bytes_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(upstream)%00%(upstream:remotename)",
                "--",
                &reference,
            ],
        )
        .ok()?;
    let text = std::str::from_utf8(&row.stdout).ok()?.strip_suffix('\n')?;
    let fields: Vec<_> = text.split('\0').collect();
    let [name, tip, upstream, remote] = fields.as_slice() else {
        return None;
    };
    if *name != reference || *tip != head {
        return None;
    }
    // Only the special remote "." denotes another local branch. A
    // remote refspec writing into refs/heads/ is not a local upstream.
    let kind = match *remote {
        "." if upstream.starts_with("refs/heads/") => "local",
        "." | "" => return None,
        _ if upstream.starts_with("refs/remotes/") => "remote",
        _ => return None,
    };
    let found = git
        .try_run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "show-ref",
                "--verify",
                "--hash",
                upstream,
            ],
        )
        .ok()?;
    if !found.success {
        let exists = git
            .try_run_in(
                path,
                [
                    "--no-lazy-fetch",
                    "--no-replace-objects",
                    "show-ref",
                    "--exists",
                    upstream,
                ],
            )
            .ok()?;
        return (exists.status == Some(2)).then(|| Tracking {
            kind: "missing",
            reference: Some((*upstream).into()),
            tip: None,
        });
    }
    let oid = found.stdout.trim();
    if !full_id(oid) || oid.len() != head.len() {
        return None;
    }
    Some(Tracking {
        kind,
        reference: Some((*upstream).into()),
        tip: Some(oid.into()),
    })
}

fn histories(git: &Git, output: &mut Overview) -> std::result::Result<(), &'static str> {
    let Some(head) = output.head.as_deref() else {
        return Ok(());
    };
    let path = &output.path;
    output.recent =
        commits(git, path, head, None).map_err(|_| "Recent local history is unavailable.")?;
    match output.tracking.as_str() {
        "missing" => return Err("The configured upstream ref is missing locally."),
        "unknown" => return Err("Cannot determine the configured upstream locally."),
        _ => {}
    }
    let (Some(reference), Some(upstream)) = (&output.upstream, &output.upstream_tip) else {
        return Ok(());
    };
    output.ref_updated_at = reflog_time(git, path, reference, upstream);
    let shallow = git
        .run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "rev-parse",
                "--is-shallow-repository",
            ],
        )
        .map_err(|_| "Cannot check history depth.")?;
    if shallow.stdout.trim() != "false" {
        return Err("Comparison unavailable in a shallow repository.");
    }
    let error = "Cannot compare both tips using local objects.";
    let kind = git
        .run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "cat-file",
                "-t",
                upstream,
            ],
        )
        .map_err(|_| error)?;
    if kind.stdout.trim() != "commit" {
        return Err("The upstream does not point directly to a commit.");
    }
    let counts = git
        .run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "rev-list",
                "--left-right",
                "--count",
                &format!("{head}...{upstream}"),
                "--",
            ],
        )
        .map_err(|_| error)?;
    let sides: Vec<_> = counts.stdout.split_whitespace().collect();
    let [ahead, behind] = sides.as_slice() else {
        return Err(error);
    };
    let ahead = ahead.parse().map_err(|_| error)?;
    let behind = behind.parse().map_err(|_| error)?;
    if behind != 0 {
        output.incoming = commits(git, path, upstream, Some(head)).map_err(|_| error)?;
    }
    output.ahead = Some(ahead);
    output.behind = Some(behind);
    Ok(())
}

fn reflog_time(git: &Git, path: &Path, reference: &str, tip: &str) -> Option<i64> {
    // This is the local ref's last recorded update, not a fetch timestamp.
    let entry = git
        .run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "reflog",
                "show",
                "--date=raw",
                "--max-count=1",
                "--no-show-signature",
                "--no-notes",
                "--no-patch",
                "--no-color",
                "--no-decorate",
                "--format=%H%x00%gD",
                reference,
                "--",
            ],
        )
        .ok()?;
    let (oid, selector) = entry.stdout.trim_end().split_once('\0')?;
    if oid != tip {
        return None;
    }
    let stamp = selector
        .strip_prefix(reference)?
        .strip_prefix("@{")?
        .strip_suffix('}')?;
    stamp.split_whitespace().next()?.parse().ok()
}

pub(crate) fn commits(
    git: &Git,
    path: &Path,
    tip: &str,
    exclude: Option<&str>,
) -> Result<Vec<LogCommit>> {
    let mut args = vec![
        "log",
        "--topo-order",
        "--no-show-signature",
        "--no-notes",
        "--no-color",
        "--no-decorate",
        "--no-patch",
        "--no-ext-diff",
        "--no-textconv",
        "--encoding=UTF-8",
        "-z",
        LOG_FORMAT,
        "--max-count=50",
        tip,
    ];
    if let Some(head) = exclude {
        args.extend(["--not", head]);
    }
    args.push("--");
    let bytes = bounded_read(git, path, &args)?;
    Ok(parse_log(&bytes)?)
}
