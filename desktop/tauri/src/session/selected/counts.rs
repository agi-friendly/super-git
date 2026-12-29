//! Single-commit line counts for the following pane. The grant identifies
//! an exact first-parent union. Neither a label nor a row number is a path.
use super::{Anchor, Snapshot, FAILED};
#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
use crate::{patch_export, reader::Library};
use serde::{Deserialize, Serialize};
#[cfg(any(test, all(target_os = "macos", feature = "selected-files-lab")))]
use std::collections::HashMap;
#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
use super_git_core::git::log::committed_patch::{self, StatisticsRequest};
#[cfg(any(test, all(target_os = "macos", feature = "selected-files-lab")))]
use super_git_core::git::log::{
    committed_patch::Statistics,
    files::selected::{Kind, Report},
};

const UNAVAILABLE: &str =
    "Line counts unavailable. For merges, choose parent 1 or open Details to compare another parent.";

pub(super) struct Edge {
    pub parent: Option<String>,
    pub parent_count: usize,
}

impl Edge {
    pub(super) fn check(&self, choice: Option<usize>) -> Result<(), String> {
        match (self.parent_count, self.parent.is_some(), choice) {
            (0, false, None) | (1, true, None) | (2..=64, true, Some(1)) => Ok(()),
            _ => Err(UNAVAILABLE.into()),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Counts {
    commit: String,
    parent: Option<String>,
    rows: Vec<Row>,
}

#[derive(Serialize, Deserialize)]
struct Row {
    id: usize,
    added: Option<u64>,
    removed: Option<u64>,
}

impl Counts {
    pub(super) fn validate(
        &self,
        saved: &Snapshot,
        anchors: &[Anchor],
        choice: Option<usize>,
    ) -> Result<(), String> {
        let [anchor] = anchors else {
            return Err(FAILED.into());
        };
        let edge = saved.single.as_ref().ok_or(FAILED)?;
        edge.check(choice)?;
        if self.commit != anchor.selection
            || self.parent != edge.parent
            || self.rows.len() != saved.count
            || self
                .rows
                .iter()
                .enumerate()
                .any(|(id, r)| r.id != id || r.added.is_some() != r.removed.is_some())
        {
            return Err(FAILED.into());
        }
        Ok(())
    }
}

#[cfg(all(target_os = "macos", feature = "selected-files-lab"))]
pub(super) fn read(
    library: &Library,
    anchor: &Anchor,
    report: &Report,
    parent: Option<usize>,
) -> Result<Counts, String> {
    // Bind the native log page again before enumerating any object store.
    let (checkout, query, parents) = patch_export::checked_row(library, anchor)?;
    let [commit] = report.selected.as_slice() else {
        return Err(FAILED.into());
    };
    if checkout.member_id != commit.member_id
        || commit.commit != anchor.selection
        || commit.parent.as_ref() != parents.first()
        || commit.parent_count != parents.len()
    {
        return Err(FAILED.into());
    }
    let edge = Edge {
        parent: commit.parent.clone(),
        parent_count: parents.len(),
    };
    edge.check(parent)?;
    let request = StatisticsRequest {
        query,
        member_id: checkout.member_id.clone(),
        parent: edge.parent,
    };
    let result = committed_patch::statistics(request, || false).map_err(|_| UNAVAILABLE)?;
    if library.location(anchor.repo)? != checkout {
        return Err(FAILED.into());
    }
    join(report, result)
}

#[cfg(any(test, all(target_os = "macos", feature = "selected-files-lab")))]
fn join(report: &Report, stats: Statistics) -> Result<Counts, String> {
    let [commit] = report.selected.as_slice() else {
        return Err(FAILED.into());
    };
    if stats.commit != commit.commit
        || stats.parent != commit.parent
        || stats.parent_count != commit.parent_count
        || report.rows.len() > 4096
        || stats.rows.len() > report.rows.len()
    {
        return Err(FAILED.into());
    }
    // Git returns one R100 statistic, but the union exposes both names.
    // Pair both raw endpoints and require reciprocal rename evidence.
    let mut paths = HashMap::new();
    for row in &stats.rows {
        if row.added.is_some() != row.removed.is_some() {
            return Err(FAILED.into());
        }
        let kind = match (&*row.status, row.original_token.as_deref()) {
            ("A", None) => Kind::Added,
            ("M", None) => Kind::Modified,
            ("D", None) => Kind::Deleted,
            ("T", None) => Kind::TypeChanged,
            ("R100", Some(old)) => {
                if paths
                    .insert(old, (Kind::RenamedFrom, Some(row.token.as_str()), row))
                    .is_some()
                {
                    return Err(FAILED.into());
                }
                Kind::RenamedTo
            }
            _ => return Err(FAILED.into()),
        };
        if paths
            .insert(
                row.token.as_str(),
                (kind, row.original_token.as_deref(), row),
            )
            .is_some()
        {
            return Err(FAILED.into());
        }
    }
    let mut rows = Vec::with_capacity(report.rows.len());
    for (id, path) in report.rows.iter().enumerate() {
        let [change] = path.changes.as_slice() else {
            return Err(FAILED.into());
        };
        let (kind, counterpart, counts) = paths.remove(path.token.as_str()).ok_or(FAILED)?;
        if change.selected != 0
            || change.kind != kind
            || change.counterpart.as_deref() != counterpart
        {
            return Err(FAILED.into());
        }
        rows.push(Row {
            id,
            added: counts.added,
            removed: counts.removed,
        });
    }
    if !paths.is_empty() {
        return Err(FAILED.into());
    }
    Ok(Counts {
        commit: stats.commit,
        parent: stats.parent,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super_git_core::git::log::{
        committed_patch::Statistic,
        files::selected::{Change, Row as PathRow, SelectedCommit},
    };

    fn changed(token: &str, kind: Kind, other: Option<&str>) -> PathRow {
        PathRow {
            source: 1,
            member_id: "m".into(),
            token: token.into(),
            label: "same".into(),
            changes: vec![Change {
                selected: 0,
                kind,
                counterpart: other.map(str::to_owned),
            }],
        }
    }

    #[test]
    fn exact_rename_uses_both_raw_paths_even_when_all_labels_collide() {
        let commit = SelectedCommit {
            source: 1,
            member_id: "m".into(),
            commit: "a".repeat(40),
            parent: Some("b".repeat(40)),
            parent_number: Some(1),
            parent_count: 1,
        };
        let stats = || Statistics {
            commit: "a".repeat(40),
            parent: Some("b".repeat(40)),
            parent_count: 1,
            rows: vec![
                Statistic {
                    status: "R100".into(),
                    token: "63".into(),
                    original_token: Some("61".into()),
                    label: "same".into(),
                    original_label: Some("same".into()),
                    added: Some(0),
                    removed: Some(0),
                },
                Statistic {
                    status: "M".into(),
                    token: "62".into(),
                    original_token: None,
                    label: "same".into(),
                    original_label: None,
                    added: None,
                    removed: None,
                },
            ],
        };
        let mut report = Report {
            selected: vec![commit],
            rows: vec![
                changed("61", Kind::RenamedFrom, Some("63")),
                changed("62", Kind::Modified, None),
                changed("63", Kind::RenamedTo, Some("61")),
            ],
        };
        let counts = join(&report, stats()).unwrap();
        let ids: Vec<_> = counts
            .rows
            .iter()
            .map(|r| (r.id, r.added, r.removed))
            .collect();
        assert_eq!(
            ids,
            [
                (0, Some(0), Some(0)),
                (1, None, None),
                (2, Some(0), Some(0))
            ]
        );
        let mut wrong = stats();
        wrong.rows[0].original_token = Some("62".into());
        assert!(join(&report, wrong).is_err());
        let mut missing = stats();
        missing.rows.pop();
        assert!(join(&report, missing).is_err());
        report.rows[2].changes[0].counterpart = Some("62".into());
        assert!(join(&report, stats()).is_err());
    }

    #[test]
    fn roots_and_single_parents_have_no_parent_selector() {
        for parent_count in [0, 1] {
            let edge = Edge {
                parent_count,
                parent: (parent_count == 1).then(|| "f".repeat(40)),
            };
            assert!(edge.check(None).is_ok());
            assert!(edge.check(Some(1)).is_err());
        }
    }
}
