//! One bounded trailer on the existing private response pipe. The command
//! protocol, stderr policy and deadline are unchanged for ordinary reads.
use super::{Operation, Source, FAILED};
use std::env;
use std::io::{self, Write};
use std::path::{Component, Path};
use super_git_core::git::command::metrics::{Cost, Kind, Recording};

pub(super) const SWITCH: &str = "SG_CHECK_WORKER_COST";
const TRAILER: usize = 4096;
const KINDS: usize = 32;

fn check_root(path: &Path) -> bool {
    super::practice_boundary(path)
        && !path.components().any(|part| part == Component::ParentDir)
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|v| v.to_str())
            .is_some_and(|s| s == "practice-check" || s.starts_with("practice-check-"))
}

// Only the standard hidden Manager broker can request these measurements.
// A path is never a new grant: the normal operation still checks its source.
pub(super) fn example(source: &Source, operation: &Operation) -> bool {
    match (source, operation) {
        (
            Source::Member {
                boundary: Some(root),
                ..
            },
            _,
        ) => check_root(root),
        (
            Source::Folder(_),
            Operation::Family {
                boundary: Some(root),
            },
        ) => check_root(root),
        (Source::Folder(root), Operation::Scan { .. } | Operation::Verify { .. }) => {
            check_root(root)
        }
        #[cfg(windows)]
        (Source::Folder(root), Operation::Find { .. }) => check_root(root),
        _ => false,
    }
}

pub(super) fn begin(workspace: bool) -> Result<Option<Recording>, String> {
    let Some(value) = env::var_os(SWITCH) else {
        return Ok(None);
    };
    if value != "1"
        || workspace
        || crate::ISOLATED_LAB
        || crate::SELECTION_TRIAL
        || crate::BRANCH_TRIAL
    {
        return Err(FAILED.into());
    }
    // Only this dedicated single-threaded worker sees the switch. Never
    // propagate even the diagnostic mode into Git.
    env::remove_var(SWITCH);
    Recording::begin().map(Some).ok_or_else(|| FAILED.into())
}

pub(super) fn finish(recording: Recording) -> Result<(), String> {
    let costs = recording.finish().ok_or(FAILED)?;
    let encoded = serde_json::to_vec(&costs.into_iter().collect::<Vec<_>>()).map_err(|_| FAILED)?;
    if encoded.len() > TRAILER {
        return Err(FAILED.into());
    }
    let mut pipe = io::stdout().lock();
    pipe.write_all(b"\n")
        .and_then(|_| pipe.write_all(&encoded))
        .and_then(|_| pipe.flush())
        .map_err(|_| FAILED.into())
}

fn decode(bytes: &[u8]) -> Result<Vec<(Kind, Cost)>, String> {
    if bytes.len() > TRAILER {
        return Err(FAILED.into());
    }
    let rows: Vec<(Kind, Cost)> = serde_json::from_slice(bytes).map_err(|_| FAILED)?;
    if rows.is_empty()
        || rows.len() > KINDS
        || !rows.windows(2).all(|w| w[0].0 < w[1].0)
        || rows
            .iter()
            .any(|(_, v)| v.count == 0 || v.max_us > v.self_us || v.self_us > 120_000_000)
    {
        return Err(FAILED.into());
    }
    Ok(rows)
}

// The optional suffix gets its own bounded space. It may neither consume
// the ordinary reply budget nor increase the permitted JSON payload.
pub(super) fn pipe_limit() -> usize {
    if crate::timing::active() {
        super::OUTPUT + 1 + TRAILER
    } else {
        super::OUTPUT
    }
}

fn split(data: &[u8]) -> Result<(&[u8], &[u8]), String> {
    // Compact JSON escapes any newline in a string. Parse only typed
    // counters and never echo even a malformed frame or any result data.
    let split = data.iter().position(|b| *b == b'\n').ok_or(FAILED)?;
    if split > super::OUTPUT || data.len() - split - 1 > TRAILER {
        return Err(super::LIMIT.into());
    }
    Ok((&data[..split], &data[split + 1..]))
}

pub(super) fn response<'a>(data: &'a [u8], span: &crate::timing::Span) -> Result<&'a [u8], String> {
    if !crate::timing::active() {
        return Ok(data);
    }
    let (body, measurements) = split(data)?;
    let rows = decode(measurements)?;
    for (kind, cost) in rows {
        span.child(kind, cost);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_dictionary_is_closed_and_bounded() {
        let labels: Vec<String> =
            serde_json::from_str(include_str!("../../worker_metrics.json")).unwrap();
        assert_eq!(labels.len(), KINDS);
        let mut full = Vec::new();
        for name in labels {
            let kind = serde_json::from_value::<Kind>(serde_json::Value::String(name)).unwrap();
            full.push((
                kind,
                Cost {
                    count: u16::MAX,
                    self_us: 120_000_000,
                    max_us: 120_000_000,
                },
            ));
        }
        assert_eq!(
            decode(&serde_json::to_vec(&full).unwrap()).unwrap().len(),
            KINDS
        );
        full[0].0 = full[1].0;
        assert!(decode(&serde_json::to_vec(&full).unwrap()).is_err());
        for value in [
            r#"[]"#,
            r#"[["private",{"count":1,"self_us":4,"max_us":3}]]"#,
            r#"[["log",{"count":1,"self_us":3,"max_us":4}]]"#,
            r#"[["log",{"count":1,"self_us":4,"max_us":3,"path":"private"}]]"#,
        ] {
            assert!(decode(value.as_bytes()).is_err());
        }
        assert!(decode(&vec![b' '; TRAILER + 1]).is_err());
    }
    #[test]
    fn a_diagnostic_suffix_cannot_give_or_take_payload_bytes() {
        let limit = super::super::OUTPUT;
        assert_eq!(pipe_limit(), limit);
        let mut full = vec![b'x'; limit + 1 + TRAILER];
        full[limit] = b'\n';
        let (body, tail) = split(&full).unwrap();
        assert_eq!((body.len(), tail.len()), (limit, TRAILER));
        full[limit - 1] = b'\n';
        assert!(split(&full).is_err());
        full[limit - 1] = b'x';
        full[limit] = b'x';
        full[limit + 1] = b'\n';
        assert!(split(&full).is_err());
        assert!(split(b"{}").is_err());
    }

    #[test]
    fn manual_practice_and_ungranted_folders_cannot_request_observations() {
        let path = std::env::temp_dir().join("organizer/v1");
        let scan = Operation::Scan {
            prior: None,
            expected: None,
        };
        assert!(example(
            &Source::Folder(path.join("practice-check/repos")),
            &scan
        ));
        assert!(!example(
            &Source::Folder(path.join("practice-v1/repos")),
            &scan
        ));
        assert!(!example(
            &Source::Folder(path.join("practice-check/repos")),
            &Operation::Catalog
        ));
        assert!(!example(&Source::Folder(path.join("local/repos")), &scan));
    }
}
