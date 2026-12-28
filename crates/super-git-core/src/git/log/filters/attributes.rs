use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::{bounded_read, full_id, invalid, Git, Result, FILTER, UNKNOWN};
use crate::git::log::{bounded_output, offline};

fn absent(file: &Path) -> Result<()> {
    match fs::symlink_metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(invalid(FILTER).into()),
        Err(_) => Err(invalid(UNKNOWN).into()),
    }
}

fn external(git: &Git, root: &Path, var: &str) -> Result<()> {
    let data = bounded_read(git, root, &["var", var])?;
    let file = std::str::from_utf8(&data)
        .ok()
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| !s.is_empty() && !s.contains(['\r', '\n', '\0']))
        .ok_or_else(|| invalid(UNKNOWN))?;
    if file != "/dev/null" {
        absent(&root.join(file))?;
    }
    Ok(())
}

fn paths(data: &[u8], tree: bool, names: &mut BTreeSet<String>) -> Result<()> {
    if !data.is_empty() && !data.ends_with(b"\0") {
        return Err(invalid(UNKNOWN).into());
    }
    let text = std::str::from_utf8(data).map_err(|_| invalid(UNKNOWN))?;
    for record in text.split_terminator('\0') {
        let path = if let Some(path) = record.strip_prefix("? ").filter(|_| !tree) {
            path
        } else {
            let entry = if tree {
                record
            } else {
                // Lowercase flags and S can hide working changes. Do not
                // turn an incomplete set of paths into a clean result.
                record
                    .strip_prefix("H ")
                    .or_else(|| record.strip_prefix("M "))
                    .ok_or_else(|| invalid(UNKNOWN))?
            };
            let (meta, path) = entry.split_once('\t').ok_or_else(|| invalid(UNKNOWN))?;
            let mut fields = meta.split(' ');
            match fields.next() {
                Some("160000") => {
                    return Err(invalid("Submodule status requires separate inspection.").into())
                }
                Some("100644" | "100755" | "120000") => {}
                _ => return Err(invalid(UNKNOWN).into()),
            }
            if !tree
                && (!fields.next().is_some_and(full_id)
                    || !matches!(fields.next(), Some("0" | "1" | "2" | "3")))
                || fields.next().is_some()
            {
                return Err(invalid(UNKNOWN).into());
            }
            path
        };
        if path.is_empty()
            || path.starts_with('/')
            || path.split('/').any(|p| matches!(p, "." | ".."))
        {
            return Err(invalid(UNKNOWN).into());
        }
        names.insert(path.to_owned());
    }
    Ok(())
}

fn check(git: &Git, root: &Path, input: &[u8], source: Option<&str>, copy: &Path) -> Result<()> {
    let mut command = offline(git, root);
    command
        .env("GIT_INDEX_FILE", copy)
        .arg("check-attr")
        .args(source)
        .args(["-z", "--stdin", "filter"]);
    let data = bounded_output(command, Some(input.to_vec()), 8 * 1024 * 1024)?;
    // One NUL-framed triple per input, in input order. Forbid even a
    // missing driver: an LFS pointer is not interchangeable with its asset.
    let mut fields = data.split(|b| *b == 0);
    for path in input.split(|b| *b == 0).take_while(|p| !p.is_empty()) {
        if fields.next() != Some(path) || fields.next() != Some(b"filter") {
            return Err(invalid(UNKNOWN).into());
        }
        if fields.next() != Some(b"unspecified") {
            return Err(invalid(FILTER).into());
        }
    }
    if fields.next() != Some(b"") || fields.next().is_some() {
        return Err(invalid(UNKNOWN).into());
    }
    // Git prints the literal driver name "unspecified" exactly like an
    // absent attribute. The all-attributes view omits truly absent keys.
    let mut all = offline(git, root);
    all.env("GIT_INDEX_FILE", copy)
        .arg("check-attr")
        .args(source)
        .args(["-z", "--stdin", "--all"]);
    let explicit = bounded_output(all, Some(input.to_vec()), 8 * 1024 * 1024)?;
    if !explicit.is_empty() {
        let mut records = explicit
            .strip_suffix(&[0])
            .ok_or_else(|| invalid(UNKNOWN))?
            .split(|b| *b == 0);
        while let Some(path) = records.next() {
            let key = records.next().ok_or_else(|| invalid(UNKNOWN))?;
            if path.is_empty() || key.is_empty() || records.next().is_none() {
                return Err(invalid(UNKNOWN).into());
            }
            if key == b"filter" {
                return Err(invalid(FILTER).into());
            }
        }
    }
    Ok(())
}

pub(super) fn verify(git: &Git, root: &Path, head: Option<&str>, copy: &Path) -> Result<Vec<u8>> {
    // Do not let higher-priority, machine-specific rules mask a repository
    // rule that the private Git directory would interpret differently.
    external(git, root, "GIT_ATTR_GLOBAL")?;
    if std::env::var_os("GIT_ATTR_NOSYSTEM").as_deref() != Some("1".as_ref()) {
        external(git, root, "GIT_ATTR_SYSTEM")?;
    }
    let mut files = offline(git, root);
    files.env("GIT_INDEX_FILE", copy).args([
        "ls-files",
        "--stage",
        "--cached",
        "--others",
        "--exclude-standard",
        "-v",
        "-z",
    ]);
    let index = bounded_output(files, None, 8 * 1024 * 1024)?;
    let mut names = BTreeSet::new();
    paths(&index, false, &mut names)?;
    if let Some(id) = head {
        // Include the old side of staged renames and deletions, even if
        // .gitattributes itself was removed from both worktree and index.
        let tree = bounded_read(
            git,
            root,
            &[
                "ls-tree",
                "-r",
                "-z",
                "--format=%(objectmode)%x09%(path)",
                id,
            ],
        )?;
        paths(&tree, true, &mut names)?;
    }
    let mut input = Vec::new();
    for name in names {
        input.extend_from_slice(name.as_bytes());
        input.push(0);
    }
    check(git, root, &input, None, copy)?;
    check(git, root, &input, Some("--cached"), copy)?;
    if let Some(id) = head {
        check(git, root, &input, Some(&format!("--source={id}")), copy)?;
    }
    Ok(index)
}
