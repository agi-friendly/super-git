//! Compare a small set of exact working versions against one private index.
//! No patch, filename or object ID from this response authorizes a write.
use super::{invalid, Request, Result};

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkingEdit {
    pub path: String,
    pub mode: String,
    pub index_blob: String,
    pub working_blob: String,
    pub patch: String,
    pub staged_patch: Option<String>,
}

pub fn inspect_working_set(requests: Vec<Request>, index: &[u8; 32]) -> Result<Vec<WorkingEdit>> {
    #[cfg(unix)]
    {
        local::inspect(&requests, index)
    }
    #[cfg(not(unix))]
    {
        let _ = (requests, index);
        Err(invalid("Working version review is unavailable on this platform.").into())
    }
}

#[cfg(unix)]
mod local {
    use super::super::{
        changes, complete_text, full_id, tracked, Git, Side, INPUT_LIMIT, PATCH_LIMIT, STALE,
    };
    use super::{invalid, Request, Result, WorkingEdit};
    use rustix::fs::{open, openat, Mode, OFlags};
    use sha2::{Digest, Sha256};
    use std::collections::HashSet;
    use std::fs::{File, Metadata};
    use std::io::{self, Read};
    use std::os::unix::fs::MetadataExt;
    use std::path::{Component, Path};

    const SELECT: &str = "Choose 1–8 different tracked text modifications on one current branch.";
    const CHANGED: &str = "Working bytes, file mode or staged content cannot be verified.";
    const INPUT: &str = "Working files exceed 8 MiB in total.";
    const PATCH: &str = "The selected patches exceed 2 MiB in total.";

    fn valid_id(id: &str, width: usize) -> bool {
        id.len() == width
            && full_id(id)
            && !id.bytes().any(|b| b.is_ascii_uppercase())
            && id.bytes().any(|b| b != b'0')
    }

    fn selection(requests: &[Request]) -> io::Result<&Request> {
        if !(1..=8).contains(&requests.len()) {
            return Err(invalid(SELECT));
        }
        let first = &requests[0];
        if first.head.as_deref().is_none_or(|s| !valid_id(s, s.len()))
            || first.branch.as_deref().is_none_or(str::is_empty)
            || first.family.is_empty()
            || first.instance.is_empty()
            || first.member_id.is_empty()
        {
            return Err(invalid(SELECT));
        }
        let mut seen = HashSet::new();
        for req in requests {
            let row = &req.change;
            if req.path.as_os_str() != first.path.as_os_str()
                || req.git_dir.as_os_str() != first.git_dir.as_os_str()
                || req.family != first.family
                || req.instance != first.instance
                || req.member_id != first.member_id
                || req.head != first.head
                || req.branch != first.branch
                || req.side != Side::Unstaged
                || row.worktree != 'M'
                || !matches!(row.index, ' ' | 'M')
                || row.original.is_some()
                || row.conflict
                || row.path.len() > 4096
                || row.path.chars().any(char::is_control)
                || row.path.contains(['"', '\\'])
                || row
                    .path
                    .split('/')
                    .any(|p| matches!(p, "" | "." | "..") || p.eq_ignore_ascii_case(".git"))
                || !seen.insert(&row.path)
            {
                return Err(invalid(SELECT));
            }
        }
        Ok(first)
    }

    // Resolve the exact path relative to held directories without opening
    // redirects. The private worker also checks its checkout grant.
    const FLAGS: OFlags = OFlags::RDONLY
        .union(OFlags::CLOEXEC)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK);

    fn local(file: &File) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        if rustix::fs::fstatfs(file)?.f_flags & 0x1000 == 0 {
            return Err(invalid(CHANGED));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = file;
        Ok(())
    }

    fn exact(file: &File, path: &Path) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        if rustix::fs::getpath(file)?.to_bytes() != path.as_os_str().as_encoded_bytes() {
            return Err(invalid(CHANGED));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (file, path);
        Ok(())
    }

    fn directory(path: &Path) -> io::Result<File> {
        if !path.is_absolute()
            || path
                .components()
                .collect::<std::path::PathBuf>()
                .as_os_str()
                != path.as_os_str()
        {
            return Err(invalid(CHANGED));
        }
        let flags = FLAGS | OFlags::DIRECTORY;
        let mut dir = File::from(open("/", flags, Mode::empty())?);
        for part in path.components().skip(1) {
            let Component::Normal(name) = part else {
                return Err(invalid(CHANGED));
            };
            dir = File::from(openat(&dir, name, flags, Mode::empty())?);
            local(&dir)?;
        }
        exact(&dir, path)?;
        Ok(dir)
    }

    struct FileVersion {
        // Keep the original inode alive until all postflight reads finish.
        _held: File,
        metadata: Metadata,
        bytes: Vec<u8>,
    }

    fn unchanged(a: &Metadata, b: &Metadata) -> bool {
        a.dev() == b.dev()
            && a.ino() == b.ino()
            && a.mode() == b.mode()
            && a.nlink() == b.nlink()
            && a.len() == b.len()
            && a.mtime() == b.mtime()
            && a.mtime_nsec() == b.mtime_nsec()
            && a.ctime() == b.ctime()
            && a.ctime_nsec() == b.ctime_nsec()
    }

    fn capture(root: &Path, path: &str, remaining: u64) -> io::Result<FileVersion> {
        let mut parent = directory(root)?;
        let device = parent.metadata()?.dev();
        let mut parts = path.split('/').peekable();
        while let Some(name) = parts.next() {
            let flags = if parts.peek().is_some() {
                FLAGS | OFlags::DIRECTORY
            } else {
                FLAGS
            };
            let file = File::from(openat(&parent, name, flags, Mode::empty())?);
            local(&file)?;
            let metadata = file.metadata()?;
            if metadata.dev() != device {
                return Err(invalid(CHANGED));
            }
            if parts.peek().is_some() {
                parent = file;
                continue;
            }
            exact(&file, &root.join(path))?;
            if !metadata.is_file() || metadata.nlink() != 1 {
                return Err(invalid(CHANGED));
            }
            if metadata.len() > remaining {
                return Err(invalid(INPUT));
            }
            let mut bytes = Vec::new();
            (&file).take(metadata.len() + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != metadata.len()
                || !unchanged(&metadata, &file.metadata()?)
                || bytes.contains(&0)
                || std::str::from_utf8(&bytes).is_err()
            {
                return Err(invalid(CHANGED));
            }
            return Ok(FileVersion {
                _held: file,
                metadata,
                bytes,
            });
        }
        Err(invalid(CHANGED))
    }

    fn blob(bytes: &[u8], width: usize) -> io::Result<String> {
        let header = format!("blob {}\0", bytes.len());
        match width {
            40 => {
                let mut hash = sha1_smol::Sha1::new();
                hash.update(header.as_bytes());
                hash.update(bytes);
                Ok(hash.digest().to_string())
            }
            64 => Ok(format!(
                "{:x}",
                Sha256::new()
                    .chain_update(header.as_bytes())
                    .chain_update(bytes)
                    .finalize()
            )),
            _ => Err(invalid(CHANGED)),
        }
    }

    fn header<'a>(patch: &'a str, path: &str, mode: &str) -> io::Result<(&'a str, &'a str)> {
        let mut lines = patch.split('\n');
        let diff = format!("diff --git a/{path} b/{path}");
        if !complete_text(patch) || lines.next() != Some(diff.as_str()) {
            return Err(invalid(CHANGED));
        }
        let ids = lines
            .next()
            .and_then(|l| l.strip_prefix("index "))
            .and_then(|l| l.strip_suffix(&format!(" {mode}")))
            .and_then(|l| l.split_once(".."))
            .ok_or_else(|| invalid(CHANGED))?;
        for prefix in ["--- a/", "+++ b/"] {
            let actual = lines
                .next()
                .and_then(|l| l.strip_prefix(prefix))
                .ok_or_else(|| invalid(CHANGED))?;
            if actual != path && !(path.contains(' ') && actual.strip_suffix('\t') == Some(path)) {
                return Err(invalid(CHANGED));
            }
        }
        Ok(ids)
    }

    fn evidence(
        request: &Request,
        bytes: &[u8],
        mode: &str,
        working: (String, Option<String>),
        staged: Option<(String, Option<String>)>,
    ) -> io::Result<WorkingEdit> {
        let path = &request.change.path;
        let width = request.head.as_ref().ok_or_else(|| invalid(STALE))?.len();
        let (patch, base) = working;
        let index_blob = base.ok_or_else(|| invalid(CHANGED))?;
        let working_blob = blob(bytes, width)?;
        // A clean conversion can change bytes even when Git reports M. Require
        // the exact raw file content to match Git's computed destination.
        if !valid_id(&index_blob, width)
            || index_blob == working_blob
            || header(&patch, path, mode)? != (index_blob.as_str(), working_blob.as_str())
            || staged.is_some() != (request.change.index == 'M')
        {
            return Err(invalid(CHANGED));
        }
        let staged_patch = if let Some((patch, staged_id)) = staged {
            let (head, entry) = header(&patch, path, mode)?;
            if staged_id.as_ref() != Some(&index_blob)
                || entry != index_blob
                || !valid_id(head, width)
                || head == entry
            {
                return Err(invalid(CHANGED));
            }
            if head == working_blob {
                return Err(invalid(
                    "The working version would remove the staged change.",
                ));
            }
            Some(patch)
        } else {
            None
        };
        Ok(WorkingEdit {
            path: path.clone(),
            mode: mode.into(),
            index_blob,
            working_blob,
            patch,
            staged_patch,
        })
    }

    fn verify_rows(requests: &[Request], status: &[u8]) -> io::Result<()> {
        let rows = changes::parse(status)?;
        for request in requests {
            let path = &request.change.path;
            let mut matching = rows
                .iter()
                .filter(|r| &r.path == path || r.original.as_ref() == Some(path));
            if matching.next() != Some(&request.change) || matching.next().is_some() {
                return Err(invalid(STALE));
            }
        }
        Ok(())
    }

    pub(super) fn inspect(requests: &[Request], index: &[u8; 32]) -> Result<Vec<WorkingEdit>> {
        let first = selection(requests)?;
        let checkout = directory(&first.path)?;
        if directory(&first.git_dir)?.metadata()?.dev() != checkout.metadata()?.dev() {
            return Err(invalid(CHANGED).into());
        }
        let git = Git::default();
        let page = first.target(&git)?;
        let view = changes::verified_view(&page, true)?;
        if !view.matches_index(index) {
            return Err(invalid(STALE).into());
        }
        let status = changes::status_in(&git, &page, &view)?;
        verify_rows(requests, &status)?;
        let mut remaining = INPUT_LIMIT;
        let mut versions = Vec::with_capacity(requests.len());
        for request in requests {
            let observed = capture(&page.path, &request.change.path, remaining)?;
            remaining -= observed.metadata.len();
            versions.push(observed);
        }
        let mut patches = 2 * PATCH_LIMIT;
        let mut output = Vec::with_capacity(requests.len());
        for (request, version) in requests.iter().zip(&versions) {
            let working = tracked(&git, request, &view)?;
            let staged = if request.change.index == 'M' {
                let selected = Request {
                    side: Side::Staged,
                    ..request.clone()
                };
                Some(tracked(&git, &selected, &view)?)
            } else {
                None
            };
            let mode = if version.metadata.mode() & 0o100 != 0 {
                "100755"
            } else {
                "100644"
            };
            let edit = evidence(request, &version.bytes, mode, working, staged)?;
            for patch in std::iter::once(&edit.patch).chain(&edit.staged_patch) {
                patches = patches
                    .checked_sub(patch.len() as u64)
                    .ok_or_else(|| invalid(PATCH))?;
            }
            output.push(edit);
        }
        if changes::status_in(&git, &page, &view)? != status {
            return Err(invalid(STALE).into());
        }
        view.recheck()?;
        first.target(&git)?;
        for (request, version) in requests.iter().zip(&versions) {
            let current = capture(&page.path, &request.change.path, version.metadata.len())?;
            if !unchanged(&version.metadata, &current.metadata) || current.bytes != version.bytes {
                return Err(invalid(CHANGED).into());
            }
        }
        Ok(output)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::git::log::FileChange;
        use std::fs;
        use std::os::unix::fs::symlink;

        fn example(name: &str) -> Request {
            Request {
                path: "/checkout".into(),
                git_dir: "/checkout/.git".into(),
                family: "family".into(),
                instance: "instance".into(),
                member_id: "member".into(),
                head: Some("1".repeat(40)),
                branch: Some("main".into()),
                side: Side::Unstaged,
                change: FileChange {
                    path: name.into(),
                    original: None,
                    index: ' ',
                    worktree: 'M',
                    conflict: false,
                },
            }
        }

        #[test]
        fn only_one_checkout_and_distinct_unstaged_edits_are_eligible() {
            let mut batch: Vec<_> = (0..8).map(|n| example(&format!("folder/{n}"))).collect();
            batch[0].change.index = 'M';
            assert!(selection(&batch).is_ok());
            assert!(selection(&[]).is_err());
            batch.push(example("another"));
            assert!(selection(&batch).is_err());
            for bad in [
                "",
                "/absolute",
                "a//b",
                "./x",
                "a/../x",
                "a/.GiT/HEAD",
                "a/",
                "a\nb",
                "a\tb",
                "a\\b",
                "a\"b",
            ] {
                assert!(selection(&[example(bad)]).is_err());
            }
            for alter in [
                |r: &mut Request| r.change.path = "a".into(),
                |r: &mut Request| r.path = "/other".into(),
                |r: &mut Request| r.git_dir = "/checkout/.git/.".into(),
                |r: &mut Request| r.family.clear(),
                |r: &mut Request| r.member_id.clear(),
                |r: &mut Request| r.instance.clear(),
                |r: &mut Request| r.branch = None,
                |r: &mut Request| r.head = None,
                |r: &mut Request| r.head = Some("2".repeat(40)),
                |r: &mut Request| r.side = Side::Staged,
                |r: &mut Request| r.change.index = 'A',
                |r: &mut Request| r.change.worktree = 'D',
                |r: &mut Request| r.change.original = Some("source".into()),
                |r: &mut Request| r.change.conflict = true,
            ] {
                let mut later = example("b");
                alter(&mut later);
                assert!(selection(&[example("a"), later]).is_err());
            }
            let mut single = example("x");
            single.head = Some("0".repeat(40));
            assert!(selection(&[single]).is_err());
        }

        #[test]
        fn every_row_matches_once_and_cannot_also_be_a_rename_source() {
            let mut pair = [example("a"), example("b")];
            pair[0].change.index = 'M';
            verify_rows(&pair, b" M b\0MM a\0?? unselected\0").unwrap();
            for status in [
                b" M b\0".as_slice(),
                b" M b\0 M a\0",
                b" M b\0MM a\0MM a\0",
                b" M b\0MM a\0R  other\0b\0",
                b" M b\0MM a",
            ] {
                assert!(verify_rows(&pair, status).is_err());
            }
        }

        fn patch(from: &str, to: &str, mode: &str) -> String {
            format!("diff --git a/한글 file b/한글 file\nindex {from}..{to} {mode}\n--- a/한글 file\t\n+++ b/한글 file\t\n@@ -1 +1 @@\n-old\n+hello\n")
        }

        #[test]
        fn both_object_formats_bind_the_working_bytes_mode_and_exact_staged_version() {
            assert_eq!(
                blob(b"hello\n", 40).unwrap(),
                "ce013625030ba8dba906f756967f9e9ca394464a"
            );
            assert_eq!(
                blob(b"", 64).unwrap(),
                format!("{:x}", Sha256::digest(b"blob 0\0"))
            );
            for (width, mode) in [(40, "100644"), (64, "100755")] {
                let mut req = example("한글 file");
                req.head = Some("1".repeat(width));
                let head = "a".repeat(width);
                let index = "b".repeat(width);
                let bytes = b"hello\n";
                let dest = blob(bytes, width).unwrap();
                let working = || (patch(&index, &dest, mode), Some(index.clone()));
                let staged = || (patch(&head, &index, mode), Some(index.clone()));
                let edit = evidence(&req, bytes, mode, working(), None).unwrap();
                assert_eq!(edit.index_blob, index);
                assert_eq!(edit.working_blob, dest);
                assert!(edit.staged_patch.is_none());
                assert!(evidence(&req, b"hello\r\n", mode, working(), None).is_err());
                assert!(evidence(&req, b"HELLO\n", mode, working(), None).is_err());
                assert!(evidence(&req, bytes, "120000", working(), None).is_err());
                let bad = working().0.replace("+++ b/한글", "+++ b/other");
                assert!(evidence(&req, bytes, mode, (bad, Some(index.clone())), None).is_err());
                req.change.index = 'M';
                let edit = evidence(&req, bytes, mode, working(), Some(staged())).unwrap();
                assert_eq!(edit.staged_patch, Some(staged().0));
                assert!(evidence(&req, bytes, mode, working(), None).is_err());
                let wrong = (staged().0, Some(head.clone()));
                assert!(evidence(&req, bytes, mode, working(), Some(wrong)).is_err());
                let unstaging = (patch(&dest, &index, mode), Some(index.clone()));
                assert!(evidence(&req, bytes, mode, working(), Some(unstaging)).is_err());
            }
        }

        #[test]
        fn a_same_size_replacement_is_not_the_same_file() {
            let d = tempfile::tempdir().unwrap();
            let root = d.path().canonicalize().unwrap();
            let file = root.join("file");
            fs::write(&file, b"hello").unwrap();
            let initial = capture(&root, "file", 5).unwrap();
            assert!(capture(&root, "file", 4).is_err());
            fs::rename(&file, root.join("previous")).unwrap();
            fs::write(&file, b"hello").unwrap();
            let replaced = capture(&root, "file", 5).unwrap();
            assert_eq!(initial.bytes, replaced.bytes);
            assert!(!unchanged(&initial.metadata, &replaced.metadata));
            fs::write(&file, b"bin\0").unwrap();
            assert!(capture(&root, "file", 5).is_err());
            fs::write(&file, b"\xffnot").unwrap();
            assert!(capture(&root, "file", 5).is_err());
            fs::write(&file, b"text").unwrap();
            symlink(&file, root.join("link")).unwrap();
            assert!(capture(&root, "link", 5).is_err());
            symlink(&root, root.join("parent")).unwrap();
            assert!(capture(&root, "parent/file", 5).is_err());
            fs::hard_link(&file, root.join("alias")).unwrap();
            assert!(capture(&root, "file", 5).is_err());
        }
    }
}
