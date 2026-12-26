//! Build an independent, local object store for the already approved tips.
//! Neither the receiver nor a remote may consult the checkout's object store.
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::{
    bare, canonical_dir, check_integrity, check_objects, git, hex, open_file, output, pack_files,
    private_directory, wait_for, Check, INVALID, LIMIT, SIZE_LIMIT, TEMP,
};

#[cfg(test)]
mod tests;

pub(super) fn prepare(common: &Path, bases: &[String], directory: &Path) -> Check<()> {
    let parent = directory.parent().ok_or(TEMP)?;
    if !canonical_dir(common)
        || !canonical_dir(parent)
        || directory.starts_with(common)
        || !matches!(fs::symlink_metadata(directory), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        return Err(TEMP);
    }
    if !(1..=4).contains(&bases.len())
        || bases
            .iter()
            .any(|id| !hex(id, 40) || id.bytes().all(|b| b == b'0'))
    {
        return Err(INVALID);
    }
    check_history(common)?;

    // Publish the scratch repository only after all its objects pass Git's
    // checks. A failed attempt leaves no partial baseline for a later use.
    let scratch = private_directory(parent)?;
    let repo = scratch.path();
    bare(repo, "base-0")?;
    pack(common, bases, repo)?;
    let files = pack_files(&repo.join("objects/pack"))?;
    let [data, index] = files.as_slice() else {
        return Err(INVALID);
    };
    let size = |file: &Path| {
        open_file(file)?
            .metadata()
            .map(|m| m.len())
            .map_err(|_| INVALID)
    };
    if size(data)?.saturating_add(size(index)?) > SIZE_LIMIT {
        return Err(LIMIT);
    }
    for (i, id) in bases.iter().enumerate() {
        if output(git(repo).args(["cat-file", "-t", id]))? != "commit\n" {
            return Err(INVALID);
        }
        let path = repo.join(format!("refs/heads/base-{i}"));
        writeln!(File::create_new(path).map_err(|_| TEMP)?, "{id}").map_err(|_| TEMP)?;
    }
    check_integrity(repo, true)?;
    fs::rename(repo, directory).map_err(|_| TEMP)?;
    Ok(())
}

fn check_history(common: &Path) -> Check<()> {
    // The client preflight already checks settings and links. A shortened
    // or substituted ancestry must not turn into an apparently complete base.
    for name in ["info/grafts", "shallow", "refs/replace", "commondir"] {
        if !matches!(fs::symlink_metadata(common.join(name)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(INVALID);
        }
    }
    check_objects(&common.join("objects"), None)?;
    let settings = output(git(common).args([
        "config",
        "--local",
        "--no-includes",
        "-z",
        "--name-only",
        "--list",
    ]))?;
    if settings.split_terminator('\0').any(|key| {
        key.starts_with("extensions.")
            || key.ends_with(".promisor")
            || key.ends_with(".partialclonefilter")
    }) || !output(git(common).args([
        "for-each-ref",
        "--count=1",
        "--format=present",
        "refs/replace",
    ]))?
    .is_empty()
    {
        return Err(INVALID);
    }
    Ok(())
}

fn pack(common: &Path, bases: &[String], repo: &Path) -> Check<()> {
    // The entire input fits in one small pipe write (four full SHA-1 IDs).
    // No ref, path, exclusion or revision expression comes from the client.
    let (input, mut tips) = std::io::pipe().map_err(|_| TEMP)?;
    for id in bases {
        writeln!(tips, "{id}").map_err(|_| TEMP)?;
    }
    drop(tips);

    // A preexisting delta may depend on an unrelated private object.
    // Re-encode only reachable objects and forbid thin packs or bitmap reuse.
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut producer = git(common)
        .env("TMPDIR", repo)
        .env("HOME", repo)
        .env("GIT_INDEX_FILE", repo.join("unused-index"))
        .env("GIT_ATTR_NOSYSTEM", "1")
        .args([
            "-c",
            "core.commitGraph=false",
            "-c",
            "core.attributesFile=/dev/null",
            "pack-objects",
            "--stdout",
            "--revs",
            "--quiet",
            "--missing=error",
            "--no-thin",
            "--no-include-tag",
            "--no-reuse-delta",
            "--no-reuse-object",
            "--no-use-bitmap-index",
            "--no-write-bitmap-index",
            // Uncompressed, non-delta storage keeps even highly compressible
            // histories inside the streaming size limit and bounds CPU work.
            "--threads=1",
            "--window=0",
            "--compression=0",
        ])
        .stdin(input)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| INVALID)?;
    let indexed = git(repo)
        .args([
            "-c",
            "pack.writeReverseIndex=false",
            "-c",
            "core.deltaBaseCacheLimit=32m",
            "index-pack",
            "--stdin",
            "--strict",
            "--threads=1",
            "--no-rev-index",
            &format!("--max-input-size={SIZE_LIMIT}"),
        ])
        .stdin(producer.stdout.take().expect("piped pack"))
        .spawn();
    let Ok(consumer) = indexed else {
        let _ = wait_for(producer, Instant::now());
        return Err(INVALID);
    };
    // Reap both children even when a malformed object or timeout ends one.
    let sent = wait_for(producer, deadline);
    let received = wait_for(consumer, deadline);
    sent?;
    received
}
