//! A saved main-only entry is a receipt for comparing a new, explicit
//! selection. No stored field authorizes opening a path or issuing a query.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use super_git_core::git::log::catalog::{Primary, QuarantinedSlot};

use super::{model, Workspace, INVALID, STALE};

const MISMATCH: &str =
    "This main-only entry no longer matches the profile. The saved workspace was preserved.";

// Profile copies and all practice roles have their own consent contracts.
// Only a fresh test namespace can exercise this path without the visible picker.
pub(crate) fn main_profile(dir: &Path) -> bool {
    if !crate::STANDARD_ORGANIZER
        || !model::exact(dir)
        || dir.file_name() != Some("profile".as_ref())
    {
        return false;
    }
    let Some(root) = dir.parent() else {
        return false;
    };
    let Some(base) = root.parent() else {
        return false;
    };
    let Some(name) = root.file_name().and_then(|v| v.to_str()) else {
        return false;
    };
    if !base.ends_with("organizer/v1")
        || name.starts_with("local-copy-")
        || [
            "primary-logs",
            "primary-quarantine",
            "primary-refs",
            "primary-refs-large",
            "writer-lab",
            "fetch-lab",
            "selection-preview",
            "branch-manager",
            "work-changes",
        ]
        .iter()
        .any(|lab| base.ends_with(Path::new(lab).join("organizer/v1")))
    {
        return false;
    }
    name == "local"
        || name
            .strip_prefix("local-")
            .or_else(|| name.strip_prefix("main-check-"))
            .is_some_and(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
}

// The selected path appears verbatim in a confirmation. Reject text that
// could conceal or reorder parts of the path without touching the folder.
pub(crate) fn valid_main_path(path: &Path) -> bool {
    let Some(display) = path.to_str() else {
        return false;
    };
    model::exact(path)
        && display.len() < 1024
        && !display.contains(':')
        && !path
            .components()
            .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
        && !display.chars().any(|ch| {
            matches!(ch, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MainRecord {
    pub path: PathBuf,
    pub name: String,
    pub branch: String,
    pub head: String,
    pub slots: Vec<QuarantinedSlot>,
    digest: String,
    profile: String,
}

fn fingerprint(data: impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(&data).map_err(|_| INVALID)?;
    Ok(format!("v1:{:x}", Sha256::digest(bytes)))
}

fn component(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.to_ascii_lowercase().ends_with(".lock")
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "._-+#;@".contains(c))
}

impl MainRecord {
    fn capture(grant: &Primary, generation: &str) -> Result<Self, String> {
        let mut record = Self {
            path: grant.path.clone(),
            name: grant.name.clone(),
            branch: grant.branch.clone(),
            head: grant.head.clone(),
            slots: grant.slots.clone(),
            digest: fingerprint(("primary-selection", grant))?,
            profile: String::new(),
        };
        record.profile = record.profile_digest(generation)?;
        record.validate()?;
        Ok(record)
    }

    // Include the display fields so a copied or inconsistent summary cannot
    // appear to describe a different checkout. This is not a signature.
    fn profile_digest(&self, generation: &str) -> Result<String, String> {
        fingerprint((
            "primary-profile",
            generation,
            &self.digest,
            &self.path,
            &self.name,
            &self.branch,
            &self.head,
            &self.slots,
        ))
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        let valid = crate::STANDARD_ORGANIZER
            && valid_main_path(&self.path)
            && self.path.file_name() == Some(self.name.as_ref())
            && self.head.len() == 40
            && model::hexadecimal(&self.head)
            && self.head.bytes().any(|b| b != b'0')
            && !self.branch.starts_with('-')
            && !self.branch.eq_ignore_ascii_case("HEAD")
            && self.branch.len() <= 512
            && self.branch.split('/').count() <= 17
            && self.branch.split('/').all(component)
            && (1..=99).contains(&self.slots.len())
            && self.slots.iter().all(|s| {
                s.name.is_ascii() && component(&s.name) && names.insert(s.name.to_ascii_lowercase())
            })
            && self
                .slots
                .windows(2)
                .all(|pair| pair[0].name < pair[1].name)
            && [&self.digest, &self.profile]
                .iter()
                .all(|s| s.strip_prefix("v1:").is_some_and(model::digest));
        if !valid {
            return Err(INVALID.into());
        }
        Ok(())
    }

    pub(crate) fn matches(&self, grant: &Primary) -> bool {
        self.path.as_os_str() == grant.path.as_os_str()
            && self.name == grant.name
            && self.head == grant.head
            && self.branch == grant.branch
            && self.slots == grant.slots
            && fingerprint(("primary-selection", grant)).is_ok_and(|v| v == self.digest)
    }
}

impl Workspace {
    pub(crate) fn main_record(&self) -> Result<Option<&MainRecord>, String> {
        if !main_profile(self.store.verified_directory()?) {
            return Err(INVALID.into());
        }
        // Scope a stale receipt failure to this inspector. Opening an unrelated
        // draft or tab must not depend on a receipt in a copied profile.
        if let Some(record) = &self.state.main_record {
            if record.profile_digest(self.verified_generation()?)? != record.profile {
                return Err(MISMATCH.into());
            }
        }
        Ok(self.state.main_record.as_ref())
    }

    // A hidden restart may contain exactly its original receipt. Do not
    // construct a catalog or expose an unrelated profile to the webview.
    pub(crate) fn verify_main_check(&self, expected: &Path) -> Result<(), String> {
        let mut allowed = model::State::new();
        if let Some(saved) = self.main_record()? {
            if saved.path.as_os_str() != expected.as_os_str() {
                return Err(INVALID.into());
            }
            allowed.main_record = Some(saved.clone());
            allowed.revision = 1;
        } else if self.store.bytes().is_some() {
            return Err(INVALID.into());
        }
        if serde_json::to_vec(&allowed).map_err(|_| INVALID)?
            != serde_json::to_vec(&self.state).map_err(|_| INVALID)?
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    pub(crate) fn save_main(&mut self, grant: &Primary) -> Result<(), String> {
        if self.main_record()?.is_some() {
            return Err(STALE.into());
        }
        let record = MainRecord::capture(grant, self.verified_generation()?)?;
        self.change(self.state.revision, |next| {
            next.main_record = Some(record);
            Ok(())
        })
    }

    pub(crate) fn forget_main(&mut self) -> Result<(), String> {
        self.main_record()?.ok_or(STALE)?;
        self.change(self.state.revision, |next| {
            next.main_record = None;
            Ok(())
        })
    }
}
