//! The selected local branch is the only authority for a history walk.
//! Resolve symbolic names in memory. All other tips, including shadowed
//! records, remain mandatory integrity checks in the private object store.
use std::collections::{BTreeMap, BTreeSet};

use super::{
    component, evidence, oid, Check, Folder, Loose, Sha256, TagTip, HEAD, LIMIT, REF_LIMIT,
};

const NAME: &str = "packed-refs";
const HEADER: &str = "# pack-refs with: peeled fully-peeled sorted \n";

pub(super) struct Tips {
    pub head: String,
    pub refs: Vec<String>,
    pub tags: Vec<TagTip>,
}

pub(super) fn resolve(
    common: &Folder,
    loose: &Loose,
    branch: &str,
    proof: &mut Sha256,
) -> Check<Tips> {
    let bytes = common.read(NAME)?;
    if let Some(data) = &bytes {
        evidence(proof, NAME.as_bytes());
        evidence(proof, data.as_bytes());
    }
    collect(loose, bytes.as_deref(), branch)
}

struct Record<'a> {
    name: &'a str,
    value: &'a str,
    packed: bool,
    peeled: Option<&'a str>,
}

fn parse(bytes: &str, available: usize) -> Check<Vec<Record<'_>>> {
    let data = bytes.strip_prefix(HEADER).ok_or(HEAD)?;
    if !data.ends_with('\n') {
        return Err(HEAD);
    }
    // Preserve CR and extra blank lines. A peeled line belongs to exactly
    // one immediately preceding tag and is never a separate reference.
    let mut lines = data.split_terminator('\n').peekable();
    let mut records = Vec::new();
    let mut previous = "";
    while let Some(line) = lines.next() {
        if records.len() >= available {
            return Err(LIMIT);
        }
        let (value, name) = line.split_once(' ').ok_or(HEAD)?;
        if !oid(value) || name <= previous {
            return Err(HEAD);
        }
        let peeled = match lines.next_if(|line| line.starts_with('^')) {
            Some(line) if name.starts_with("refs/tags/") && oid(&line[1..]) => Some(&line[1..]),
            Some(_) => return Err(HEAD),
            None => None,
        };
        records.push(Record {
            name,
            value,
            peeled,
            packed: true,
        });
        previous = name;
    }
    Ok(records)
}

#[derive(Eq, PartialEq)]
enum Kind<'a> {
    Branch,
    Tag,
    Tracking(&'a str),
    RemoteHead(&'a str),
}

fn kind(name: &str) -> Check<Kind<'_>> {
    let (space, suffix) = name
        .strip_prefix("refs/")
        .and_then(|s| s.split_once('/'))
        .ok_or(HEAD)?;
    if suffix.len() > 512
        || suffix.starts_with('-')
        || suffix.eq_ignore_ascii_case("HEAD")
        || suffix.split('/').count() > 17
        || !suffix.split('/').all(|s| s.len() <= 255 && component(s))
    {
        return Err(HEAD);
    }
    match space {
        "heads" => Ok(Kind::Branch),
        "tags" => Ok(Kind::Tag),
        "remotes" => {
            let (remote, branch) = suffix.split_once('/').ok_or(HEAD)?;
            if branch == "HEAD" {
                Ok(Kind::RemoteHead(remote))
            } else if branch.starts_with('-') || branch.eq_ignore_ascii_case("HEAD") {
                Err(HEAD)
            } else {
                Ok(Kind::Tracking(remote))
            }
        }
        _ => Err(HEAD),
    }
}

fn check_names(names: &BTreeSet<&str>, loose: &Loose, packed: bool) -> Check<()> {
    // A packed name need not exist on this filesystem. For a mixed store,
    // retain the ASCII restriction and reject aliases at every path depth.
    let mut spellings = BTreeMap::new();
    for name in names
        .iter()
        .copied()
        .chain(loose.directories.iter().map(String::as_str))
    {
        if (packed && !name.is_ascii())
            || (names.contains(name) && loose.directories.contains(name))
        {
            return Err(HEAD);
        }
        let mut prefix = name;
        loop {
            if spellings
                .insert(prefix.to_lowercase(), prefix)
                .is_some_and(|old| old != prefix)
            {
                return Err(HEAD);
            }
            let Some((parent, _)) = prefix.rsplit_once('/') else {
                break;
            };
            if names.contains(parent) {
                return Err(HEAD);
            }
            prefix = parent;
        }
    }
    Ok(())
}

fn collect(loose: &Loose, bytes: Option<&str>, branch: &str) -> Check<Tips> {
    let available = REF_LIMIT.checked_sub(loose.values.len()).ok_or(LIMIT)?;
    let mut records = match bytes {
        Some(data) => parse(data, available)?,
        None => Vec::new(),
    };
    // A loose file wins for the selected branch only after validating both
    // stores. Never collapse the shadowed ID before the private object check.
    records.extend(loose.values.iter().map(|(name, value)| Record {
        name,
        value,
        peeled: None,
        packed: false,
    }));
    let names: BTreeSet<_> = records.iter().map(|record| record.name).collect();
    let selected = format!("refs/heads/{branch}");
    let mut head = None;
    let mut refs = BTreeSet::new();
    let mut tags = BTreeSet::new();
    for record in records {
        match kind(record.name)? {
            Kind::RemoteHead(remote) => {
                let target = record.value.strip_prefix("ref: ").ok_or(HEAD)?;
                if record.packed
                    || !names.contains(target)
                    || kind(target)? != Kind::Tracking(remote)
                {
                    return Err(HEAD);
                }
            }
            _ if !oid(record.value) => return Err(HEAD),
            Kind::Tag => {
                tags.insert(TagTip {
                    oid: record.value.to_owned(),
                    peeled: record.peeled.map(str::to_owned),
                    packed: record.packed,
                });
            }
            Kind::Branch | Kind::Tracking(_) => {
                if record.name == selected {
                    head = Some(record.value.to_owned());
                }
                refs.insert(record.value.to_owned());
            }
        }
    }
    // Only expand prefixes once kind() has bounded every name and its depth.
    check_names(&names, loose, bytes.is_some())?;
    Ok(Tips {
        head: head.ok_or(HEAD)?,
        refs: refs.into_iter().collect(),
        tags: tags.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::FILE_LIMIT;
    use super::*;
    use sha2::Digest;
    use std::fs;
    use std::os::unix::fs::symlink;

    const ID: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn native_sorted_heads_are_bound_even_when_tip_ids_match() {
        let tmp = tempfile::tempdir().unwrap();
        let common = Folder::parent(&tmp.path().canonicalize().unwrap()).unwrap();
        let file = common.path.join(NAME);
        let observe = || {
            let mut loose = Loose::default();
            loose.values.insert("refs/heads/main".into(), ID.into());
            let mut proof = Sha256::new();
            let tips = resolve(&common, &loose, "main", &mut proof).unwrap();
            assert_eq!(tips.head, ID);
            assert_eq!(tips.refs, [ID]);
            assert!(tips.tags.is_empty());
            proof.finalize()
        };
        let initial = observe();
        let format = "# pack-refs with: peeled fully-peeled sorted \n";
        let data = format!("{format}{ID} refs/heads/main\n{ID} refs/heads/topic/one\n");
        fs::write(&file, &data).unwrap();
        let digest = observe();
        assert_ne!(digest, initial);
        assert_eq!(observe(), digest);
        fs::write(file, data.replace("topic/one", "topic/two")).unwrap();
        assert_ne!(observe(), digest);
    }

    #[test]
    fn unsupported_records_and_ambiguous_names_block_the_entire_store() {
        let mut loose = Loose::default();
        loose.values.insert("refs/heads/main".into(), ID.into());
        let valid = format!("{ID} refs/heads/main\n");
        for invalid in [
            valid.clone(),
            HEADER.into(),
            format!("{HEADER}{valid}\n"),
            format!("{HEADER}{valid}^{ID}\n"),
            format!("{HEADER}{ID} refs/remotes/origin\n"),
            format!("{HEADER}{ID} refs/remotes/origin/HEAD\n"),
            format!("{HEADER}{ID} refs/remotes/origin/main\n^{ID}\n"),
            format!("{HEADER}{ID} refs/tags/.hidden\n"),
            format!("{HEADER}{ID} refs/tags/release\n^{ID}\n^{ID}\n"),
            format!("{HEADER}{ID} refs/tags/release\n^invalid\n"),
            format!("{HEADER}^{ID}\n{valid}"),
            format!("{HEADER}{ID} refs/replace/{ID}\n"),
            format!("{HEADER}{ID} refs/heads/main\r\n"),
            format!("{HEADER}{ID} refs/heads/main"),
            format!("{HEADER}{ID}  refs/heads/main\n"),
            format!("{HEADER}{} refs/heads/main\n", "0".repeat(40)),
            format!("{HEADER}{} refs/heads/main\n", "A".repeat(40)),
            format!("{HEADER}{} refs/heads/main\n", "a".repeat(64)),
            format!("{HEADER}{valid}{valid}"),
            format!("{HEADER}{valid}{ID} refs/heads/earlier\n"),
        ] {
            assert!(
                collect(&loose, Some(&invalid), "main").is_err(),
                "{invalid}"
            );
        }
        loose
            .values
            .insert("refs/heads/topic/one".into(), ID.into());
        loose.directories.insert("refs/heads/empty".into());
        for branch in [
            "TOPIC/one",
            "topic",
            "topic/one/sub",
            "Topic/two",
            "empty",
            "Empty/two",
            ".git",
            "nested/../topic",
            "bad\0name",
            "one//two",
            "one/two.LOCK",
            "βeta",
            &"x".repeat(256),
            &format!("{}y", "x/".repeat(17)),
        ] {
            let data = format!("{HEADER}{ID} refs/heads/{branch}\n");
            assert!(collect(&loose, Some(&data), "main").is_err(), "{branch}");
        }
    }

    #[test]
    fn combined_count_and_descriptor_limits_apply_before_publication() {
        let mut loose = Loose {
            values: (0..511)
                .map(|i| (format!("refs/heads/b{i}"), ID.into()))
                .collect(),
            ..Loose::default()
        };
        let packed = format!("{HEADER}{ID} refs/heads/b0\n");
        collect(&loose, Some(&packed), "b0").unwrap();
        loose.values.insert("refs/tags/v1".into(), ID.into());
        assert_eq!(collect(&loose, Some(&packed), "b0").err(), Some(LIMIT));

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let common = Folder::parent(&root).unwrap();
        let other = root.join("other");
        fs::write(&other, format!("{HEADER}{ID} refs/heads/main\n")).unwrap();
        let file = root.join(NAME);
        symlink(&other, &file).unwrap();
        assert!(common.read(NAME).is_err());
        fs::remove_file(&file).unwrap();
        fs::hard_link(&other, &file).unwrap();
        assert!(common.read(NAME).is_err());
        fs::remove_file(&file).unwrap();
        fs::write(&file, vec![b'x'; FILE_LIMIT as usize + 1]).unwrap();
        assert_eq!(common.read(NAME), Err(LIMIT));
    }
}
