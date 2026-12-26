//! A local reading checkpoint identifies history roots, never an approval to write.
//! Only validated native object IDs enter the history subtraction.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::refs::{self, RefRequest};
use super::{full_id, invalid};
use crate::git::command::Git;
use crate::Result;

#[cfg(all(test, unix))]
mod tests;

const VERSION: u8 = 1;
const MAX_IDS: usize = 50_000;
const MAX_ROOT_CHECKS: usize = 256;
// Leave room for the outer request, including encoders that escape slashes.
const MAX_ROOT_BYTES: usize = 4 * 1024 * 1024;
const DAMAGED: &str = "The saved checkpoint is incomplete or damaged.";
const INCOMPLETE: &str = "The complete local object history could not be verified.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRequest {
    pub request: RefRequest,
    // Decode after checking today's scope. A damaged local record can then
    // be replaced explicitly without being misreported as a first visit.
    pub baseline: Option<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub snapshot: String,
    pub current: Option<Checkpoint>,
    pub state: &'static str,
    pub reason: Option<&'static str>,
    pub new_ids: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub version: u8,
    pub key: String,
    pub roots: Vec<Root>,
    pub witness: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Root {
    pub name: String,
    pub object: String,
    pub tip: String,
    pub symbolic: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    token: String,
    key: String,
    roots: Vec<Root>,
    unavailable: Option<&'static str>,
}

pub fn read(input: CheckpointRequest) -> Result<Comparison> {
    let request = &input.request;
    if request.offset != 0 || request.selection.is_some() {
        return Err(invalid("A checkpoint requires the whole displayed scope.").into());
    }
    let before = snapshot(request)?;
    let result = compare(request, &before, input.baseline)?;
    if snapshot(request)? != before {
        return Err(invalid("The checkout or history changed. Refresh the log.").into());
    }
    Ok(result)
}

fn compare(
    request: &RefRequest,
    view: &Snapshot,
    baseline: Option<serde_json::Value>,
) -> Result<Comparison> {
    let mut result = Comparison {
        snapshot: view.token.clone(),
        current: None,
        state: "unverified",
        reason: view.unavailable,
        new_ids: Vec::new(),
    };
    if result.reason.is_some() {
        return Ok(result);
    }
    if view.roots.is_empty() {
        if baseline.is_some() {
            result.reason = Some("The previously tracked history is now empty.");
        } else {
            result.state = "empty";
        }
        return Ok(result);
    }

    if serde_json::to_vec(&view.roots)?.len() > MAX_ROOT_BYTES {
        result.reason = Some("The checkpoint root list exceeds 4 MiB.");
        return Ok(result);
    }

    let roots = unique_tips(&view.roots);
    // A missing tree or blob is invisible to a commit-only walk. It must
    // prevent marking this scope reviewed, even on the first visit.
    let present = refs::walk(
        &request.path,
        &[
            "-c",
            "core.commitGraph=false",
            "rev-list",
            "--objects",
            "--no-object-names",
            "--count",
            "--missing=error",
        ],
        roots.join("\n") + "\n",
    );
    if !present.is_ok_and(|bytes| {
        std::str::from_utf8(&bytes)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .is_some_and(|count| count > 0)
    }) {
        result.reason = Some(INCOMPLETE);
        return Ok(result);
    }

    let stamp = witness(&view.key, &view.roots)?;
    if let Some(value) = baseline {
        match delta(&request.path, view, &roots, value) {
            Ok(ids) => {
                result.state = if ids.is_empty() { "current" } else { "new" };
                result.new_ids = ids;
            }
            Err(reason) => result.reason = Some(reason),
        }
    } else {
        result.state = "unset";
    }
    result.current = Some(Checkpoint {
        version: VERSION,
        key: view.key.clone(),
        roots: view.roots.clone(),
        witness: stamp,
    });
    Ok(result)
}

fn snapshot(request: &RefRequest) -> Result<Snapshot> {
    let (catalog, shallow) = refs::catalog(request)?;
    let (token, _) = refs::resolve(request, &catalog, shallow)?;
    if request
        .scope
        .snapshot
        .as_ref()
        .is_some_and(|old| old != &token)
    {
        return Err(invalid("The selected history changed. Refresh the log.").into());
    }

    // A continuation token freezes the current tips. The checkpoint key
    // instead survives normal advances on the same branch in the same tree.
    let git = Git::default();
    let symbolic = request
        .branch
        .as_ref()
        .map(|branch| format!("refs/heads/{branch}"));
    let key = digest(&(
        "super-git.checkpoint-key.v1",
        &request.path,
        identity(&request.path)?,
        &request.git_dir,
        identity(&request.git_dir)?,
        &request.family,
        &request.instance,
        &request.branch,
        &symbolic,
        request.branch.is_none().then_some(&request.head),
        &request.scope.kind,
        &request.scope.name,
    ))?;

    let mut roots = Vec::new();
    if request.scope.kind != "ref" {
        if let Some(head) = &request.head {
            roots.push(Root {
                name: "HEAD".into(),
                object: head.clone(),
                tip: head.clone(),
                symbolic: symbolic.clone(),
            });
        }
    }
    for reference in catalog {
        if request.scope.kind == "all" || request.scope.name.as_ref() == Some(&reference.name) {
            if let Some(tip) = reference.tip {
                roots.push(Root {
                    name: reference.name,
                    object: reference.object,
                    tip,
                    symbolic: reference.symbolic,
                });
            }
        }
    }
    let unavailable = if shallow.is_some() {
        Some("Shallow history cannot establish a complete checkpoint.")
    } else if let Some(reason) = alias_problem(&git, &request.path, symbolic.as_deref(), &roots) {
        Some(reason)
    } else {
        match partial(&git, &request.path) {
            Ok(false) => None,
            Ok(true) => Some("A partial clone cannot establish a complete checkpoint."),
            Err(_) => Some(INCOMPLETE),
        }
    };
    Ok(Snapshot {
        token,
        key,
        roots,
        unavailable,
    })
}

// for-each-ref expands symbolic chains to their final destination. An
// intermediate redirect can otherwise change without affecting the snapshot.
fn alias_problem(
    git: &Git,
    path: &Path,
    head: Option<&str>,
    roots: &[Root],
) -> Option<&'static str> {
    let aliases = roots
        .iter()
        .filter(|root| root.name != "HEAD")
        .filter_map(|root| Some((root.name.as_str(), root.symbolic.as_deref()?)));
    let names = head
        .map(|branch| ("HEAD", branch))
        .into_iter()
        .chain(aliases);
    for (count, (name, expected)) in names.enumerate() {
        if count >= MAX_ROOT_CHECKS {
            return Some("Too many symbolic references to verify.");
        }
        let result = git.run_bytes_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "symbolic-ref",
                "--no-recurse",
                name,
            ],
        );
        if !result.is_ok_and(|raw| {
            raw.stderr.is_empty() && raw.stdout == format!("{expected}\n").as_bytes()
        }) {
            return Some("A symbolic reference changed or has more than one hop.");
        }
    }
    None
}

#[cfg(unix)]
fn identity(path: &Path) -> Result<(u64, u64, Option<u128>)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(invalid("Cannot verify the checkout directory.").into());
    }
    let birth = meta
        .created()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos());
    Ok((meta.dev(), meta.ino(), birth))
}

#[cfg(not(unix))]
fn identity(_: &Path) -> Result<()> {
    Err(invalid("Filesystem identity is unavailable on this platform.").into())
}

fn partial(git: &Git, path: &Path) -> Result<bool> {
    let config = git.try_run_in(
        path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "config",
            "--name-only",
            "--get-regexp",
            r"^(extensions\.partialclone|remote\..*\.(promisor|partialclonefilter))$",
        ],
    )?;
    if config.success {
        return Ok(true);
    }
    if config.status != Some(1) || !config.stderr.is_empty() {
        return Err(invalid(INCOMPLETE).into());
    }
    let packs = git.run_path_in(
        path,
        [
            "--no-lazy-fetch",
            "--no-replace-objects",
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects/pack",
        ],
    )?;
    for entry in fs::read_dir(packs)? {
        if entry?
            .path()
            .extension()
            .is_some_and(|ext| ext == "promisor")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn digest(data: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(data)?)))
}

// This unkeyed witness catches local record corruption, not hostile edits.
fn witness(key: &str, roots: &[Root]) -> Result<String> {
    digest(&("super-git.checkpoint.v1", VERSION, key, roots))
}

fn unique_tips(roots: &[Root]) -> Vec<&str> {
    let mut seen = HashSet::new();
    roots
        .iter()
        .map(|root| root.tip.as_str())
        .filter(|id| seen.insert(*id))
        .collect()
}

fn delta(
    path: &Path,
    view: &Snapshot,
    tips: &[&str],
    value: serde_json::Value,
) -> std::result::Result<Vec<String>, &'static str> {
    let old: Checkpoint = serde_json::from_value(value).map_err(|_| DAMAGED)?;
    if old.version != VERSION
        || old.roots.is_empty()
        || old.witness != witness(&old.key, &old.roots).map_err(|_| DAMAGED)?
    {
        return Err(DAMAGED);
    }
    if old.key != view.key {
        return Err("The checkout, active branch, detached HEAD or selected scope changed.");
    }
    let current: HashMap<_, _> = view
        .roots
        .iter()
        .map(|root| (root.name.as_str(), root))
        .collect();
    let mut seen = HashSet::new();
    let mut checked = HashSet::new();
    for prior in &old.roots {
        if !seen.insert(&prior.name) {
            return Err(DAMAGED);
        }
        let now = current
            .get(prior.name.as_str())
            .ok_or("A saved history root is missing or no longer points to a commit.")?;
        if prior.symbolic != now.symbolic {
            return Err("A saved reference changed its symbolic target.");
        }
        if prior == *now {
            continue;
        }
        if prior.name.starts_with("refs/tags/")
            || prior.object != prior.tip
            || now.object != now.tip
        {
            return Err("A saved tag or its original object changed.");
        }
        if !full_id(&prior.tip)
            || prior.tip.len() != now.tip.len()
            || prior.tip.bytes().any(|b| b.is_ascii_uppercase())
        {
            return Err(DAMAGED);
        }
        // A sibling may still cover the old tip. Require each named root
        // to be a fast-forward independently before subtracting the union.
        if checked.insert((&prior.tip, &now.tip)) {
            if checked.len() > MAX_ROOT_CHECKS {
                return Err("Too many independently moved roots to verify.");
            }
            verify_advance(path, &prior.tip, &now.tip)?;
        }
    }
    let earlier = unique_tips(&old.roots);
    if tips == earlier {
        return Ok(Vec::new());
    }
    let mut revisions = tips.join("\n") + "\n";
    for id in &earlier {
        revisions.push('^');
        revisions.push_str(id);
        revisions.push('\n');
    }
    let data = refs::walk(
        path,
        &[
            "-c",
            "core.commitGraph=false",
            "rev-list",
            "--topo-order",
            &format!("--max-count={}", MAX_IDS + 1),
        ],
        revisions,
    )
    .map_err(|_| INCOMPLETE)?;
    let result = parse_ids(&data, tips[0].len())?;
    // Date skew can change which excludes Git has traversed when it
    // emits a row. Cross-check the bounded candidate set against two
    // positive walks. For fast-forwarded roots, the old set is a subset
    // of the current one. Retain only the bounded new IDs in memory.
    let ids: HashSet<_> = result.iter().map(String::as_str).collect();
    let mut previous = 0usize;
    let mut overlap = false;
    refs::visit_commits(path, &earlier, |id| {
        previous += 1;
        overlap |= ids.contains(id);
    })
    .map_err(|_| INCOMPLETE)?;
    let mut total = 0usize;
    let mut seen = 0usize;
    refs::visit_commits(path, tips, |id| {
        total += 1;
        if ids.contains(id) {
            seen += 1;
        }
    })
    .map_err(|_| INCOMPLETE)?;
    if overlap || seen != result.len() || previous.checked_add(seen) != Some(total) {
        return Err("Cannot verify the exact difference between these local histories.");
    }
    Ok(result)
}

fn parse_ids(data: &[u8], width: usize) -> std::result::Result<Vec<String>, &'static str> {
    let text = std::str::from_utf8(data).map_err(|_| INCOMPLETE)?;
    let ids: Vec<_> = text.lines().map(str::to_owned).collect();
    if ids.len() > MAX_IDS {
        return Err("More than 50,000 newly reachable commits. No partial list was returned.");
    }
    if ids.iter().any(|id| !full_id(id) || id.len() != width) {
        return Err(INCOMPLETE);
    }
    Ok(ids)
}

fn verify_advance(path: &Path, old: &str, new: &str) -> std::result::Result<(), &'static str> {
    let git = Git::default();
    let kind = git
        .try_run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "cat-file",
                "-t",
                old,
            ],
        )
        .map_err(|_| INCOMPLETE)?;
    if !kind.success || !kind.stderr.is_empty() || kind.stdout.trim() != "commit" {
        return Err("A saved commit could not be verified locally.");
    }
    let check = git
        .try_run_in(
            path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "-c",
                "core.commitGraph=false",
                "merge-base",
                "--is-ancestor",
                old,
                new,
            ],
        )
        .map_err(|_| INCOMPLETE)?;
    match check.status {
        Some(0) if check.stderr.is_empty() => Ok(()),
        Some(1) => Err("A saved branch was rewound or rewritten."),
        _ => Err(INCOMPLETE),
    }
}
