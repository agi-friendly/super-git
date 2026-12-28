//! Compare three verified snapshots of regular 100644 practice files.
//! The input has no stat cache, conversion rules or rename-similarity policy.
use std::collections::{BTreeMap, BTreeSet};

use super_git_core::git::log::FileChange;

pub(crate) type Files = BTreeMap<String, Vec<u8>>;

pub(crate) struct Change {
    pub file: FileChange,
    pub staged: Option<String>,
    pub unstaged: Option<String>,
}

const TOO_LARGE: &str = "The snapshots exceed the Changes Practice limits.";
const AMBIGUOUS: &str = "Changes Practice requires an unambiguous exact staged rename.";

pub(crate) fn compare(
    head: &Files,
    index: &Files,
    working: &Files,
) -> Result<Vec<Change>, &'static str> {
    let mut paths = BTreeSet::new();
    for snapshot in [head, index, working] {
        for (path, bytes) in snapshot {
            paths.insert(path);
            if paths.len() > 128 || path.len() > 1024 || bytes.len() > 64 * 1024 {
                return Err(TOO_LARGE);
            }
            if path.is_empty() || path.chars().any(char::is_control) {
                return Err("The path cannot be displayed in a patch header.");
            }
        }
    }
    let renames = exact_renames(head, index, working)?;
    let mut changes = Vec::new();
    let mut remaining_cells = 1_000_000;
    let mut remaining_bytes: usize = 1024 * 1024;
    for path in paths {
        if renames.values().any(|old| *old == path) {
            continue;
        }
        let original = renames.get(path).copied();
        let before = head.get(path);
        let staged = index.get(path);
        let disk = working.get(path);
        let (x, y) = if before.is_none() && staged.is_none() {
            ('?', '?')
        } else {
            let x = if original.is_some() {
                'R'
            } else {
                status(before, staged)
            };
            (x, status(staged, disk))
        };
        if (x, y) == (' ', ' ') {
            continue;
        }
        let staged_patch = match original {
            Some(old) => Some(format!(
                "diff --git a/{old} b/{path}\nsimilarity index 100%\nrename from {old}\nrename to {path}\n"
            )),
            None => patch(path, before, staged, &mut remaining_cells)?,
        };
        let working_patch = patch(path, staged, disk, &mut remaining_cells)?;
        for text in [&staged_patch, &working_patch].into_iter().flatten() {
            remaining_bytes = remaining_bytes.checked_sub(text.len()).ok_or(TOO_LARGE)?;
        }
        changes.push(Change {
            file: FileChange {
                path: path.clone(),
                original: original.cloned(),
                index: x,
                worktree: y,
                conflict: false,
            },
            staged: staged_patch,
            unstaged: working_patch,
        });
    }
    Ok(changes)
}

fn status(before: Option<&Vec<u8>>, after: Option<&Vec<u8>>) -> char {
    match (before, after) {
        (Some(_), None) => 'D',
        (None, Some(_)) => 'A',
        (Some(a), Some(b)) if a != b => 'M',
        _ => ' ',
    }
}

fn exact_renames<'a>(
    head: &'a Files,
    index: &'a Files,
    working: &Files,
) -> Result<BTreeMap<&'a String, &'a String>, &'static str> {
    let added: Vec<_> = index
        .iter()
        .filter(|(p, _)| !head.contains_key(*p))
        .collect();
    let mut renames = BTreeMap::new();
    let mut unmatched_deletion = false;
    for (old, bytes) in head.iter().filter(|(p, _)| !index.contains_key(*p)) {
        if working.contains_key(old) {
            // A staged deletion and an untracked replacement require two rows
            // for the same path, which this viewer cannot distinguish.
            return Err("A deleted index path also exists as an untracked file.");
        }
        let mut candidates = added.iter().copied().filter(|(_, b)| *b == bytes);
        if let Some((new, _)) = candidates.next() {
            if candidates.next().is_some() || renames.insert(new, old).is_some() {
                return Err(AMBIGUOUS);
            }
        } else {
            unmatched_deletion = true;
        }
    }
    // Do not guess whether an edited file was moved, or added independently.
    if unmatched_deletion && renames.len() != added.len() {
        return Err(AMBIGUOUS);
    }
    Ok(renames)
}

fn patch(
    path: &str,
    before: Option<&Vec<u8>>,
    after: Option<&Vec<u8>>,
    remaining_cells: &mut usize,
) -> Result<Option<String>, &'static str> {
    if before == after {
        return Ok(None);
    }
    let mut out = format!("diff --git a/{path} b/{path}\n");
    let mut left = format!("a/{path}");
    let mut right = format!("b/{path}");
    if before.is_none() {
        out.push_str("new file mode 100644\n");
        left = "/dev/null".into();
    } else if after.is_none() {
        out.push_str("deleted file mode 100644\n");
        right = "/dev/null".into();
    }
    let a = before.map_or(&[][..], Vec::as_slice);
    let b = after.map_or(&[][..], Vec::as_slice);
    if a.contains(&0) || b.contains(&0) {
        out.push_str(&format!("Binary files {left} and {right} differ\n"));
    } else if let (Ok(a), Ok(b)) = (std::str::from_utf8(a), std::str::from_utf8(b)) {
        if a != b {
            out.push_str(&format!("--- {left}\n+++ {right}\n"));
            append_hunk(&mut out, a, b, remaining_cells)?;
        }
    } else {
        out.push_str("Non-UTF-8 content. Text comparison unavailable.\n");
    }
    Ok(Some(out))
}

// One full-context hunk keeps line endings and unchanged lines visible.
// Bound the longest-common-subsequence table across both sides of all files.
fn append_hunk(out: &mut String, a: &str, b: &str, budget: &mut usize) -> Result<(), &'static str> {
    let old: Vec<_> = a.split_inclusive('\n').collect();
    let new: Vec<_> = b.split_inclusive('\n').collect();
    let (m, n) = (old.len(), new.len());
    if m > 1024 || n > 1024 {
        return Err(TOO_LARGE);
    }
    let width = n + 1;
    let cells = (m + 1) * width;
    *budget = budget.checked_sub(cells).ok_or(TOO_LARGE)?;
    let mut common = vec![0u16; cells];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            let k = i * width + j;
            common[k] = if old[i] == new[j] {
                1 + common[k + width + 1]
            } else {
                common[k + width].max(common[k + 1])
            };
        }
    }
    out.push_str(&format!(
        "@@ -{},{m} +{},{n} @@\n",
        usize::from(m > 0),
        usize::from(n > 0)
    ));
    let (mut i, mut j) = (0, 0);
    while i < m || j < n {
        let k = i * width + j;
        let (prefix, line) = if i < m && j < n && old[i] == new[j] {
            i += 1;
            j += 1;
            (' ', old[i - 1])
        } else if i < m && (j == n || common[k + width] >= common[k + 1]) {
            i += 1;
            ('-', old[i - 1])
        } else {
            j += 1;
            ('+', new[j - 1])
        };
        out.push(prefix);
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(rows: &[(&str, &[u8])]) -> Files {
        rows.iter()
            .map(|(p, b)| (p.to_string(), b.to_vec()))
            .collect()
    }

    #[test]
    fn index_is_the_boundary_even_when_the_same_lines_change_twice() {
        let head = files(&[("mixed", b"A0\nkeep\nB0\n"), ("clean", b"same")]);
        let index = files(&[("mixed", b"A1\nkeep\nB0\n"), ("clean", b"same")]);
        let working = files(&[("mixed", b"A2\nkeep\nB1\n"), ("clean", b"same")]);
        let changes = compare(&head, &index, &working).unwrap();
        assert_eq!(changes.len(), 1);
        let row = &changes[0];
        assert_eq!((row.file.index, row.file.worktree), ('M', 'M'));
        assert!(row
            .staged
            .as_ref()
            .unwrap()
            .ends_with("-A0\n+A1\n keep\n B0\n"));
        assert!(row
            .unstaged
            .as_ref()
            .unwrap()
            .ends_with("-A1\n+A2\n keep\n-B0\n+B1\n"));
    }

    #[test]
    fn rename_uses_the_destination_for_subsequent_working_edits() {
        let head = files(&[("before", b"same")]);
        let index = files(&[("after", b"same")]);
        let working = files(&[("after", b"edit")]);
        let changes = compare(&head, &index, &working).unwrap();
        assert_eq!(changes.len(), 1);
        let row = &changes[0];
        assert_eq!((row.file.index, row.file.worktree), ('R', 'M'));
        assert_eq!(row.file.original.as_deref(), Some("before"));
        assert_eq!(row.file.path, "after");
        assert!(row
            .staged
            .as_ref()
            .unwrap()
            .contains("rename from before\nrename to after"));
        assert!(row
            .unstaged
            .as_ref()
            .unwrap()
            .contains("--- a/after\n+++ b/after"));
    }

    #[test]
    fn refuses_ambiguous_names_and_modified_moves() {
        let one = files(&[("old", b"a")]);
        let two = files(&[("new", b"a"), ("other", b"a")]);
        let different = files(&[("renamed", b"b")]);
        assert!(compare(&one, &two, &two).is_err());
        assert!(compare(&two, &one, &one).is_err());
        assert!(compare(&one, &different, &different).is_err());
        assert!(compare(&one, &Files::new(), &one).is_err());
    }

    #[test]
    fn exact_paths_crlf_missing_newline_and_untracked_text() {
        let index = files(&[("a", b"line\r\nlast")]);
        let working = files(&[
            ("a", b"line\nlast\n"),
            ("notes/한글 문서.txt", "새 문서\n".as_bytes()),
        ]);
        let changes = compare(&index, &index, &working).unwrap();
        let text = changes[0].unstaged.as_ref().unwrap();
        assert!(text.contains("-line\r\n-last\n\\ No newline at end of file\n+line\n+last\n"));
        let new = &changes[1];
        assert_eq!((new.file.index, new.file.worktree), ('?', '?'));
        assert!(new.staged.is_none());
        assert!(new
            .unstaged
            .as_ref()
            .unwrap()
            .ends_with("--- /dev/null\n+++ b/notes/한글 문서.txt\n@@ -0,0 +1,1 @@\n+새 문서\n"));
    }

    #[test]
    fn no_lossy_or_binary_text_is_rendered() {
        let working = files(&[("bin", b"private\0payload"), ("invalid", b"private\xff")]);
        let changes = compare(&Files::new(), &Files::new(), &working).unwrap();
        assert!(changes[0].unstaged.as_ref().unwrap().contains("Binary"));
        assert!(changes[1].unstaged.as_ref().unwrap().contains("Non-UTF-8"));
        assert!(changes
            .iter()
            .all(|row| !row.unstaged.as_ref().unwrap().contains("private")));
    }

    #[test]
    fn empty_add_delete_and_working_deletion_are_distinct() {
        let empty = Files::new();
        let added = files(&[("a", b"")]);
        let add = compare(&empty, &added, &added).unwrap();
        assert_eq!((add[0].file.index, add[0].file.worktree), ('A', ' '));
        assert!(add[0].staged.as_ref().unwrap().contains("new file mode"));
        let delete = compare(&added, &empty, &empty).unwrap();
        assert_eq!((delete[0].file.index, delete[0].file.worktree), ('D', ' '));
        assert!(delete[0]
            .staged
            .as_ref()
            .unwrap()
            .contains("deleted file mode"));
        let working = compare(&added, &added, &empty).unwrap();
        assert_eq!(
            (working[0].file.index, working[0].file.worktree),
            (' ', 'D')
        );
        assert!(working[0].staged.is_none());
    }

    #[test]
    fn expensive_comparisons_fail_as_a_whole() {
        let a = files(&[("a", &b"a\n".repeat(800))]);
        let b = files(&[("a", &b"b\n".repeat(800))]);
        assert!(compare(&a, &b, &b).is_ok());
        assert!(compare(&a, &b, &a).is_err());
        assert!(compare(
            &Files::new(),
            &Files::new(),
            &files(&[("x", &vec![0; 65537])])
        )
        .is_err());
    }
}
