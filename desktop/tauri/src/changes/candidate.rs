//! A local content comparison only. The existing reader may inspect one
//! approved row. It has no grant to walk every tracked file or look up an
//! account for a commit. Keep policy and identity explicitly unverified.
use super::*;
use super_git_core::git::local_commit;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase", deny_unknown_fields)]
pub enum Assessment {
    Limited {
        reason: Reason,
        blob: String,
        patch: String,
        remaining: Vec<String>,
        excluded: Vec<String>,
        excluded_patch: String,
    },
    Blocked {
        reason: Reason,
    },
    Unknown {
        reason: Reason,
    },
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    Draft,
    Target,
    Layout,
    Files,
    Evidence,
    Boundary,
}

impl Assessment {
    pub(crate) fn attach_message(
        &mut self,
        current: &crate::workspace::DraftView,
    ) -> Option<String> {
        if !matches!(self, Self::Limited { .. }) {
            return None;
        }
        if let Ok(Some(message)) = current.review_message() {
            if local_commit::message_blocker(message).is_none() {
                return Some(message.to_owned());
            }
        }
        // A missing, moved or blank draft must not leave a success-looking
        // comparison behind. Ordinary Read Staged Diffs remains independent.
        *self = Self::Blocked {
            reason: Reason::Draft,
        };
        None
    }
}

pub(crate) fn observe(
    target: &Checkout,
    page: &log::LogPage,
    rows: &[FileChange],
    row: usize,
    index: &[u8; 32],
) -> Result<Assessment, String> {
    let change = selected(rows, row, Side::Staged)?;
    if !target.main || target.scope.is_some() || target.git_dir != target.path.join(".git") {
        return Ok(Assessment::Blocked {
            reason: Reason::Layout,
        });
    }
    if page.head.is_none() || page.branch.is_none() || page.branch.as_ref() != Some(&target.branch)
    {
        return Ok(Assessment::Blocked {
            reason: Reason::Target,
        });
    }

    // Reuse the normal preview's exact path checks without requesting
    // working bytes for other rows or carrying any untracked content.
    if change.index != 'M'
        || !matches!(change.worktree, ' ' | 'M')
        || crate::preview::validate_rows(rows).is_err()
    {
        return Ok(Assessment::Blocked {
            reason: Reason::Files,
        });
    }
    let Ok(content) =
        working_diff::inspect_staged_content(comparison(page, change, Side::Staged), index)
    else {
        return Ok(Assessment::Unknown {
            reason: Reason::Evidence,
        });
    };
    let mut remaining = Vec::new();
    let mut excluded = Vec::new();
    for (index, file) in rows.iter().enumerate() {
        if index != row && !matches!(file.index, ' ' | '?') {
            remaining.push(file.path.clone());
        }
        if file.worktree != ' ' {
            excluded.push(file.path.clone());
        }
    }
    Ok(Assessment::Limited {
        reason: Reason::Boundary,
        blob: content.blob,
        patch: content.patch,
        remaining,
        excluded,
        excluded_patch: content.excluded_patch,
    })
}
