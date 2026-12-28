//! Only the scoped catalog API may follow family metadata here. A direct
//! registration or history read would consult unapproved sibling paths.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rustix::fs::{fstat, fstatfs, getpath, open, openat, Mode, OFlags};
use serde::Deserialize;
use serde_json::{from_value, json, to_value};
use super_git_core::git::log::{catalog, read_member_generation};

use super::{
    digest, exact, Checkout, Parent, ParentSet, Registered, Report, Request, Row, INVALID, STALE,
};

#[derive(Deserialize)]
struct Snapshot {
    selected: PathBuf,
    entries: Vec<Observation>,
    parents: Vec<Parent>,
    excluded: usize,
    proof: String,
}

#[derive(Deserialize)]
struct Observation {
    family: String,
    instance: String,
    #[serde(rename = "name")]
    _name: String,
    #[serde(flatten)]
    row: Row,
}

// A saved path can be replaced by a symlink at any component. Check the
// original main before inspecting even a registered sibling's directory.
fn directory(path: &Path) -> Result<i32, String> {
    const MNT_LOCAL: u32 = 0x1000;
    let flags =
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let mut fd = open("/", flags, Mode::empty()).map_err(|_| STALE)?;
    for part in path.iter().skip(1) {
        fd = openat(&fd, part, flags, Mode::empty()).map_err(|_| STALE)?;
        if fstatfs(&fd).map_err(|_| STALE)?.f_flags & MNT_LOCAL == 0 {
            return Err(STALE.into());
        }
    }
    let actual = getpath(&fd).map_err(|_| STALE)?;
    if actual.to_bytes() != path.as_os_str().as_encoded_bytes() {
        return Err(STALE.into());
    }
    Ok(fstat(fd).map_err(|_| STALE)?.st_dev)
}

fn verify_main(anchor: &Checkout) -> Result<i32, String> {
    let device = directory(&anchor.path)?;
    if directory(&anchor.git_dir)? != device
        || read_member_generation(&anchor.path, &anchor.git_dir).map_err(|_| STALE)?
            != anchor.member_id
    {
        return Err(STALE.into());
    }
    Ok(device)
}

fn preview(anchor: &Checkout, registered: Vec<Checkout>) -> Result<ParentSet, String> {
    if !registered.contains(anchor)
        || registered.iter().any(|c| {
            c.scope.is_some()
                || c.family != anchor.family
                || c.instance != anchor.instance
                || c.main != (c.path == anchor.path)
        })
    {
        return Err(INVALID.into());
    }
    Ok(ParentSet {
        family: anchor.family.clone(),
        instance: anchor.instance.clone(),
        registered: registered
            .into_iter()
            .map(|c| Registered {
                path: c.path,
                git_dir: c.git_dir,
                member_id: c.member_id,
            })
            .collect(),
        parents: Vec::new(),
    })
}

pub fn inspect(
    anchor: &Checkout,
    specification: Request,
    practice: Option<&Path>,
) -> Result<Report, String> {
    let initial = matches!(&specification, Request::Preview { .. });
    let refresh = matches!(&specification, Request::Refresh { .. });
    let (mut parents, proof) = match specification {
        Request::Preview { registered } => (preview(anchor, registered)?, None),
        Request::Confirm { parents, proof } if digest(&proof) => (parents, Some(proof)),
        Request::Confirm { .. } => return Err(STALE.into()),
        Request::Refresh { parents } => (parents, None),
    };
    let mut query = json!({
        "path": anchor.path,
        "git_dir": anchor.git_dir,
        "family": anchor.family,
        "instance": anchor.instance,
        "included_only": true,
    });
    if initial {
        query["roots"] = json!(parents.derived(anchor, practice)?);
    } else {
        parents.validate(anchor, practice)?;
        query["parents"] = json!(parents.parents);
    }
    if let Some(expected) = &proof {
        query["proof"] = json!(expected);
    }
    let device = verify_main(anchor)?;
    if initial {
        // A stale direct grant cannot introduce a parent for the first time.
        // On subsequent inspections the core checks saved parent identities
        // before following any member. Missing members then remain reportable.
        for row in &parents.registered {
            if directory(&row.path)? != device
                || directory(&row.git_dir)? != device
                || read_member_generation(&row.path, &row.git_dir).map_err(|_| STALE)?
                    != row.member_id
            {
                return Err(STALE.into());
            }
        }
    }
    let input = from_value(query).map_err(|_| INVALID)?;
    let result = catalog::inspect_family(input).map_err(String::from)?;
    verify_main(anchor)?;

    // FamilyResult intentionally exposes only its serialized DTO. Do not
    // recreate the core's pointer verification or invoke Git a second way.
    let snapshot: Snapshot = from_value(to_value(result).map_err(|_| STALE)?).map_err(|_| STALE)?;
    if snapshot.selected.as_os_str() != anchor.path.as_os_str()
        || !digest(&snapshot.proof)
        || proof.is_some_and(|p| p != snapshot.proof)
        || (!initial && snapshot.parents != parents.parents)
        || snapshot.entries.len() + snapshot.excluded > 100
    {
        return Err(STALE.into());
    }
    parents.parents = snapshot.parents;
    parents.validate(anchor, practice)?;
    let entries = reconcile(anchor, &parents, snapshot.entries, refresh)?;
    Ok(Report {
        parents,
        entries,
        excluded: snapshot.excluded,
        proof: snapshot.proof,
    })
}

fn reconcile(
    anchor: &Checkout,
    parents: &ParentSet,
    observations: Vec<Observation>,
    refresh: bool,
) -> Result<Vec<Row>, String> {
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    for observed in observations {
        let mut row = observed.row;
        if observed.family != anchor.family
            || observed.instance != anchor.instance
            || row.main != (row.path == anchor.path)
            || !exact(&row.path)
            || !exact(&row.git_dir)
            || !parents
                .parents
                .iter()
                .any(|parent| row.path.parent() == Some(&parent.path))
            || !seen.insert(row.path.clone())
            || (row.available && (!digest(&row.member_id) || row.prunable || row.status != "ready"))
        {
            return Err(STALE.into());
        }
        let original = parents.registered.iter().find(|m| m.path == row.path);
        match original {
            Some(old)
                if !row.available
                    || old.git_dir != row.git_dir
                    || old.member_id != row.member_id =>
            {
                if row.main || !refresh {
                    return Err(STALE.into());
                }
                if row.available {
                    row.available = false;
                    row.status = "changed".into();
                }
            }
            None if row.available => row.status = "new".into(),
            _ => {}
        }
        entries.push(row);
    }
    // Git may completely remove a slot after worktree removal. Its saved
    // location still matters even when no prunable record exists anymore.
    for old in parents
        .registered
        .iter()
        .filter(|m| !seen.contains(&m.path))
    {
        if !refresh || old.path == anchor.path {
            return Err(STALE.into());
        }
        entries.push(Row {
            path: old.path.clone(),
            git_dir: old.git_dir.clone(),
            member_id: String::new(),
            branch: String::new(),
            main: false,
            status: "missing".into(),
            available: false,
            locked: false,
            detached: false,
            prunable: false,
        });
    }
    Ok(entries)
}
