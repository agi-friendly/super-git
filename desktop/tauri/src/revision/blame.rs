//! Integration unit: invoke only from the isolated revision worker after the
//! native Viewer has resolved an existing Blob ticket and its opaque token.
//! Never deserialize an Anchor or token directly from renderer IPC.
use super::{Anchor, CHANGED, INVALID, UNAVAILABLE};
use crate::reader::{Library, ReadRequest};
use serde::{Deserialize, Serialize};
use super_git_core::git::log::{
    files::blame::{self, Blame, BlameRequest, LineRange},
    refs::RefRequest,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct WorkerOutput {
    pub anchor: Anchor,
    pub result: Blame,
}

// Call with the same window's verified revision anchor, server-side blob
// token and optional inclusive bounds. Existing worker process deadline and
// cancellation must enclose this operation.
pub(super) fn inspect(
    library: &Library,
    identity: &str,
    anchor: Anchor,
    token: String,
    range: Option<LineRange>,
) -> Result<WorkerOutput, String> {
    if identity.is_empty() || anchor.identity != identity || token.is_empty() {
        return Err(CHANGED.into());
    }
    let checkout = library.location(anchor.repo)?;
    if checkout.identity != identity {
        return Err(CHANGED.into());
    }
    let scope = ReadRequest {
        repo: anchor.repo,
        scope: anchor.scope.clone(),
        snapshot: Some(anchor.snapshot.clone()),
        offset: anchor.offset,
        mode: "window".into(),
    }
    .checked_scope()?;
    let query = RefRequest {
        path: checkout.path,
        git_dir: checkout.git_dir,
        family: checkout.family,
        instance: checkout.instance,
        head: anchor.head.clone(),
        branch: anchor.branch.clone(),
        scope,
        offset: anchor.offset,
        selection: Some(anchor.selection.clone()),
    };
    let result = blame::inspect(BlameRequest {
        query,
        member_id: checkout.member_id.clone(),
        token,
        range,
    })
    .map_err(|_| UNAVAILABLE)?;
    let after = library.location(anchor.repo)?;
    if after.identity != identity || after.member_id != checkout.member_id {
        return Err(CHANGED.into());
    }
    Ok(WorkerOutput { anchor, result })
}

#[derive(Debug, Serialize)]
pub(super) struct Display {
    selection: String,
    label: String,
    range: Option<LineRange>,
    total_lines: Option<usize>,
    lines: Vec<DisplayLine>,
    notice: Option<String>,
}

#[derive(Debug, Serialize)]
struct DisplayLine {
    line: usize,
    origin_line: usize,
    revision: String,
    origin_label: String,
    author: String,
    authored_at: i64,
    text: String,
}

// Before publishing, the native viewer must also compare the pending ticket
// and generation (same rule as Viewer::publish). This helper binds the exact
// anchor, path and range; neither raw path token is sent to the renderer.
// Origin SHAs are display metadata, never grants to open arbitrary revisions.
pub(super) fn display(
    output: WorkerOutput,
    anchor: &Anchor,
    token: &str,
    requested: Option<LineRange>,
) -> Result<Display, String> {
    let result = output.result;
    if &output.anchor != anchor || result.selection != anchor.selection || result.token != token {
        return Err(INVALID.into());
    }
    match (result.range, result.total_lines) {
        (Some(range), Some(total))
            if range.first > 0
                && range.last >= range.first
                && range.last <= total
                && range
                    == requested.unwrap_or(LineRange {
                        first: 1,
                        last: total,
                    })
                && result.notice.is_none()
                && result.lines.len() == range.last - range.first + 1
                && result.lines.iter().enumerate().all(|(i, line)| {
                    line.line == range.first + i
                        && line.origin_line > 0
                        && line.revision.len() == anchor.selection.len()
                        && line
                            .revision
                            .bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                        && !line.revision.bytes().all(|b| b == b'0')
                }) => {}
        (None, _) if result.lines.is_empty() && result.notice.is_some() => {}
        _ => return Err(INVALID.into()),
    }
    Ok(Display {
        selection: result.selection,
        label: result.label,
        range: result.range,
        total_lines: result.total_lines,
        lines: result
            .lines
            .into_iter()
            .map(|line| DisplayLine {
                line: line.line,
                origin_line: line.origin_line,
                revision: line.revision,
                origin_label: line.origin_label,
                author: line.author,
                authored_at: line.authored_at,
                text: line.text,
            })
            .collect(),
        notice: result.notice,
    })
}
