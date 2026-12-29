use super::{
    blame, range_trace, Action, Anchor, Body, Details, Entry, LineRange, Mode, Output, Plan,
    Preview, Request, INVALID,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Default)]
pub struct Viewer {
    ticket: String,
    #[cfg(target_os = "macos")]
    details_row: Option<(String, usize)>,
    #[cfg(target_os = "macos")]
    pub(super) details_paths: Option<super::statistics::FirstParent>,
    anchor: Option<Anchor>,
    directory: String,
    children: Vec<Child>,
    blob: Option<Blob>,
    comparisons: Option<Comparisons>,
}

struct Child {
    token: String,
    kind: String,
}

struct Blob {
    trace_available: bool,
    token: String,
    label: String,
    lines: usize,
    text: String,
}

impl Blob {
    fn allows(&self, range: LineRange) -> bool {
        range.first > 0 && range.last >= range.first && range.last <= self.lines
    }

    fn trace(
        &self,
        result: range_trace::Trace,
        anchor: &Anchor,
        action: &Action,
    ) -> Result<View, String> {
        let Action::Trace { token, range } = action else {
            return Err(INVALID.into());
        };
        if !self.trace_available
            || token != &self.token
            || result.token != self.token
            || result.label != self.label
            || result.selection != anchor.selection
            || result.range != *range
            || result.total_lines != self.lines
            || result.text_sha256 != Some(Sha256::digest(self.text.as_bytes()).into())
            || result.notice.is_empty()
            || result.available != result.boundary.is_some()
            || result.available == result.changes.is_empty()
            || result.changes.len() > 200
        {
            return Err(INVALID.into());
        }
        // The reader established ancestry. Reject a malformed worker reply
        // and never install its object IDs as Files comparison grants.
        let valid = |id: &str| {
            id.len() == anchor.selection.len()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && !id.bytes().all(|b| b == b'0')
        };
        let mut seen = std::collections::HashSet::new();
        for (i, edge) in result.changes.iter().enumerate() {
            let root = result.boundary == Some(range_trace::Boundary::RootCommit)
                && i + 1 == result.changes.len();
            if !valid(&edge.revision)
                || !seen.insert(&edge.revision)
                || root != edge.parent.is_none()
                || edge
                    .parent
                    .as_ref()
                    .is_some_and(|id| !valid(id) || seen.contains(id))
            {
                return Err(INVALID.into());
            }
        }
        Ok(View::Trace {
            label: result.label,
            range: result.range,
            total_lines: result.total_lines,
            changes: result.changes,
            boundary: result.boundary,
            notice: result.notice,
        })
    }
}

struct Comparisons {
    token: String,
    edges: Vec<(String, Option<String>)>,
}

#[derive(Serialize)]
pub struct Reply {
    ticket: String,
    repo: usize,
    source: String,
    scope: String,
    selection: String,
    #[serde(flatten)]
    view: View,
}

// No host path, identity or Git path token is needed for navigation.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum View {
    Blame {
        blame: blame::Display,
    },
    Trace {
        label: String,
        range: LineRange,
        total_lines: usize,
        changes: Vec<range_trace::Edge>,
        boundary: Option<range_trace::Boundary>,
        notice: String,
    },
    Details {
        details: Details,
    },
    Files {
        action: &'static str,
        entries: Vec<Entry>,
        #[serde(flatten)]
        preview: Preview,
    },
}

impl Viewer {
    #[cfg(target_os = "macos")]
    pub fn revoke_details(&mut self) {
        self.details_row = None;
        self.details_paths = None;
    }

    // Only a live Details reply can refer back to the page that opened it.
    // A Files, HEAD, or path-history ticket carries no export authority.
    #[cfg(target_os = "macos")]
    pub fn details_row(&self, ticket: &str) -> Result<(String, usize), String> {
        if self.ticket != ticket || ticket.is_empty() {
            return Err(INVALID.into());
        }
        self.details_row.clone().ok_or_else(|| INVALID.into())
    }

    pub fn plan(&self, request: &Request, opening: Option<Anchor>) -> Result<Plan, String> {
        let previous = self.ticket.clone();
        if let Request::Open { ticket, row, mode } = request {
            // The host already resolved this page ticket and row against
            // this window's Navigation. A viewer ticket cannot open a log.
            let anchor = opening.ok_or(INVALID)?;
            if ticket.is_empty() || *row >= 100 {
                return Err(INVALID.into());
            }
            let action = match mode {
                Mode::Details => Action::Details,
                Mode::Files => Action::Tree(String::new()),
                Mode::Head if anchor.head.is_some() => Action::Head,
                Mode::Head => return Err("The viewed checkout has no HEAD commit.".into()),
            };
            return Ok(Plan {
                anchor,
                action,
                previous,
                #[cfg(target_os = "macos")]
                details_row: matches!(mode, Mode::Details).then(|| (ticket.clone(), *row)),
            });
        }
        if opening.is_some() {
            return Err(INVALID.into());
        }
        let anchor = self.anchor.clone().ok_or(INVALID)?;
        let action = match request {
            Request::Browse { ticket, index } if ticket == &self.ticket => {
                let node = self.children.get(*index).ok_or(INVALID)?;
                if node.kind == "tree" {
                    Action::Tree(node.token.clone())
                } else {
                    Action::Blob(node.token.clone())
                }
            }
            Request::Ancestor { ticket, depth } if ticket == &self.ticket => {
                Action::Tree(ancestor(&self.directory, *depth)?.into())
            }
            Request::History { ticket, index } if ticket == &self.ticket => {
                let token = match index {
                    Some(i) => &self.children.get(*i).ok_or(INVALID)?.token,
                    None => &self.directory,
                };
                Action::History(token.clone())
            }
            Request::Blame { ticket, range } if ticket == &self.ticket => {
                let blob = self.blob.as_ref().ok_or(INVALID)?;
                if range.is_some_and(|r| !blob.allows(r)) {
                    return Err(INVALID.into());
                }
                Action::Blame {
                    token: blob.token.clone(),
                    range: *range,
                }
            }
            Request::Trace { ticket, range } if ticket == &self.ticket => {
                let blob = self.blob.as_ref().ok_or(INVALID)?;
                if !blob.trace_available || !blob.allows(*range) || blob.lines > 2000 {
                    return Err(INVALID.into());
                }
                Action::Trace {
                    token: blob.token.clone(),
                    range: *range,
                }
            }
            Request::Compare { ticket, index } if ticket == &self.ticket => {
                let comparisons = self.comparisons.as_ref().ok_or(INVALID)?;
                let (revision, parent) = comparisons.edges.get(*index).ok_or(INVALID)?;
                Action::Diff {
                    token: comparisons.token.clone(),
                    revision: revision.clone(),
                    parent: parent.clone(),
                }
            }
            _ => return Err(INVALID.into()),
        };
        Ok(Plan {
            anchor,
            action,
            previous,
            #[cfg(target_os = "macos")]
            details_row: None,
        })
    }

    pub fn publish(&mut self, plan: Plan, output: Output) -> Result<Reply, String> {
        // A single path at one SHA can yield multiple valid responses (a
        // blob or a patch against either parent). Match the exact request.
        if plan.previous != self.ticket
            || output.snapshot.is_empty()
            || plan.anchor != output.anchor
            || plan.action != output.action
        {
            return Err(INVALID.into());
        }
        let mut anchor = plan.anchor;
        if matches!(plan.action, Action::Head) {
            anchor.scope = "HEAD".into();
            anchor.offset = 0;
            anchor.selection = anchor.head.clone().ok_or(INVALID)?;
            anchor.snapshot = output.snapshot;
        } else if anchor.snapshot != output.snapshot {
            return Err(INVALID.into());
        }

        let view = match output.body {
            // The lower panel never produces a navigable Details ticket.
            Body::Paths(_) => return Err(INVALID.into()),
            Body::Trace(result) => {
                self.blob
                    .as_ref()
                    .ok_or(INVALID)?
                    .trace(*result, &anchor, &plan.action)?
            }
            Body::Blame(result) => {
                let Action::Blame { token, range } = &plan.action else {
                    return Err(INVALID.into());
                };
                let blob = self.blob.as_ref().ok_or(INVALID)?;
                if &blob.token != token
                    || blob.label != result.result.label
                    || result
                        .result
                        .total_lines
                        .is_some_and(|count| count != blob.lines)
                {
                    return Err(INVALID.into());
                }
                if let Some(returned) = result.result.range {
                    let skip = returned.first.checked_sub(1).ok_or(INVALID)?;
                    if !blob
                        .text
                        .split_terminator('\n')
                        .skip(skip)
                        .take(result.result.lines.len())
                        .eq(result.result.lines.iter().map(|line| line.text.as_str()))
                    {
                        return Err(INVALID.into());
                    }
                }
                // An origin revision is display data. Only this same blob
                // remains eligible for another range after ticket rotation.
                let blame = blame::display(*result, &anchor, token, *range)?;
                View::Blame { blame }
            }
            Body::Details(details) => {
                // The log grants object inspection only. A work receipt has
                // a separate source of authority and is never implied here.
                if !matches!(plan.action, Action::Details)
                    || details.verified
                    || details.sha != anchor.selection
                {
                    return Err(INVALID.into());
                }
                *self = Self::default();
                #[cfg(target_os = "macos")]
                {
                    self.details_paths =
                        Some(super::statistics::FirstParent::from_details(&details));
                }
                View::Details { details }
            }
            Body::Files(files) => {
                if files.selection != anchor.selection || files.token != plan.action.token() {
                    return Err(INVALID.into());
                }
                let mut entries = Vec::new();
                let action = match plan.action {
                    Action::Tree(_) | Action::Head => {
                        self.blob = None;
                        self.directory = files.token;
                        self.anchor = Some(anchor.clone());
                        self.comparisons = None;
                        self.children = files
                            .entries
                            .into_iter()
                            .map(|node| {
                                let kind = node.display.kind.clone();
                                entries.push(node.display);
                                Child {
                                    token: node.token,
                                    kind,
                                }
                            })
                            .collect();
                        "tree"
                    }
                    Action::History(_) => {
                        self.blob = None;
                        self.comparisons = Some(Comparisons {
                            token: files.token,
                            edges: files
                                .preview
                                .history
                                .iter()
                                .map(|row| (row.revision.clone(), row.parent.clone()))
                                .collect(),
                        });
                        "history"
                    }
                    Action::Blob(token) => {
                        self.comparisons = None;
                        // A symlink preview may also be UTF-8. Require the
                        // regular blob kind from the verified tree itself.
                        self.blob = files
                            .preview
                            .text
                            .as_deref()
                            .filter(|_| {
                                files.preview.blame_available
                                    && files.preview.notice.is_none()
                                    && !files.preview.partial
                            })
                            .filter(|_| {
                                self.children
                                    .iter()
                                    .any(|c| c.token == token && c.kind == "blob")
                            })
                            .map(|text| Blob {
                                trace_available: files.preview.trace_available,
                                token,
                                label: files.preview.label.clone(),
                                text: text.into(),
                                lines: text.split_terminator('\n').count(),
                            });
                        "blob"
                    }
                    Action::Diff { .. } => "diff",
                    Action::Details
                    | Action::Paths
                    | Action::Blame { .. }
                    | Action::Trace { .. } => return Err(INVALID.into()),
                };
                View::Files {
                    action,
                    entries,
                    preview: files.preview,
                }
            }
        };
        #[cfg(target_os = "macos")]
        {
            self.details_row = plan.details_row;
        }
        self.ticket = uuid::Uuid::new_v4().to_string();
        Ok(Reply {
            ticket: self.ticket.clone(),
            repo: anchor.repo,
            source: output.source,
            scope: anchor.scope,
            selection: anchor.selection,
            view,
        })
    }
}

// Slash is one encoded Git byte (2f). A substring search on a hex token
// could mistake the low and high nibbles of adjacent bytes for a slash.
fn ancestor(token: &str, depth: usize) -> Result<&str, String> {
    if token.is_empty() {
        return Err(INVALID.into());
    }
    if depth == 0 {
        return Ok("");
    }
    token
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, byte)| *byte == b"2f")
        .nth(depth - 1)
        .and_then(|(index, _)| token.get(..index * 2))
        .ok_or_else(|| INVALID.into())
}
