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

#[cfg(test)]
mod native_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path, process::Command};
    fn git(path: &Path, args: &[&str]) -> String {
        let result = Command::new("git")
            .current_dir(path)
            .args([
                "-c",
                "user.name=Native Blame Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_TEMPLATE_DIR", "")
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }
    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, String, String) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        git(&root, &["init", "-q", "-b", "main", "--template="]);
        fs::write(root.join("guide.txt"), "first\nsecond\nthird\n").unwrap();
        git(&root, &["add", "guide.txt"]);
        git(&root, &["commit", "-qm", "first"]);
        let old = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join("guide.txt"), "first\nchanged\nthird\n").unwrap();
        git(&root, &["add", "guide.txt"]);
        git(&root, &["commit", "-qm", "second"]);
        let head = git(&root, &["rev-parse", "HEAD"]);
        fs::write(root.join("guide.txt"), "uncommitted\n").unwrap();
        (temp, root, old, head)
    }
    fn fingerprint(path: &Path) -> [u8; 32] {
        fn visit(path: &Path, hash: &mut Sha256) {
            let mut items = fs::read_dir(path)
                .unwrap()
                .map(|x| x.unwrap().path())
                .collect::<Vec<_>>();
            items.sort();
            for item in items {
                hash.update(item.as_os_str().as_encoded_bytes());
                if item.is_dir() {
                    visit(&item, hash)
                } else {
                    hash.update(fs::read(item).unwrap());
                }
            }
        }
        let mut hash = Sha256::new();
        visit(path, &mut hash);
        hash.finalize().into()
    }
    fn anchor(library: &Library, revision: &str) -> Anchor {
        let page = library
            .read(ReadRequest {
                repo: 0,
                scope: "HEAD".into(),
                snapshot: None,
                offset: 0,
                mode: "page".into(),
            })
            .unwrap();
        assert!(page.commits.iter().any(|row| row.sha == revision));
        Anchor {
            repo: 0,
            identity: page.identity,
            scope: page.scope,
            snapshot: page.snapshot,
            offset: 0,
            selection: revision.into(),
            branch: page.branch,
            head: page.head,
        }
    }
    #[test]
    fn actual_native_old_snapshot_range_and_private_tokens() {
        let (_temp, root, old, head) = fixture();
        let library = Library::folder(&root).unwrap();
        let anchor = anchor(&library, &old);
        assert_eq!(anchor.head.as_deref(), Some(head.as_str()));
        let before = fingerprint(&root);
        let token = "67756964652e747874"; // guide.txt
        let range = Some(LineRange { first: 2, last: 3 });
        let result = inspect(
            &library,
            &anchor.identity,
            anchor.clone(),
            token.into(),
            range,
        )
        .unwrap();
        assert_eq!(result.result.lines[0].text, "second");
        assert_eq!(result.result.lines[0].revision, old);
        let serialized =
            serde_json::to_value(display(result, &anchor, token, range).unwrap()).unwrap();
        assert_eq!(serialized["lines"][0]["line"], 2);
        assert_eq!(serialized["lines"][1]["text"], "third");
        assert!(!serialized.to_string().contains(token));
        assert!(!serialized.to_string().contains(&anchor.identity));
        assert!(!serialized.to_string().contains(root.to_str().unwrap()));
        assert_eq!(before, fingerprint(&root));
        assert!(inspect(
            &library,
            &anchor.identity,
            anchor.clone(),
            token.into(),
            Some(LineRange { first: 0, last: 1 })
        )
        .is_err());
    }
    #[test]
    fn actual_native_stale_anchor_scope_range_and_replacement_denials() {
        let (_temp, root, old, _head) = fixture();
        let library = Library::folder(&root).unwrap();
        let anchor = anchor(&library, &old);
        let token = "67756964652e747874";
        let range = Some(LineRange { first: 1, last: 2 });
        let result = inspect(
            &library,
            &anchor.identity,
            anchor.clone(),
            token.into(),
            range,
        )
        .unwrap();
        assert!(display(
            result.clone(),
            &anchor,
            token,
            Some(LineRange { first: 2, last: 3 })
        )
        .is_err());
        assert!(display(result.clone(), &anchor, "626164", range).is_err());
        let mut bad = anchor.clone();
        bad.snapshot = "a".repeat(64);
        assert!(display(result, &bad, token, range).is_err());
        assert!(inspect(&library, &anchor.identity, bad, token.into(), range).is_err());
        let mut bad = anchor.clone();
        bad.scope = "HEAD~1".into();
        assert!(inspect(&library, &anchor.identity, bad, token.into(), range).is_err());
        let mut bad = anchor.clone();
        bad.selection = "a".repeat(40);
        assert!(inspect(&library, &anchor.identity, bad, token.into(), range).is_err());
        assert!(inspect(
            &library,
            "other window",
            anchor.clone(),
            token.into(),
            range
        )
        .is_err());
        assert!(inspect(
            &library,
            &anchor.identity,
            anchor.clone(),
            "2e2e2f6f7574".into(),
            range
        )
        .is_err());
        fs::write(
            root.join(".git/config"),
            "[core]\n repositoryformatversion=0\n bare=false\n[include]\n path=missing\n",
        )
        .unwrap();
        assert!(inspect(
            &library,
            &anchor.identity,
            anchor.clone(),
            token.into(),
            range
        )
        .is_err());
    }
}
