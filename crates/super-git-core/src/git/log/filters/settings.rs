use std::fmt::Write;
use std::path::Path;

use super::{bounded_read, invalid, Git, Result, UNKNOWN};

#[derive(PartialEq)]
pub(super) struct Settings {
    pub(super) config: String,
    drivers: Vec<u8>,
}

// Request names, never commands. Git resolves includes and identifies the
// actual scope even when a local config includes a file outside the checkout.
fn drivers(bytes: &[u8]) -> Result<()> {
    let records = bytes
        .strip_suffix(b"\0")
        .ok_or_else(|| invalid(UNKNOWN))?
        .split(|b| *b == 0)
        .collect::<Vec<_>>();
    let (pairs, rest) = records.as_chunks::<2>();
    // read_command always supplies the last command-scope key. Its absence
    // also catches unsupported or truncated scope output.
    if !rest.is_empty() || pairs.last() != Some(&[b"command".as_slice(), b"core.fsmonitor"]) {
        return Err(invalid(UNKNOWN).into());
    }
    for &[scope, key] in pairs {
        if key == b"core.fsmonitor" {
            continue;
        }
        // A forced source can hide working attributes. A configured
        // attributes path can resolve differently across working directories.
        if matches!(key, b"attr.tree" | b"core.attributesfile") {
            return Err(invalid(
                "Custom Git attribute sources need a separate filter review. Status unknown.",
            )
            .into());
        }
        let name = key
            .strip_prefix(b"filter.")
            .and_then(|key| {
                let pos = key.iter().rposition(|b| *b == b'.')?;
                Some(&key[..pos])
            })
            .ok_or_else(|| invalid(UNKNOWN))?;
        if !matches!(scope, b"system" | b"global") {
            return Err(invalid(
                "Repository Git filters require separate inspection. Status unknown.",
            )
            .into());
        }
        // check-attr uses these words as special values as well as literal
        // driver names. Never treat an ambiguous driver as evidence of safety.
        if name.is_empty()
            || matches!(name, b"unspecified" | b"unset" | b"set")
            || !name
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
        {
            return Err(invalid(UNKNOWN).into());
        }
    }
    Ok(())
}

// Preserve normalization, stat, ignore and rename behavior without copying
// credentials, commands, includes or a repository-supplied path to a hook.
const CORE: &str = "filemode|ignorecase|precomposeunicode|symlinks|trustctime|ignorestat|checkstat|autocrlf|eol|safecrlf|checkroundtripencoding|protecthfs|protectntfs|bigfilethreshold|excludesfile|sparsecheckout|repositoryformatversion";
const DIFF: &str = "renames|renamelimit|algorithm|indentheuristic|mnemonicprefix|noprefix";
const STATUS: &str = "relativepaths|renames|renamelimit|showuntrackedfiles";

fn config(bytes: &[u8]) -> Result<String> {
    let mut config = String::from("[core]\n\tattributesFile = /dev/null\n");
    let text = std::str::from_utf8(bytes).map_err(|_| invalid(UNKNOWN))?;
    let Some(text) = text.strip_suffix("supergit.guard\nend\0") else {
        return Err(invalid(UNKNOWN).into());
    };
    for pair in text.split_terminator('\0') {
        let (key, value) = pair.split_once('\n').unwrap_or((pair, "true"));
        let (section, name) = key.split_once('.').ok_or_else(|| invalid(UNKNOWN))?;
        let supported = match section {
            "core" => CORE,
            "status" => STATUS,
            "diff" => DIFF,
            "extensions" => "objectformat",
            _ => return Err(invalid(UNKNOWN).into()),
        };
        if !supported.split('|').any(|key| key == name) || value.chars().any(char::is_control) {
            return Err(invalid(UNKNOWN).into());
        }
        if matches!(key, "core.sparsecheckout" | "core.ignorestat")
            && !matches!(value, "false" | "no" | "off" | "0")
        {
            return Err(invalid(
                "Sparse or assume-unchanged settings require separate inspection.",
            )
            .into());
        }
        let quoted = value.replace('\\', "\\\\").replace('"', "\\\"");
        writeln!(config, "[{section}]\n\t{name} = \"{quoted}\"").unwrap();
    }
    Ok(config)
}

pub(super) fn read(git: &Git, path: &Path) -> Result<Settings> {
    let keys = bounded_read(
        git,
        path,
        &[
            "config",
            "--includes",
            "--null",
            "--show-scope",
            "--name-only",
            "--get-regexp",
            r"^(filter\..*|core\.fsmonitor|core\.attributesfile|attr\.tree)$",
        ],
    )?;
    drivers(&keys)?;
    let pattern = format!(
        r"^(core\.({CORE})|diff\.({DIFF})|status\.({STATUS})|extensions\.objectformat|supergit\.guard)$"
    );
    let values = bounded_read(
        git,
        path,
        &[
            "-c",
            "supergit.guard=end",
            "config",
            "--includes",
            "--null",
            "--get-regexp",
            &pattern,
        ],
    )?;
    Ok(Settings {
        config: config(&values)?,
        drivers: keys,
    })
}
