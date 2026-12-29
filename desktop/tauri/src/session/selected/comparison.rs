//! Isolated worker data. Display labels are never used as Git paths.
#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
use super::Feed;
use super::{counts, Action, Anchor, FAILED, INVALID};
use crate::reader::{Library, ReadRequest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use super_git_core::git::log::{files::selected, refs};

#[derive(Serialize, Deserialize)]
pub enum Output {
    Files { report: Report, digest: [u8; 32] },
    Diff(Diff),
    Stats(counts::Counts),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Diff {
    Accumulated {
        base: Option<String>,
        revision: String,
        selected: Vec<String>,
        no_net_changes: bool,
        text: Option<String>,
    },
    Separate {
        reason: String,
        edges: Vec<Edge>,
    },
}

#[derive(Serialize, Deserialize)]
pub struct Edge {
    commit: String,
    parent: Option<String>,
    text: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Report {
    sources: Vec<Source>,
    selected: Vec<Commit>,
    rows: Vec<PathRow>,
}

#[derive(Serialize, Deserialize)]
struct Source {
    source: usize,
    name: String,
    path: String,
}

#[derive(Serialize, Deserialize)]
struct Commit {
    source: usize,
    commit: String,
    parent: Option<String>,
    parent_number: Option<usize>,
    parent_count: usize,
}

#[derive(Serialize, Deserialize)]
struct PathRow {
    source: usize,
    id: usize,
    label: String,
    parts: Vec<String>,
    changes: Vec<Change>,
}

#[derive(Serialize, Deserialize)]
struct Change {
    selected: usize,
    kind: String,
    counterpart: Option<usize>,
}

impl Report {
    pub(super) fn count(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn single(&self) -> Option<counts::Edge> {
        let [commit] = self.selected.as_slice() else {
            return None;
        };
        Some(counts::Edge {
            parent: commit.parent.clone(),
            parent_count: commit.parent_count,
        })
    }

    pub(super) fn matches(&self, anchors: &[Anchor]) -> bool {
        self.selected.len() == anchors.len()
            && self
                .selected
                .iter()
                .zip(anchors)
                .all(|(c, a)| c.source == a.repo && c.commit == a.selection)
    }
}

fn grants(library: &Library, anchors: &[Anchor]) -> Result<selected::Request, String> {
    let first = anchors.first().ok_or(INVALID)?;
    let checkout = library.location(first.repo)?;
    if checkout.identity != first.identity {
        return Err(FAILED.into());
    }
    let mut selected = Vec::with_capacity(anchors.len());
    for a in anchors {
        if a.repo != first.repo
            || a.identity != first.identity
            || a.head != first.head
            || a.branch != first.branch
            || a.scope != first.scope
            || a.snapshot != first.snapshot
        {
            return Err(INVALID.into());
        }
        let scope = ReadRequest {
            repo: a.repo,
            scope: a.scope.clone(),
            snapshot: Some(a.snapshot.clone()),
            offset: a.offset,
            mode: "window".into(),
        }
        .checked_scope()?;
        selected.push(selected::Grant {
            source: a.repo,
            member_id: checkout.member_id.clone(),
            query: refs::RefRequest {
                path: checkout.path.clone(),
                git_dir: checkout.git_dir.clone(),
                family: checkout.family.clone(),
                instance: checkout.instance.clone(),
                head: a.head.clone(),
                branch: a.branch.clone(),
                scope,
                offset: a.offset,
                selection: Some(a.selection.clone()),
            },
        });
    }
    Ok(selected::Request { selected })
}

// Called only inside the process-tree-bounded worker. Raw Git paths stay
// native, including exact rename pairs and visually colliding filenames.
#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
pub fn inspect(
    library: &Library,
    anchors: &[Anchor],
    feed: Feed,
    action: Action,
) -> Result<Output, String> {
    feed.validate(anchors.len())?;
    let request = grants(library, anchors)?;
    let output = selected::inspect(request.clone(), || false).map_err(|_| FAILED)?;
    let first = &anchors[0];
    let checkout = library.location(first.repo)?;
    if checkout.identity != first.identity
        || output.selected.len() != anchors.len()
        || output
            .selected
            .iter()
            .zip(anchors)
            .any(|(row, a)| row.source != a.repo || row.commit != a.selection)
        || output
            .selected
            .iter()
            .any(|r| r.member_id != checkout.member_id)
        || output
            .rows
            .iter()
            .any(|r| r.member_id != checkout.member_id || r.source != first.repo)
    {
        return Err(FAILED.into());
    }
    let digest: [u8; 32] = Sha256::digest(serde_json::to_vec(&output).map_err(|_| FAILED)?).into();
    if let Action::Stats {
        digest: expected,
        parent,
    } = action
    {
        if feed != Feed::Follow || anchors.len() != 1 || digest != expected {
            return Err(FAILED.into());
        }
        return counts::read(library, first, &output, parent).map(Output::Stats);
    }
    if let Action::Diff(compare) = action {
        if digest != compare.digest {
            return Err(FAILED.into());
        }
        let row = output.rows.get(compare.row).ok_or(FAILED)?;
        let query = selected::diff::Query {
            selection: request,
            source: row.source,
            token: row.token.clone(),
        };
        let result = selected::diff::read(query, || false).map_err(|_| FAILED)?;
        if library.location(first.repo)? != checkout {
            return Err(FAILED.into());
        }
        return format_diff(result, row.source, Some(&row.token));
    }
    let label = checkout.path.to_str().ok_or(FAILED)?.to_owned();
    display_report(output, digest, anchors, checkout, label)
}

// The ordinary comparison is derived from numbered rows of the current
// native report. There is no path, ref expression, or statistics request.
pub fn inspect_union(
    library: &Library,
    anchors: &[Anchor],
    action: Action,
) -> Result<Output, String> {
    if !(2..=selected::MAX_COMMITS).contains(&anchors.len())
        || matches!(action, Action::Stats { .. })
    {
        return Err(INVALID.into());
    }
    let first = &anchors[0];
    let request = grants(library, anchors)?;
    let member = request.selected[0].member_id.clone();
    let recheck = || {
        let checkout = library.location(first.repo)?;
        if checkout.identity != first.identity || checkout.member_id != member {
            return Err(FAILED.to_owned());
        }
        Ok(checkout)
    };
    if let Action::Diff(choice) = action {
        // The core rederives both the selected set and this exact path by
        // ordinal, checking the original digest before any patch is read.
        let result = selected::diff::read_log_row(request, choice.digest, choice.row, || false)
            .map_err(|_| FAILED)?;
        recheck()?;
        return format_diff(result, first.repo, None);
    }
    let output = selected::inspect_log(request, || false).map_err(|_| FAILED)?;
    let checkout = recheck()?;
    if output
        .selected
        .iter()
        .any(|c| c.member_id != member || c.source != first.repo)
        || output
            .rows
            .iter()
            .any(|row| row.member_id != member || row.source != first.repo)
    {
        return Err(FAILED.into());
    }
    let digest = Sha256::digest(serde_json::to_vec(&output).map_err(|_| FAILED)?).into();
    // The example shows its own fixture path. The ordinary log needs only
    // the already visible scoped label, never native checkout coordinates.
    display_report(output, digest, anchors, checkout, first.scope.clone())
}

fn format_diff(
    result: selected::diff::View,
    expected: usize,
    expected_token: Option<&str>,
) -> Result<Output, String> {
    let diff = match result {
        selected::diff::View::Accumulated {
            source,
            token,
            base,
            revision,
            selected,
            no_net_changes,
            text,
        } if source == expected && expected_token.is_none_or(|id| id == token) => {
            Diff::Accumulated {
                base,
                revision,
                selected: selected.into_iter().map(|c| c.commit).collect(),
                no_net_changes,
                text,
            }
        }
        selected::diff::View::Separate {
            source,
            token,
            reason,
            edges,
        } if source == expected && expected_token.is_none_or(|id| id == token) => Diff::Separate {
            reason: reason.to_owned(),
            edges: edges
                .into_iter()
                .map(|edge| Edge {
                    commit: edge.commit.commit,
                    parent: edge.commit.parent,
                    text: edge.text,
                })
                .collect(),
        },
        _ => return Err(FAILED.into()),
    };
    Ok(Output::Diff(diff))
}

fn display_report(
    output: selected::Report,
    digest: [u8; 32],
    anchors: &[Anchor],
    checkout: crate::reader::Checkout,
    source_label: String,
) -> Result<Output, String> {
    let first = anchors.first().ok_or(FAILED)?;
    let selected = output
        .selected
        .into_iter()
        .map(|c| Commit {
            source: c.source,
            commit: c.commit,
            parent: c.parent,
            parent_number: c.parent_number,
            parent_count: c.parent_count,
        })
        .collect();
    let ids: HashMap<_, _> = output
        .rows
        .iter()
        .enumerate()
        .map(|(i, r)| ((r.source, r.token.as_str()), i))
        .collect();
    let mut rows = Vec::with_capacity(output.rows.len());
    for (id, r) in output.rows.iter().enumerate() {
        let mut changes = Vec::with_capacity(r.changes.len());
        for c in &r.changes {
            let counterpart = c
                .counterpart
                .as_ref()
                .map(|raw| ids.get(&(r.source, raw.as_str())).copied().ok_or(FAILED))
                .transpose()?;
            changes.push(Change {
                selected: c.selected,
                kind: match c.kind {
                    selected::Kind::Added => "added",
                    selected::Kind::Modified => "modified",
                    selected::Kind::Deleted => "deleted",
                    selected::Kind::TypeChanged => "type_changed",
                    selected::Kind::RenamedFrom => "renamed_from",
                    selected::Kind::RenamedTo => "renamed_to",
                }
                .into(),
                counterpart,
            });
        }
        // The core escapes control and invalid bytes but preserves literal
        // slash separators. Refuse a pathological tree instead of recursing.
        let parts: Vec<_> = r.label.split('/').map(str::to_owned).collect();
        if parts.len() > 128 {
            return Err(FAILED.into());
        }
        rows.push(PathRow {
            source: r.source,
            id,
            label: r.label.clone(),
            parts,
            changes,
        });
    }
    let report = Report {
        sources: vec![Source {
            source: first.repo,
            name: checkout.name,
            path: source_label,
        }],
        selected,
        rows,
    };
    if !report.matches(anchors)
        || serde_json::to_vec(&report).map_err(|_| FAILED)?.len() > 2 * 1024 * 1024
    {
        return Err(FAILED.into());
    }
    Ok(Output::Files { report, digest })
}
