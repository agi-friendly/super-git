//! Ask one Git process for all three paths of a single checkout observation.
use std::io;
use std::path::{Path, PathBuf};

use super::invalid;
use crate::git::command::{os_path_from_bytes, Git, GitBytesOutput};
use crate::Result;

const INVALID: &str = "Cannot verify the checkout paths reported by Git.";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Coordinates {
    pub top: PathBuf,
    pub common: PathBuf,
    pub git_dir: PathBuf,
}

/// Keep unbound discovery, exceptional layouts and valid Unix newline
/// names on the original three calls. Never fall back after a bad frame.
pub(super) fn eligible(folder: &Path, request: &super::LogRequest, root: Option<&Path>) -> bool {
    let (Some(expected), Some(admin), Some(family)) =
        (root, request.git_dir.as_deref(), request.family.as_deref())
    else {
        return false;
    };
    if expected.as_os_str() != folder.as_os_str()
        || request.path.as_os_str() != folder.as_os_str()
        || !admin.is_absolute()
        || [folder, admin].iter().any(|p| {
            p.as_os_str()
                .as_encoded_bytes()
                .iter()
                .any(|b| matches!(b, b'\r' | b'\n'))
        })
    {
        return false;
    }
    let common = if admin.as_os_str() == folder.join(".git").as_os_str() {
        admin
    } else if let Some(slots) = admin.parent().filter(|p| p.ends_with(".git/worktrees")) {
        let Some(common) = slots.parent() else {
            return false;
        };
        common
    } else {
        return false;
    };
    super::repository_id(common) == family
}

pub(super) fn read(git: &Git, folder: &Path) -> Result<Coordinates> {
    // Keep GitCommandFailed for missing-checkout diagnostics. Never retry
    // without the offline requirement, even on older Git installations.
    let reply = git.run_bytes_in(
        folder,
        [
            "--no-lazy-fetch",
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
            "--absolute-git-dir",
        ],
    )?;
    Ok(decode(&reply)?)
}

fn decode(reply: &GitBytesOutput) -> io::Result<Coordinates> {
    // These rev-parse options have no NUL-delimited mode. Require exactly
    // three LF-terminated absolute paths. Never guess which path owned an
    // embedded newline or open an admin directory while decoding the frame.
    if !reply.stderr.is_empty() || reply.stdout.contains(&0) || reply.stdout.contains(&b'\r') {
        return Err(invalid(INVALID));
    }
    let mut fields = reply
        .stdout
        .strip_suffix(b"\n")
        .ok_or_else(|| invalid(INVALID))?
        .split(|byte| *byte == b'\n');
    let mut field = || {
        let bytes = fields.next().ok_or_else(|| invalid(INVALID))?;
        // Unix paths retain arbitrary bytes. Never let a replacement
        // character choose another directory on a UTF-8 Git port.
        #[cfg(not(unix))]
        std::str::from_utf8(bytes).map_err(|_| invalid(INVALID))?;
        let path = os_path_from_bytes(bytes);
        if !path.is_absolute() {
            return Err(invalid(INVALID));
        }
        Ok(path)
    };
    let paths = Coordinates {
        top: field()?,
        common: field()?,
        git_dir: field()?,
    };
    if fields.next().is_some() {
        return Err(invalid(INVALID));
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::git::command::trace;
    use crate::git::log::{canonical_git_dir, checkout, LogPage, LogRequest};

    #[test]
    fn only_three_complete_absolute_fields_without_warnings_are_accepted() {
        let root = if cfg!(windows) { "C:/root" } else { "/root" };
        let mut output = GitBytesOutput {
            stdout: format!("{root}\n{root}/.git\n{root}/.git\n").into_bytes(),
            stderr: String::new(),
        };
        assert_eq!(decode(&output).unwrap().top, Path::new(root));
        output.stderr.push_str("warning");
        assert!(decode(&output).is_err());
        output.stderr.clear();
        for malformed in [
            String::new(),
            format!("{root}\n{root}\n"),
            format!("{root}\n{root}\n{root}"),
            format!("{root}\n{root}\n{root}\n\n"),
            format!("{root}\n{root}\n{root}\n{root}\n"),
            format!("{root}\n\n{root}\n"),
            format!("{root}\0other\n{root}\n{root}\n"),
            format!("{root}\r\n{root}\n{root}\n"),
            format!("relative\n{root}\n{root}\n"),
            format!("{root}\n.git\n{root}\n"),
            format!("{root}\n{root}\nadmin\n"),
        ] {
            output.stdout = malformed.into_bytes();
            assert!(decode(&output).is_err());
        }
    }

    fn setup(folder: &Path, args: &[&str]) {
        Git::default()
            .run_write_in(
                folder,
                [
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                ]
                .into_iter()
                .chain(args.iter().copied()),
            )
            .unwrap();
    }

    // Keep the three previous invocations as an independent fixture oracle.
    fn legacy(git: &Git, folder: &Path) -> Coordinates {
        let query = |dir: &Path, args: &[&str]| {
            canonical_git_dir(git.run_path_in(dir, args).unwrap()).unwrap()
        };
        let top = query(folder, &["--no-lazy-fetch", "rev-parse", "--show-toplevel"]);
        let common = query(
            &top,
            &[
                "--no-lazy-fetch",
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
            ],
        );
        let git_dir = query(
            &top,
            &["--no-lazy-fetch", "rev-parse", "--absolute-git-dir"],
        );
        Coordinates {
            top,
            common,
            git_dir,
        }
    }

    fn request(folder: &Path) -> LogRequest {
        LogRequest {
            path: folder.to_owned(),
            family: None,
            git_dir: None,
            cursor: None,
            selection: None,
            metadata_only: true,
            include_changes: false,
        }
    }

    fn compare(folder: &Path, combined: bool) -> LogPage {
        let git = Git::default();
        let expected = legacy(&git, folder);
        let (ordinary, unbound_calls) =
            trace::capture(|| checkout(&git, &request(folder), Some(&expected.top)));
        let (ordinary, old_common) = ordinary.unwrap();
        assert_eq!(old_common, expected.common);
        assert_eq!(unbound_calls.len(), 4);
        let mut bound = request(&ordinary.path);
        bound.family = Some(ordinary.family.clone());
        bound.git_dir = Some(ordinary.git_dir.clone());
        let (result, calls) = trace::capture(|| checkout(&git, &bound, Some(&ordinary.path)));
        let (page, common) = result.unwrap();
        assert_eq!(page.path, expected.top);
        assert_eq!(common, expected.common);
        assert_eq!(page.git_dir, expected.git_dir);
        assert_eq!(
            serde_json::to_value(&page).unwrap(),
            serde_json::to_value(&ordinary).unwrap()
        );
        let calls = serde_json::to_value(calls).unwrap();
        let names: Vec<_> = calls
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["command"].as_str().unwrap())
            .collect();
        if combined {
            assert_eq!(names, ["git rev-parse", "git worktree list"]);
        } else {
            assert_eq!(
                names,
                [
                    "git rev-parse",
                    "git rev-parse",
                    "git rev-parse",
                    "git worktree list"
                ]
            );
        }
        page
    }

    #[test]
    fn main_linked_and_replaced_coordinates_match_separate_queries() {
        let temp = tempfile::Builder::new()
            .prefix("coordinates-")
            .tempdir()
            .unwrap();
        let root = temp.path().join("main tree");
        let linked = temp.path().join("별빛 tree");
        fs::create_dir(&root).unwrap();
        setup(&root, &["init", "-q", "-b", "main"]);
        assert!(compare(&root, true).head.is_none());
        setup(&root, &["commit", "--allow-empty", "-qm", "first"]);
        setup(
            &root,
            &["worktree", "add", "-qb", "side", linked.to_str().unwrap()],
        );
        let side = compare(&linked, true);
        assert_eq!(side.branch.as_deref(), Some("side"));
        setup(&root, &["switch", "-q", "--detach"]);
        let main = compare(&root, true);
        assert!(main.branch.is_none());
        assert_eq!(main.head, side.head);
        assert_eq!(main.family, side.family);
        assert_ne!(main.git_dir, side.git_dir);

        // Neither the expected root nor the saved admin may fall through to
        // another member, even when both worktrees have the same commit.
        let git = Git::default();
        let (result, calls) =
            trace::capture(|| checkout(&git, &request(&linked), Some(&main.path)));
        assert!(result.is_err());
        assert_eq!(calls.len(), 1);
        let mut stale = request(&side.path);
        stale.family = Some(main.family);
        stale.git_dir = Some(side.git_dir.with_file_name("another-slot"));
        let (result, calls) = trace::capture(|| checkout(&git, &stale, Some(&side.path)));
        assert!(result.is_err());
        assert_eq!(calls.len(), 1);

        let original = temp.path().join("retained");
        fs::rename(&linked, &original).unwrap();
        fs::create_dir(&linked).unwrap();
        fs::copy(original.join(".git"), linked.join(".git")).unwrap();
        let replaced = compare(&linked, true);
        assert_eq!(side.head, replaced.head);
        assert_eq!(side.git_dir, replaced.git_dir);
        assert_ne!(side.member_id, replaced.member_id);
    }

    #[cfg(unix)]
    #[test]
    fn unix_bytes_and_trailing_spaces_do_not_pass_through_a_display_name() {
        use std::os::unix::ffi::OsStrExt;

        let output = GitBytesOutput {
            stdout: b"/root-\xff \n/root-\xff /.git\n/root-\xff /.git \n".to_vec(),
            stderr: String::new(),
        };
        let paths = decode(&output).unwrap();
        assert_eq!(paths.top.as_os_str().as_bytes(), b"/root-\xff ");
        assert_eq!(paths.common.as_os_str().as_bytes(), b"/root-\xff /.git");
        assert_eq!(paths.git_dir.as_os_str().as_bytes(), b"/root-\xff /.git ");
    }

    #[cfg(windows)]
    #[test]
    fn invalid_windows_encoding_cannot_alias_a_real_name() {
        assert!(decode(&GitBytesOutput {
            stdout: b"C:/root\nC:/admin\nC:/admin-\xff\n".to_vec(),
            stderr: String::new(),
        })
        .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn descendant_and_valid_unix_newline_folders_keep_the_prior_protocol() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("root folder");
        let child = folder.join("nested");
        fs::create_dir_all(&child).unwrap();
        setup(&folder, &["init", "-q", "-b", "main"]);
        assert_eq!(
            compare(&child, true).member_id,
            compare(&folder, true).member_id
        );
        for name in ["one\ntwo", "one\rtwo"] {
            let ambiguous = temp.path().join(name);
            fs::create_dir(&ambiguous).unwrap();
            setup(&ambiguous, &["init", "-q", "-b", "main"]);
            assert_eq!(
                legacy(&Git::default(), &ambiguous).top,
                fs::canonicalize(&ambiguous).unwrap()
            );
            assert!(compare(&ambiguous, false).head.is_none());
            assert!(read(&Git::default(), &ambiguous).is_err());
        }
    }

    #[test]
    fn unbound_or_unsupported_coordinates_never_opt_in() {
        let path = std::env::temp_dir().join("approved");
        let admin = path.join(".git");
        let mut data = request(&path);
        let exact = Some(path.as_path());
        assert!(!eligible(&path, &data, exact));
        data.git_dir = Some(admin.clone());
        data.family = Some(super::super::repository_id(&admin));
        assert!(eligible(&path, &data, exact));
        assert!(!eligible(&path, &data, None));
        assert!(!eligible(&path, &data, Some(&path.join("sub"))));
        data.family = Some("unrelated".into());
        assert!(!eligible(&path, &data, exact));
        data.family = Some(super::super::repository_id(&admin));
        data.git_dir = Some(admin.join("worktrees").join("side"));
        assert!(eligible(&path, &data, exact));
        data.git_dir = Some(admin.join("worktrees").join("multi\nline"));
        assert!(!eligible(&path, &data, exact));
        data.git_dir = Some(admin.join("other"));
        assert!(!eligible(&path, &data, exact));
    }

    #[test]
    fn command_failure_stays_distinct_from_malformed_output() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join(".git"), b"gitdir: missing\n").unwrap();
        assert!(matches!(
            read(&Git::default(), temp.path()),
            Err(crate::SuperGitError::GitCommandFailed { .. })
        ));
    }
}
