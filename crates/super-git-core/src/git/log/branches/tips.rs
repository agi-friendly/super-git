//! Reachability is relative to one verified local branch and its exact tip.
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use super::super::{bounded_read, full_id, invalid, parse_log, refs, LogCommit, LOG_FORMAT};
use crate::git::command::Git;
use crate::Result;

const CHANGED: &str = "Branch tips changed or could not be verified. Refresh the review.";

pub(super) struct Tip {
    pub name: String,
    pub upstream: Option<String>,
    pub sha: String,
    pub subject: String,
    pub authored_at: String,
    pub committed_at: String,
    pub merged: Option<bool>,
}

impl Tip {
    fn from_commit(commit: &LogCommit) -> Self {
        Self {
            name: String::new(),
            upstream: None,
            sha: commit.sha.clone(),
            subject: commit.subject.clone(),
            authored_at: commit.authored_at.clone(),
            committed_at: commit.committed_at.clone(),
            merged: None,
        }
    }
}

fn local_base(refs: &[refs::Reference], name: &str, sha: &str) -> bool {
    !name.is_empty()
        && full_id(sha)
        && refs.iter().any(|r| {
            r.name.strip_prefix("refs/heads/") == Some(name)
                && r.kind == "local"
                && r.symbolic.is_none()
                && r.object == sha
                && r.tip.as_deref() == Some(sha)
        })
}

pub(super) fn read(
    root: &Path,
    refs: &[refs::Reference],
    base: &str,
    base_sha: &str,
) -> Result<Vec<Tip>> {
    let git = Git::default();
    if !local_base(refs, base, base_sha) || refs::graph_boundary(&git, root)?.is_some() {
        return Err(invalid(CHANGED).into());
    }

    // Missing from --merged alone does not prove "not merged": the ref may
    // have disappeared. Require two disjoint, complete partitions of the catalog.
    let query = |filter: &str| {
        bounded_read(
            &git,
            root,
            &[
                "for-each-ref",
                filter,
                "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)%00",
                "--",
                "refs/heads/",
            ],
        )
    };
    let merged = query(&format!("--merged={base_sha}"))?;
    let unmerged = query(&format!("--no-merged={base_sha}"))?;
    let branches = partitions(refs, base_sha, &merged, &unmerged)?;
    let commits = metadata(root, branches.iter().map(|b| b.sha).collect())?;
    if refs::graph_boundary(&git, root)?.is_some() {
        return Err(invalid(CHANGED).into());
    }
    branches
        .into_iter()
        .map(|b| {
            let commit = commits.get(b.sha).ok_or_else(|| invalid(CHANGED))?;
            Ok(Tip {
                name: b.name.to_owned(),
                upstream: b.upstream.map(str::to_owned),
                merged: Some(b.merged),
                ..Tip::from_commit(commit)
            })
        })
        .collect()
}

pub(super) fn detached(root: &Path, sha: &str) -> Result<Tip> {
    let commits = metadata(root, BTreeSet::from([sha]))?;
    Ok(Tip::from_commit(
        commits.get(sha).ok_or_else(|| invalid(CHANGED))?,
    ))
}

// Use the log's exact %s, %aI and %cI once per distinct object, including
// when many branch names share a tip. No revision expressions enter stdin.
fn metadata(root: &Path, ids: BTreeSet<&str>) -> Result<HashMap<String, LogCommit>> {
    if ids.is_empty() || ids.iter().any(|id| !full_id(id)) {
        return Err(invalid(CHANGED).into());
    }
    let data = refs::walk(
        root,
        &[
            "log",
            "--no-walk=unsorted",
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
        ],
        ids.iter().copied().collect::<Vec<_>>().join("\n") + "\n",
    )?;
    let commits = parse_log(&data)?;
    if commits.len() != ids.len()
        || commits
            .iter()
            .zip(ids)
            .any(|(c, id)| c.sha != id || c.authored_at.is_empty() || c.committed_at.is_empty())
    {
        return Err(invalid(CHANGED).into());
    }
    Ok(commits.into_iter().map(|c| (c.sha.clone(), c)).collect())
}

struct Branch<'a> {
    name: &'a str,
    sha: &'a str,
    upstream: Option<&'a str>,
    merged: bool,
}

fn partitions<'a>(
    refs: &[refs::Reference],
    base_sha: &str,
    merged: &'a [u8],
    unmerged: &'a [u8],
) -> Result<Vec<Branch<'a>>> {
    let mut rows = HashMap::new();
    for (bytes, merged) in [(merged, true), (unmerged, false)] {
        let text = std::str::from_utf8(bytes).map_err(|_| invalid(CHANGED))?;
        if !text.is_empty() && !text.ends_with("\0\n") {
            return Err(invalid(CHANGED).into());
        }
        for record in text.split_terminator('\n') {
            let fields: Vec<_> = record.split('\0').collect();
            let [reference, sha, "", upstream, ""] = fields.as_slice() else {
                return Err(invalid(CHANGED).into());
            };
            let name = reference
                .strip_prefix("refs/heads/")
                .ok_or_else(|| invalid(CHANGED))?;
            let upstream = match *upstream {
                "" => None,
                value
                    if ["refs/heads/", "refs/remotes/"].iter().any(|prefix| {
                        value
                            .strip_prefix(prefix)
                            .is_some_and(|tail| !tail.is_empty())
                    }) && !value.bytes().any(|b| b.is_ascii_control() || b == b' ') =>
                {
                    Some(value)
                }
                _ => return Err(invalid(CHANGED).into()),
            };
            let branch = Branch {
                name,
                sha,
                upstream,
                merged,
            };
            if name.is_empty()
                || sha.len() != base_sha.len()
                || !full_id(sha)
                || (*sha == base_sha && !merged)
                || rows.insert(*reference, branch).is_some()
            {
                return Err(invalid(CHANGED).into());
            }
        }
    }

    let mut result = Vec::new();
    let mut reachability = HashMap::new();
    for reference in refs.iter().filter(|r| r.kind == "local") {
        let row = rows
            .remove(reference.name.as_str())
            .ok_or_else(|| invalid(CHANGED))?;
        if reference.symbolic.is_some()
            || reference.object != row.sha
            || reference.tip.as_deref() != Some(row.sha)
            || reachability
                .insert(row.sha, row.merged)
                .is_some_and(|previous| previous != row.merged)
        {
            return Err(invalid(CHANGED).into());
        }
        result.push(row);
    }
    if !rows.is_empty() {
        return Err(invalid(CHANGED).into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn local(name: &str, sha: &str) -> refs::Reference {
        refs::Reference {
            name: format!("refs/heads/{name}"),
            kind: "local".into(),
            object: sha.into(),
            tip: Some(sha.into()),
            subject: String::new(),
            timestamp: None,
            symbolic: None,
        }
    }

    #[test]
    fn base_must_be_a_direct_local_branch_at_the_exact_tip() {
        let name = "topic/한글";
        let mut refs = [local(name, B), local("main", A)];
        assert!(local_base(&refs, name, B));
        assert!(!local_base(&refs, name, A));
        assert!(!local_base(&refs, name, &B[..12]));
        assert!(!local_base(&refs, "refs/heads/topic/한글", B));
        refs[0].symbolic = Some("refs/heads/other".into());
        assert!(!local_base(&refs, name, B));
        refs[0].symbolic = None;
        refs[0].name = format!("refs/tags/{name}");
        assert!(!local_base(&refs, name, B));
    }

    #[test]
    fn retains_exact_ref_identity_and_catalog_order_for_shared_tips() {
        let refs = [local("topic/한글", B), local("main", A), local("second", A)];
        let merged = format!(
            "refs/heads/second\0{A}\0\0\0\nrefs/heads/main\0{A}\0\0refs/remotes/team/main\0\n"
        );
        let other = format!("refs/heads/topic/한글\0{B}\0\0refs/heads/main\0\n");
        let rows = partitions(&refs, A, merged.as_bytes(), other.as_bytes()).unwrap();
        assert_eq!(rows[0].name, "topic/한글");
        assert!(!rows[0].merged);
        assert_eq!(rows[0].upstream, Some("refs/heads/main"));
        assert_eq!(rows[1].upstream, Some("refs/remotes/team/main"));
        assert!(rows[1].merged && rows[2].merged);
        assert_eq!(rows[2].upstream, None);
    }

    #[test]
    fn never_interprets_changed_missing_or_partial_evidence_as_unmerged() {
        let refs = [local("main", A), local("topic", B)];
        let main = format!("refs/heads/main\0{A}\0\0\0\n");
        let topic = format!("refs/heads/topic\0{B}\0\0\0\n");
        for other in [
            String::new(),
            topic.replace(B, A),
            topic.replace("topic", "other"),
            topic.replace("\0\0\0", "\0refs/heads/main\0\0"),
            topic.trim_end().to_owned(),
            format!("{topic}{topic}"),
            format!("{topic}{main}"),
        ] {
            assert!(partitions(&refs, A, main.as_bytes(), other.as_bytes()).is_err());
        }
    }
}
