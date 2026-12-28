//! Accept one local clone and exactly the upstream configured for its checkout.
//! Errors leave the helper without exposing Git diagnostics or private paths.
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{Source, SourcePolicy, Target};
use crate::git::command::Git;
use crate::git::log::{read_log, LogRequest};
use crate::git::state::detect_operation;
use crate::model::Operation;

#[cfg(all(test, unix))]
mod tests;

type Check<T> = Result<T, &'static str>;
const LAYOUT: &str = "Fetch needs a standard local clone with private, unlinked Git files.";
const CONFIG: &str = "This checkout has unsupported Git settings. Use a standard local clone.";
const SOURCE: &str =
    "Use a canonical local bare repository or a supported HTTPS URL ending in .git.";
const HTTPS_ONLY: &str = "This review requires a supported HTTPS origin URL ending in .git.";
const REFS: &str = "A branch or tracking reference is indirect, ambiguous or has changed.";
const STALE: &str = "The checkout or upstream changed. Reload the overview and review again.";

pub(super) struct Client {
    pub common: PathBuf,
    pub remote: String,
    pub source: Source,
    pub branch: String,
    pub config_id: String,
}

pub(super) fn valid_branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with("refs/")
        && !name.contains("..")
        && !(matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit()))
        && name.split('/').all(|part| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && !part.ends_with('.')
                && !part.to_ascii_lowercase().ends_with(".lock")
                && !part.eq_ignore_ascii_case("HEAD")
                && !part.ends_with("_HEAD")
                && part != "AUTO_MERGE"
        })
}

fn sha1(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn inspect(target: &Target, policy: SourcePolicy) -> Check<Client> {
    if !valid_branch(&target.branch)
        || !sha1(&target.head)
        || target.upstream_tip.as_deref().is_some_and(|id| !sha1(id))
        || target.instance.is_empty()
    {
        return Err(STALE);
    }
    let branch = target
        .upstream
        .strip_prefix("refs/remotes/origin/")
        .filter(|name| valid_branch(name))
        .ok_or("Only a configured origin tracking branch can be fetched.")?;

    // Check the administrative files before any repository-aware command.
    // No effective config, local include or worktree override is trusted.
    let common = common_dir(target)?;
    check_store(&common)?;
    let config = common.join("config");
    let raw = read_file(&config)?;
    let (source, source_config) = source_from_config(&raw, &target.branch, branch, policy)?;
    check_refs(&common, target)?;

    // Approval depends on identities and tips. Rebuilding two history
    // lists at each guard would stall a multi-checkout fetch, especially
    // while the publication locks are held.
    let current = read_log(LogRequest {
        path: target.path.clone(),
        git_dir: Some(target.git_dir.clone()),
        family: Some(target.family.clone()),
        cursor: None,
        selection: None,
        metadata_only: true,
        include_changes: false,
    })
    .map_err(|_| STALE)?;
    if !matches!(
        detect_operation(&Git::default(), &target.path),
        Ok(Operation::None)
    ) {
        return Err("Finish the in-progress Git operation before fetching.");
    }
    if current.instance != target.instance
        || current.member_id != target.member_id
        || current.branch.as_ref() != Some(&target.branch)
        || current.head.as_ref() != Some(&target.head)
        || read_file(&config)? != raw
    {
        return Err(STALE);
    }
    // The client config binds the exact URL. Never probe an HTTPS source
    // during review. Local senders also have a config whose bytes can drift.
    let mut digest = Sha256::new();
    digest.update(Sha256::digest(&raw));
    if let Source::Local(path) = &source {
        if read_file(&path.join("config"))? != source_config {
            return Err(STALE);
        }
        digest.update(Sha256::digest(&source_config));
    }
    Ok(Client {
        common,
        remote: "origin".into(),
        source,
        branch: branch.into(),
        config_id: format!("{:x}", digest.finalize()),
    })
}

fn canonical_dir(path: &Path) -> bool {
    path.is_absolute()
        && path.is_dir()
        && fs::canonicalize(path).is_ok_and(|actual| actual.as_os_str() == path.as_os_str())
}

fn private_file(metadata: &fs::Metadata) -> bool {
    metadata.is_file() && metadata.nlink() == 1
}

fn read_file(path: &Path) -> Check<Vec<u8>> {
    const LIMIT: u64 = 256 * 1024;
    let before = fs::symlink_metadata(path).map_err(|_| LAYOUT)?;
    if !private_file(&before) || before.len() > LIMIT {
        return Err(LAYOUT);
    }
    let file = fs::File::open(path).map_err(|_| LAYOUT)?;
    let opened = file.metadata().map_err(|_| LAYOUT)?;
    if !private_file(&opened) || opened.dev() != before.dev() || opened.ino() != before.ino() {
        return Err(LAYOUT);
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| LAYOUT)?;
    if bytes.len() as u64 != before.len() || bytes.contains(&0) {
        return Err(LAYOUT);
    }
    Ok(bytes)
}

fn common_dir(target: &Target) -> Check<PathBuf> {
    let admin = &target.git_dir;
    if !canonical_dir(&target.path) || !canonical_dir(admin) {
        return Err(LAYOUT);
    }
    let dot_git = target.path.join(".git");
    if read_file(&admin.join("HEAD"))? != format!("ref: refs/heads/{}\n", target.branch).as_bytes()
    {
        return Err(STALE);
    }
    if dot_git == *admin {
        return Ok(dot_git);
    }
    // Linked worktrees have reciprocal pointers and one shared object store.
    // Checking both ends rules out an arbitrary gitfile or separate git-dir.
    let siblings = admin.parent().ok_or(LAYOUT)?;
    let common = siblings.parent().ok_or(LAYOUT)?;
    if !siblings.ends_with("worktrees")
        || !common.ends_with(".git")
        || read_file(&dot_git)? != format!("gitdir: {}\n", admin.display()).as_bytes()
        || read_file(&admin.join("gitdir"))? != format!("{}\n", dot_git.display()).as_bytes()
        || read_file(&admin.join("commondir"))? != b"../..\n"
    {
        return Err(LAYOUT);
    }
    Ok(common.to_owned())
}

// On a case-insensitive volume Git can successfully read a different ref.
// Check each prefix so an absent topic/x cannot reuse an existing Topic/y.
pub(super) fn check_spelling(actual: &str, expected: &str) -> Check<()> {
    for (found, wanted) in actual.split('/').zip(expected.split('/')) {
        if !found.eq_ignore_ascii_case(wanted) {
            break;
        }
        if found != wanted {
            return Err(REFS);
        }
    }
    Ok(())
}

fn check_refs(common: &Path, target: &Target) -> Check<()> {
    let local = format!("refs/heads/{}", target.branch);
    for name in [&local, &target.upstream] {
        // Check physical names too. An orphaned reflog or empty directory
        // is invisible to for-each-ref and may still redirect publication.
        for base in [common.to_owned(), common.join("logs")] {
            let mut path = base;
            for part in name.split('/') {
                path.push(part);
                match fs::canonicalize(&path) {
                    Ok(real) if real.as_os_str() == path.as_os_str() => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                    _ => return Err(REFS),
                }
            }
        }
    }

    let destination = common.join(&target.upstream);
    if destination.try_exists().map_err(|_| REFS)? {
        let tip = target.upstream_tip.as_deref().ok_or(REFS)?;
        if read_file(&destination)? != format!("{tip}\n").as_bytes() {
            return Err(REFS);
        }
    }
    let git = Git::default();
    let refs = git
        .run_bytes_in(
            &target.path,
            [
                "--no-lazy-fetch",
                "--no-replace-objects",
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(symref)%00%(upstream)%00%(upstream:remotename)",
            ],
        )
        .map_err(|_| REFS)?;
    if !refs.stderr.is_empty() {
        return Err(REFS);
    }
    let mut local_tip = None;
    let mut tracking_tip = None;
    for row in std::str::from_utf8(&refs.stdout).map_err(|_| REFS)?.lines() {
        let (name, rest) = row.split_once('\0').ok_or(REFS)?;
        let (id, rest) = rest.split_once('\0').ok_or(REFS)?;
        let (symbolic, rest) = rest.split_once('\0').ok_or(REFS)?;
        let (upstream, remote) = rest.split_once('\0').ok_or(REFS)?;
        check_spelling(name, &local)?;
        check_spelling(name, &target.upstream)?;
        if name.starts_with("refs/replace/")
            || (name.starts_with("refs/heads/") && !symbolic.is_empty())
        {
            return Err(REFS);
        }
        if name == local {
            if upstream != target.upstream || remote != "origin" {
                return Err(REFS);
            }
            local_tip = Some(id);
        } else if name == target.upstream {
            if !symbolic.is_empty() {
                return Err(REFS);
            }
            tracking_tip = Some(id);
        }
    }
    if local_tip != Some(target.head.as_str()) || tracking_tip != target.upstream_tip.as_deref() {
        return Err(REFS);
    }

    for tip in [local_tip, tracking_tip].into_iter().flatten() {
        let object = git
            .run_in(
                &target.path,
                [
                    "--no-lazy-fetch",
                    "--no-replace-objects",
                    "cat-file",
                    "-t",
                    tip,
                ],
            )
            .map_err(|_| REFS)?;
        if object.stdout.trim() != "commit" || !object.stderr.is_empty() {
            return Err(REFS);
        }
    }
    let trees = git
        .run_bytes_in(
            &target.path,
            ["--no-lazy-fetch", "worktree", "list", "--porcelain", "-z"],
        )
        .map_err(|_| REFS)?;
    if trees
        .stdout
        .split(|b| *b == 0)
        .any(|field| field.starts_with(b"branch ") && !field.starts_with(b"branch refs/heads/"))
    {
        return Err(REFS);
    }
    Ok(())
}

fn check_head(path: &Path) -> Check<()> {
    let bytes = read_file(path)?;
    let head = std::str::from_utf8(&bytes)
        .map_err(|_| REFS)?
        .trim_end_matches('\n');
    if !sha1(head)
        && !head
            .strip_prefix("ref: refs/heads/")
            .is_some_and(valid_branch)
    {
        return Err(REFS);
    }
    Ok(())
}

fn check_store(common: &Path) -> Check<()> {
    // Even an absent destination can be redirected by a linked ancestor.
    // Inspect existing refs, logs and object storage, including loose blobs.
    check_head(&common.join("HEAD"))?;
    let mut pending = vec![common.to_owned()];
    let mut remaining = 100_000;
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).map_err(|_| LAYOUT)? {
            if remaining == 0 {
                return Err("This clone exceeds the local fetch inspection limit.");
            }
            remaining -= 1;
            let path = entry.map_err(|_| LAYOUT)?.path();
            let relative = path.strip_prefix(common).map_err(|_| LAYOUT)?;
            let metadata = fs::symlink_metadata(&path).map_err(|_| LAYOUT)?;
            if matches!(
                relative.to_str(),
                Some(
                    "commondir"
                        | "shallow"
                        | "info/grafts"
                        | "refs/replace"
                        | "objects/info/alternates"
                        | "objects/info/http-alternates"
                )
            ) || relative.ends_with("config.worktree")
                || path.extension().is_some_and(|ext| ext == "promisor")
                || (relative.starts_with("hooks")
                    && relative != Path::new("hooks")
                    && !path.extension().is_some_and(|ext| ext == "sample"))
            {
                return Err("Unsupported clone layout, hooks or incomplete object storage.");
            }
            if metadata.is_dir() {
                if relative.starts_with("worktrees") && relative.components().count() == 2 {
                    check_head(&path.join("HEAD"))?;
                }
                pending.push(path);
            } else if !private_file(&metadata) {
                return Err(LAYOUT);
            } else if relative.starts_with("refs/heads")
                && path.extension().is_none_or(|ext| ext != "lock")
            {
                // A dangling symbolic branch may be missing from for-each-ref.
                let value = read_file(&path)?;
                if !sha1(
                    std::str::from_utf8(&value)
                        .map_err(|_| REFS)?
                        .trim_end_matches('\n'),
                ) {
                    return Err(REFS);
                }
            }
        }
    }
    if !common.join("objects").is_dir() || !common.join("refs").is_dir() {
        return Err(LAYOUT);
    }
    Ok(())
}

fn settings(raw: &[u8]) -> Check<String> {
    // Use Git's config parser outside the checkout. Reject includes instead
    // of expanding them, and never resolve a URL through user configuration.
    let neutral = tempfile::tempdir().map_err(|_| CONFIG)?;
    // Parse the exact bytes bound to the plan. A redirected path cannot
    // substitute another file between inspection and config parsing.
    let mut copy = tempfile::tempfile().map_err(|_| CONFIG)?;
    copy.write_all(raw)
        .and_then(|_| copy.rewind())
        .map_err(|_| CONFIG)?;
    let output = Git::default()
        .read_command()
        .current_dir(neutral.path())
        .env(
            "GIT_CEILING_DIRECTORIES",
            neutral.path().parent().ok_or(CONFIG)?,
        )
        .args([
            "--no-lazy-fetch",
            "config",
            "--no-includes",
            "--null",
            "--list",
            "--file",
            "-",
        ])
        .stdin(copy)
        .output()
        .map_err(|_| CONFIG)?;
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(CONFIG);
    }
    String::from_utf8(output.stdout).map_err(|_| CONFIG)
}

fn source_from_config(
    raw: &[u8],
    local: &str,
    branch: &str,
    policy: SourcePolicy,
) -> Check<(Source, Vec<u8>)> {
    let text = settings(raw)?;
    let mut entries = BTreeMap::new();
    for record in text.split_terminator('\0') {
        let (key, value) = record.split_once('\n').ok_or(CONFIG)?;
        let allowed = match key {
            "core.repositoryformatversion" => value == "0",
            "core.bare" => value == "false",
            "core.logallrefupdates" => value == "true",
            "core.filemode" | "core.ignorecase" | "core.precomposeunicode" => {
                matches!(value, "false" | "true")
            }
            "user.name" | "user.email" | "remote.origin.url" => !value.is_empty(),
            "remote.origin.fetch" => value == "+refs/heads/*:refs/remotes/origin/*",
            _ => key
                .strip_prefix("branch.")
                .and_then(|key| key.rsplit_once('.'))
                .is_some_and(|(name, field)| {
                    valid_branch(name)
                        && match field {
                            "remote" => value == "origin",
                            "merge" => value.strip_prefix("refs/heads/").is_some_and(valid_branch),
                            _ => false,
                        }
                }),
        };
        if !allowed || value.chars().any(char::is_control) || entries.insert(key, value).is_some() {
            return Err(CONFIG);
        }
    }
    let remote_key = format!("branch.{local}.remote");
    let merge_key = format!("branch.{local}.merge");
    let merge = format!("refs/heads/{branch}");
    if entries.get("core.repositoryformatversion") != Some(&"0")
        || entries.get("core.bare") != Some(&"false")
        || !entries.contains_key("remote.origin.fetch")
        || entries.get(remote_key.as_str()) != Some(&"origin")
        || entries.get(merge_key.as_str()) != Some(&merge.as_str())
    {
        return Err(CONFIG);
    }
    // Apply the grant to the same bytes that identify this plan. Checking
    // the report afterwards would already have probed a local sender.
    let invalid_source = match policy {
        SourcePolicy::Configured => SOURCE,
        SourcePolicy::HttpsOnly => HTTPS_ONLY,
    };
    let url = *entries.get("remote.origin.url").ok_or(invalid_source)?;
    if policy == SourcePolicy::HttpsOnly || url.starts_with("https://") {
        let demo = match policy {
            SourcePolicy::Configured => demo_origin()?,
            SourcePolicy::HttpsOnly => None,
        };
        validate_https(url, demo.as_deref()).map_err(|_| invalid_source)?;
        return Ok((Source::Https(url.to_owned()), Vec::new()));
    }
    local_source(url)
}

fn local_source(url: &str) -> Check<(Source, Vec<u8>)> {
    #[cfg(test)]
    tests::LOCAL_PROBES.set(tests::LOCAL_PROBES.get() + 1);
    let source = PathBuf::from(url);
    if url.contains(':') || !source.is_absolute() || source.parent().is_none() {
        return Err(SOURCE);
    }
    if let Some(root) = std::env::var_os("SUPER_GIT_DEMO_ROOT") {
        check_demo_source(&source, &fs::canonicalize(root).map_err(|_| SOURCE)?)?;
    }
    if !canonical_dir(&source)
        || !["refs", "objects"]
            .iter()
            .all(|name| fs::symlink_metadata(source.join(name)).is_ok_and(|m| m.is_dir()))
    {
        return Err(SOURCE);
    }
    // A normal checkout's .git directory also has refs, objects and HEAD.
    // Reject it before review. Full sender validation belongs to transport.
    read_file(&source.join("HEAD")).map_err(|_| SOURCE)?;
    let config = read_file(&source.join("config")).map_err(|_| SOURCE)?;
    let sender = settings(&config).map_err(|_| SOURCE)?;
    let mut bare = sender
        .split_terminator('\0')
        .filter_map(|item| item.strip_prefix("core.bare\n"));
    if bare.next() != Some("true") || bare.next().is_some() {
        return Err(SOURCE);
    }
    Ok((Source::Local(source), config))
}

// Check the lexical boundary and every directory before opening any sender
// file. Canonicalizing a supplied path first could visit an external tree.
fn check_demo_source(source: &Path, root: &Path) -> Check<()> {
    let remotes = root.join("remotes");
    let relative = source.strip_prefix(&remotes).map_err(|_| SOURCE)?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(SOURCE);
    }
    let mut path = root.to_owned();
    for part in source.strip_prefix(root).map_err(|_| SOURCE)?.components() {
        path.push(part);
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            return Err(SOURCE);
        }
    }
    Ok(())
}

// A partial test setup must never fall back to public HTTPS. The caller
// validates the CA file separately when binding the review to its trust root.
pub(super) fn demo_origin() -> Check<Option<String>> {
    let root = std::env::var_os("SUPER_GIT_DEMO_ROOT");
    let origin = std::env::var_os("SUPER_GIT_TEST_ORIGIN");
    let ca = std::env::var_os("SUPER_GIT_TEST_CA");
    match (root, origin, ca) {
        (None, None, None) => Ok(None),
        (Some(root), Some(origin), Some(ca)) if !root.is_empty() && !ca.is_empty() => {
            origin.into_string().map(Some).map_err(|_| SOURCE)
        }
        _ => Err("HTTPS in the demo requires the dedicated local test server."),
    }
}

// Validate only the spelling shown at review time. Network resolution and
// address checks belong to the explicitly confirmed connection.
pub(super) fn validate_https(url: &str, demo_origin: Option<&str>) -> Check<()> {
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|value| value.split_once('/'))
        .ok_or(SOURCE)?;
    if let Some(origin) = demo_origin {
        let port = host.strip_prefix("127.0.0.1:").ok_or(SOURCE)?;
        if origin.strip_prefix("https://") != Some(host)
            || port.starts_with('0')
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().is_err()
        {
            return Err(SOURCE);
        }
    } else if !public_dns_name(host) {
        return Err(SOURCE);
    }

    // Do not decode, normalize, or re-encode the approved request path.
    let project = path.strip_suffix(".git").ok_or(SOURCE)?;
    if url.len() > 2048
        || !project.split('/').all(|part| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && !part.contains("..")
                && !part.ends_with('.')
        })
    {
        return Err(SOURCE);
    }
    Ok(())
}

fn public_dns_name(host: &str) -> bool {
    let Some((_, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && suffix.len() >= 2
        && suffix.bytes().all(|b| b.is_ascii_lowercase())
        && !matches!(
            suffix,
            "localhost"
                | "local"
                | "localdomain"
                | "internal"
                | "lan"
                | "home"
                | "corp"
                | "private"
                | "intranet"
                | "onion"
                | "arpa"
                | "alt"
                | "invalid"
                | "example"
                | "test"
        )
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && !part.starts_with("xn--")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}
