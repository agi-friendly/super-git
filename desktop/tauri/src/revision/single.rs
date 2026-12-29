//! A non-navigable projection of one verified row. A path read cannot
//! create a viewer ticket, grant a historical blob, or prepare an export.
use super::{
    check_row, display_data, history, refs, Action, Anchor, Body, ChangedFile, Output, Plan,
    CHANGED, INVALID,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PATHS: &str="Cannot verify the complete changed-file list. Check local history and the 1 MiB or 4,096-path limits.";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Paths {
    sha: String,
    parents: Vec<String>,
    files: Vec<ChangedFile>,
}

#[derive(Serialize)]
pub(crate) struct SingleFiles {
    #[serde(flatten)]
    paths: Paths,
    patch: Option<String>,
}

pub(super) fn paths(query: refs::RefRequest) -> Result<Paths, String> {
    let data = if query.scope.kind == "head" {
        check_row(&query)?;
        let result = history::changed_paths(head_request(&query)?).map_err(|_| PATHS)?;
        check_row(&query)?;
        result
    } else {
        history::ref_detail::changed_paths(query).map_err(|_| PATHS)?
    };
    display_data(data)
}

pub(super) fn head_request(query: &refs::RefRequest) -> Result<history::HistoryRequest, String> {
    Ok(history::HistoryRequest {
        path: query.path.clone(),
        git_dir: query.git_dir.clone(),
        family: query.family.clone(),
        instance: query.instance.clone(),
        sha: query.selection.clone().ok_or(INVALID)?,
        proof: None,
    })
}

impl SingleFiles {
    pub(crate) fn plan(anchor: Anchor, counts: bool) -> Plan {
        Plan {
            anchor,
            action: if counts {
                Action::Details
            } else {
                Action::Paths
            },
            previous: String::new(),
            #[cfg(target_os = "macos")]
            details_row: None,
        }
    }

    pub(crate) fn project(plan: &Plan, output: Output) -> Result<(Self, [u8; 32]), String> {
        if plan.anchor != output.anchor
            || output.action != plan.action
            || output.snapshot != plan.anchor.snapshot
        {
            return Err(CHANGED.into());
        }
        let (paths, patch) = match output.body {
            Body::Paths(paths) if matches!(plan.action, Action::Paths) => (paths, None),
            Body::Details(details)
                if matches!(plan.action, Action::Details) && !details.verified =>
            {
                (
                    Paths {
                        sha: details.sha,
                        parents: details.parents,
                        files: details.files,
                    },
                    Some(details.patch),
                )
            }
            _ => return Err(INVALID.into()),
        };
        if paths.sha != plan.anchor.selection || paths.files.len() > 4096 {
            return Err(CHANGED.into());
        }
        // Match the complete ordered list and parent edge, including both
        // sides of a move, before allowing the patch to supply Table counts.
        let raw = serde_json::to_vec(&paths).map_err(|_| INVALID)?;
        if raw.len() > 1024 * 1024 {
            return Err(PATHS.into());
        }
        let digest = Sha256::digest(raw).into();
        Ok((Self { paths, patch }, digest))
    }
}
