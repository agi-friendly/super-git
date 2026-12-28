//! Conservative Git line-change trace, NOT full selected-range ancestry.
//! No rename following or merge history is inferred. This is deliberately
//! separate from Blame attribution. Only a local example grant can reach
//! it through the desktop revision reader.
use super::*;

const MAX_ANCESTORS: usize = 200;
const MAX_HISTORICAL_BLOB: u64 = 16 * 1024 * 1024;
const MAX_HISTORICAL_META: u64 = 4 * 1024 * 1024;
const MAX_DECLARED_OBJECT_BYTES: u64 = 512 * 1024 * 1024;
const INVALID_TRACE: &str = "Cannot verify the selected-range Git trace.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceRequest {
    pub query: RefRequest,
    pub member_id: String,
    pub token: String,
    pub range: LineRange,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Edge {
    pub revision: String,
    pub parent: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Boundary {
    RootCommit,
    PathIntroduction,
    TypeChange,
    GitStoppedEarlier,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Trace {
    pub selection: String,
    pub token: String,
    pub label: String,
    pub range: LineRange,
    // Private worker evidence. Bind even a one-line trace to the complete
    // text the user saw, including CRLF and a possible final LF.
    pub total_lines: usize,
    pub text_sha256: Option<[u8; 32]>,
    pub changes: Vec<Edge>,
    pub boundary: Option<Boundary>,
    pub notice: String,
    pub available: bool,
}

pub fn inspect(input: TraceRequest) -> Result<Trace> {
    let selection = input
        .query
        .selection
        .clone()
        .filter(|id| full_id(id))
        .ok_or_else(|| invalid(INVALID_TRACE))?;
    if input.query.offset >= 200_000
        || input
            .query
            .scope
            .snapshot
            .as_ref()
            .is_none_or(String::is_empty)
        || input.query.git_dir != input.query.path.join(".git")
        || input.range.first == 0
        || input.range.last < input.range.first
    {
        return Err(invalid(INVALID_TRACE).into());
    }
    let path = decode(&input.token)?;
    if path.is_empty() {
        return Err(invalid(INVALID_TRACE).into());
    }
    let request = Request {
        query: input.query,
        member_id: input.member_id,
        token: input.token.clone(),
        action: Action::Blob,
        revision: None,
        parent: None,
    };
    let shallow = verify_row(&request, &selection)?;
    let objects = request.query.git_dir.join("objects");
    let stamp = guard_objects(&objects)?;
    let mut result = Trace {
        selection: selection.clone(),
        token: input.token,
        label: display(&path),
        range: input.range,
        total_lines: 0,
        text_sha256: None,
        changes: Vec::new(),
        boundary: None,
        notice: String::new(),
        available: false,
    };
    let entry = lookup(&request.query.path, &selection, &path)?;
    if entry.kind != "blob" || shallow {
        result.notice =
            "Range trace requires a regular committed file and complete history.".into();
    } else {
        let mut preview = Files::default();
        blob(&request.query.path, &entry, &mut preview)?;
        if let Some(text) = preview.text {
            let count = text.split_terminator('\n').count();
            if input.range.last > count || count > MAX_LINES {
                return Err(invalid(
                    "Choose an inclusive range in a committed file of at most 2,000 lines.",
                )
                .into());
            }
            result.total_lines = count;
            result.text_sha256 = Some(Sha256::digest(text.as_bytes()).into());
            if guard_objects(&objects)? != stamp {
                return Err(invalid(OBJECTS).into());
            }
            let bare = Bare::new(&objects, selection.len())?;
            let deadline = Instant::now() + DEADLINE;
            // Conservative whole-store declared-size preflight. Prevent asking
            // line-log to inflate known oversized historical objects. This is
            // not a hard process memory limit; corrupt pack data or concurrent
            // namespace changes still require the outer safety contract.
            let mut git = bare.command();
            git.args([
                "cat-file",
                "--batch-all-objects",
                "--batch-check=%(objectname) %(objecttype) %(objectsize)",
            ]);
            let info = bounded_command_until(git, deadline)?;
            object_sizes(&info, selection.len())?;
            // One positive revision only. Inspect the complete bounded parent
            // chain first. Do not pretend -L can represent every merge edge.
            let mut git = bare.command();
            git.args(["rev-list", "--parents", "--max-count=201", &selection]);
            let raw = bounded_command_until(git, deadline)?;
            match linear_chain(&raw, &selection)? {
                None => {
                    result.notice = if raw.iter().filter(|&&byte| byte == b'\n').count() > MAX_ANCESTORS {
                        "Range trace unavailable. The selected revision has more than 200 commits in its history."
                    } else {
                        "Range trace unavailable. A merge makes this history non-linear. No parent was chosen."
                    }.into();
                }
                Some(chain) => {
                    // Confirm a regular file at each exact ancestor path
                    // until first absence or type change. No historic link
                    // target or previous path is used as the selected file.
                    let (end, boundary) =
                        path_boundary(&bare, &chain, &path, &entry.oid, deadline)?;
                    let mut line_arg = std::ffi::OsString::from(format!(
                        "{},{}:",
                        input.range.first, input.range.last
                    ));
                    line_arg.push(argument(&path)?.as_os_str());
                    let mut git = bare.command();
                    git.args([
                        "log",
                        "--no-patch",
                        "--no-renames",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--no-notes",
                        "--no-show-signature",
                        "--diff-algorithm=myers",
                        "--format=%H %P",
                        "-L",
                    ])
                    .arg(line_arg)
                    .arg(&selection);
                    if let Some(edge) = chain.get(end) {
                        git.arg(format!("^{}", edge.revision));
                    }
                    let raw = bounded_command_until(git, deadline)?;
                    result.changes = trace_rows(&raw, &chain[..end])?;
                    result.boundary = Some(if result.changes.last() == chain.get(end - 1) {
                        boundary
                    } else {
                        Boundary::GitStoppedEarlier
                    });
                    result.available = true;
                    result.notice = "Git compares the selected lines at this path only. Rename/copy ancestry is not followed. Repeated lines can make matching ambiguous.".into();
                }
            }
        } else {
            result.notice = preview.notice.unwrap_or_else(|| "No text preview.".into());
        }
    }
    if guard_objects(&objects)? != stamp {
        return Err(invalid(OBJECTS).into());
    }
    verify_row(&request, &selection)?;
    Ok(result)
}

fn path_boundary(
    bare: &Bare,
    chain: &[Edge],
    path: &[u8],
    selected_oid: &str,
    deadline: Instant,
) -> Result<(usize, Boundary)> {
    for (i, edge) in chain.iter().enumerate() {
        let mut git = bare.command();
        git.args(["ls-tree", "-z", "--full-tree", &edge.revision, "--"])
            .arg(argument(path)?);
        let raw = bounded_command_until(git, deadline)?;
        if raw.is_empty() {
            if i == 0 {
                return Err(invalid(INVALID_TRACE).into());
            }
            return Ok((i, Boundary::PathIntroduction));
        }
        let row = raw
            .strip_suffix(&[0])
            .ok_or_else(|| invalid(INVALID_TRACE))?;
        let (header, name) = tree_record(row)?;
        if name != path {
            return Err(invalid(INVALID_TRACE).into());
        }
        let item = entry(header, name, name, edge.revision.len())?;
        if item.kind != "blob" {
            if i == 0 {
                return Err(invalid(INVALID_TRACE).into());
            }
            return Ok((i, Boundary::TypeChange));
        }
        if i == 0 && item.oid != selected_oid {
            return Err(invalid(INVALID_TRACE).into());
        }
    }
    Ok((chain.len(), Boundary::RootCommit))
}

fn object_sizes(raw: &[u8], width: usize) -> Result<()> {
    let text = std::str::from_utf8(raw).map_err(|_| invalid(INVALID_TRACE))?;
    if text.is_empty() || !text.ends_with('\n') {
        return Err(invalid(INVALID_TRACE).into());
    }
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for line in text.lines() {
        let fields: Vec<_> = line.split(' ').collect();
        if fields.len() != 3
            || fields[0].len() != width
            || !full_id(fields[0])
            || !seen.insert(fields[0])
        {
            return Err(invalid(INVALID_TRACE).into());
        }
        let limit = match fields[1] {
            "blob" => MAX_HISTORICAL_BLOB,
            "tree" | "commit" | "tag" => MAX_HISTORICAL_META,
            _ => return Err(invalid(INVALID_TRACE).into()),
        };
        let size = fields[2]
            .parse::<u64>()
            .map_err(|_| invalid(INVALID_TRACE))?;
        total = total
            .checked_add(size)
            .ok_or_else(|| invalid(INVALID_TRACE))?;
        if size > limit || total > MAX_DECLARED_OBJECT_BYTES {
            return Err(invalid("Range trace cannot inspect oversized historical objects.").into());
        }
    }
    Ok(())
}

// Parse exact full IDs only. Empty parents allowed solely at terminal root.
// Reject merges as unsupported rather than selecting a convenient parent.
fn parse_rows(raw: &[u8], width: usize) -> Result<Vec<(String, Vec<String>)>> {
    let text = std::str::from_utf8(raw).map_err(|_| invalid(INVALID_TRACE))?;
    if text.is_empty() || !text.ends_with('\n') {
        return Err(invalid(INVALID_TRACE).into());
    }
    let valid = |id: &str| id.len() == width && full_id(id) && !id.bytes().all(|b| b == b'0');
    text.lines()
        .map(|line| {
            let parts: Vec<_> = line.trim_end_matches(' ').split(' ').collect();
            if parts.is_empty() || parts.len() > 64 || !parts.iter().all(|id| valid(id)) {
                return Err(invalid(INVALID_TRACE).into());
            }
            Ok((
                parts[0].to_owned(),
                parts[1..].iter().map(|id| (*id).to_owned()).collect(),
            ))
        })
        .collect()
}

fn linear_chain(raw: &[u8], selected: &str) -> Result<Option<Vec<Edge>>> {
    let rows = parse_rows(raw, selected.len())?;
    if rows.first().map(|r| r.0.as_str()) != Some(selected) {
        return Err(invalid(INVALID_TRACE).into());
    }
    if rows.len() > MAX_ANCESTORS || rows.iter().any(|(_, parents)| parents.len() > 1) {
        return Ok(None);
    }
    let mut seen = HashSet::new();
    let mut chain = Vec::with_capacity(rows.len());
    for (index, (id, parents)) in rows.iter().enumerate() {
        if !seen.insert(id) || parents.first() != rows.get(index + 1).map(|r| &r.0) {
            return Err(invalid(INVALID_TRACE).into());
        }
        chain.push(Edge {
            revision: id.clone(),
            parent: parents.first().cloned(),
        });
    }
    Ok(Some(chain))
}

fn trace_rows(raw: &[u8], chain: &[Edge]) -> Result<Vec<Edge>> {
    let first = chain.first().ok_or_else(|| invalid(INVALID_TRACE))?;
    let rows = parse_rows(raw, first.revision.len())?;
    let mut next = 0;
    let mut result = Vec::new();
    for (revision, parents) in rows {
        let index = chain
            .iter()
            .skip(next)
            .position(|edge| edge.revision == revision)
            .map(|i| i + next)
            .ok_or_else(|| invalid(INVALID_TRACE))?;
        let edge = &chain[index];
        if parents.len() > 1 || parents.first() != edge.parent.as_ref() {
            return Err(invalid(INVALID_TRACE).into());
        }
        result.push(edge.clone());
        next = index + 1;
    }
    Ok(result)
}

#[cfg(all(test, unix))]
mod tests;
