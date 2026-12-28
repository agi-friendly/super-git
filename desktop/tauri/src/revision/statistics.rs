//! A Details ticket permits one displayed commit, never a caller's SHA or path.
//! Counts are independent of the patch preview and its save permission.
use super::{Anchor, ChangedFile, Details, Library, Viewer, INVALID};
use crate::{navigation::Navigation, patch_export};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Write};
use super_git_core::git::log::committed_patch::{self, Statistics, StatisticsRequest};

const UNAVAILABLE: &str =
    "Cannot verify these line counts. Reload Details or choose a smaller comparison.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    ticket: String,
    // A merge never silently defaults to the first parent.
    #[serde(deserialize_with = "Option::deserialize")]
    parent: Option<usize>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub anchor: Anchor,
    parent: Option<usize>,
    parents: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Output {
    plan: Plan,
    result: Statistics,
}

#[derive(Serialize)]
pub struct Reply {
    commit: String,
    parent: Option<String>,
    parent_count: usize,
    rows: Vec<Row>,
}

#[derive(Serialize)]
struct Row {
    status: String,
    label: String,
    original_label: Option<String>,
    added: Option<u64>,
    removed: Option<u64>,
    index: Option<usize>,
    original_index: Option<usize>,
}

pub(super) struct FirstParent {
    parents: Vec<String>,
    files: Vec<ChangedFile>,
}

impl FirstParent {
    pub(super) fn from_details(details: &Details) -> Self {
        Self {
            parents: details.parents.clone(),
            files: details.files.clone(),
        }
    }
}

impl Plan {
    fn parent_id(&self) -> Result<Option<&str>, String> {
        match (self.parents.as_slice(), self.parent) {
            ([], None) => Ok(None),
            ([only], None) => Ok(Some(only)),
            (many, Some(n))
                if many.len() > 1 && many.len() <= 64 && (1..=many.len()).contains(&n) =>
            {
                Ok(Some(&many[n - 1]))
            }
            _ => Err(INVALID.into()),
        }
    }
}

impl Viewer {
    pub fn statistics_plan(
        &self,
        navigation: &Navigation,
        request: &Request,
    ) -> Result<Plan, String> {
        let (ticket, row) = self.details_row(&request.ticket)?;
        let plan = Plan {
            anchor: navigation.anchor(&ticket, row)?,
            parent: request.parent,
            parents: self.details_paths.as_ref().ok_or(INVALID)?.parents.clone(),
        };
        plan.parent_id()?;
        Ok(plan)
    }

    pub fn publish_statistics(
        &self,
        navigation: &Navigation,
        request: &Request,
        output: Output,
    ) -> Result<Reply, String> {
        let expected = self.statistics_plan(navigation, request)?;
        let report = output.result;
        if output.plan != expected
            || report.commit != expected.anchor.selection
            || report.parent.as_deref() != expected.parent_id()?
            || report.parent_count != expected.parents.len()
        {
            return Err(INVALID.into());
        }
        let files = &self.details_paths.as_ref().ok_or(INVALID)?.files;
        let first = expected.parent.unwrap_or(1) == 1;
        display(first.then_some(files.as_slice()), report)
    }
}

// Details uses --no-renames. One exact rename in Table corresponds to both
// an addition and a deletion there. Never pair by display label or row order.
// Other merge parents have no jump into the first-parent patch.
fn display(first: Option<&[ChangedFile]>, report: Statistics) -> Result<Reply, String> {
    if report.rows.len() > 4096 {
        return Err(UNAVAILABLE.into());
    }
    let mut paths = HashMap::new();
    if let Some(files) = first {
        for (i, file) in files.iter().enumerate() {
            let mut token = String::with_capacity(file.path.len() * 2);
            for byte in file.path.as_bytes() {
                write!(token, "{byte:02x}").map_err(|_| INVALID)?;
            }
            if paths.insert(token, (i, &file.status)).is_some() {
                return Err(INVALID.into());
            }
        }
    }
    let mut take = |token: &str, status: &str| -> Result<Option<usize>, String> {
        if first.is_none() {
            return Ok(None);
        }
        let (index, actual) = paths.remove(token).ok_or(INVALID)?;
        if actual != status {
            return Err(INVALID.into());
        }
        Ok(Some(index))
    };
    let mut rows = Vec::with_capacity(report.rows.len());
    for row in report.rows {
        let rename = row.status == "R100";
        if rename != row.original_token.is_some()
            || rename != row.original_label.is_some()
            || row.added.is_some() != row.removed.is_some()
        {
            return Err(INVALID.into());
        }
        let index = take(&row.token, if rename { "A" } else { &row.status })?;
        let original_index = match row.original_token {
            Some(token) => take(&token, "D")?,
            None => None,
        };
        rows.push(Row {
            status: row.status,
            label: row.label,
            original_label: row.original_label,
            added: row.added,
            removed: row.removed,
            index,
            original_index,
        });
    }
    if !paths.is_empty() {
        return Err(INVALID.into());
    }
    Ok(Reply {
        commit: report.commit,
        parent: report.parent,
        parent_count: report.parent_count,
        rows,
    })
}

// The host owns cancellation of this one-shot process and its Git descendants.
// Verify the selected row before the core even enumerates local object stores.
pub fn inspect(library: &Library, plan: Plan) -> Result<Output, String> {
    let (checkout, query, parents) = patch_export::checked_row(library, &plan.anchor)?;
    if parents != plan.parents {
        return Err(INVALID.into());
    }
    let request = StatisticsRequest {
        query,
        member_id: checkout.member_id.clone(),
        parent: plan.parent_id()?.map(str::to_owned),
    };
    let result = committed_patch::statistics(request, || false).map_err(|_| UNAVAILABLE)?;
    if library.location(plan.anchor.repo)? != checkout {
        return Err(INVALID.into());
    }
    Ok(Output { plan, result })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use super_git_core::git::log::committed_patch::Statistic;

    #[test]
    fn renderer_has_only_a_details_ticket_and_a_nullable_parent_ordinal() {
        for denied in [
            json!({"ticket":"details"}),
            json!({"ticket":"details","parent":"HEAD"}),
            json!({"ticket":"details","parent":null,"path":"x"}),
            json!({"ticket":"details","parent":null,"token":"61"}),
            json!({"ticket":"details","parent":null,"selection":"a".repeat(40)}),
            json!({"ticket":"details","parent":1,"member_id":"other"}),
        ] {
            assert!(serde_json::from_value::<Request>(denied).is_err());
        }
        let _: Request = serde_json::from_value(json!({"ticket":"details","parent":2})).unwrap();
    }

    fn report() -> Statistics {
        Statistics {
            commit: "a".repeat(40),
            parent: Some("b".repeat(40)),
            parent_count: 2,
            rows: vec![Statistic {
                status: "R100".into(),
                token: "622f78".into(),
                label: "b/x".into(),
                original_token: Some("612f78".into()),
                original_label: Some("a/x".into()),
                added: Some(0),
                removed: Some(0),
            }],
        }
    }

    #[test]
    fn exact_rename_pairs_both_patch_sections_without_exporting_path_tokens() {
        let files = [
            ChangedFile {
                status: "D".into(),
                path: "a/x".into(),
            },
            ChangedFile {
                status: "A".into(),
                path: "b/x".into(),
            },
        ];
        let shown = serde_json::to_value(display(Some(&files), report()).unwrap()).unwrap();
        assert_eq!(shown["rows"][0]["index"], 1);
        assert_eq!(shown["rows"][0]["original_index"], 0);
        assert!(!shown.to_string().contains("token"));
        let other = display(None, report()).unwrap();
        assert_eq!(other.rows[0].index, None);
        assert_eq!(other.rows[0].original_index, None);

        let mut different = report();
        different.rows[0].token = "632f78".into();
        assert!(display(Some(&files), different).is_err());
        let mut missing = report();
        missing.rows.clear();
        assert!(display(Some(&files), missing).is_err());
        let mut duplicate = report();
        duplicate.rows.push(report().rows.pop().unwrap());
        assert!(display(Some(&files), duplicate).is_err());
    }
}
