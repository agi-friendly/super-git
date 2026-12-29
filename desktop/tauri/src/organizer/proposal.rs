//! A native proposal is ephemeral. Only indices belonging to this exact
//! review can be submitted, and registration verifies each grant again.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

use super::{Workspace, STALE};
use crate::{
    discovery::{Batch, Cursor, Issue},
    reader::Checkout,
};

const PICKER: &str =
    "Could not complete the native folder choice. Relaunch from the Organizer launcher.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    path: Option<PathBuf>,
}

pub fn choose(scan: bool) -> Result<Option<PathBuf>, String> {
    // Only the trusted parent launcher can answer this fixed request.
    // Never parse script text or a path supplied by a webview.
    let prompt = if scan {
        b"SG_PICK root\n".as_slice()
    } else {
        b"SG_PICK folder\n".as_slice()
    };
    selected(prompt)
}

#[cfg(target_os = "macos")]
pub(super) fn choose_main() -> Result<Option<PathBuf>, String> {
    selected(b"SG_PICK primary\n")
}

#[cfg(target_os = "macos")]
pub(super) fn confirm_main(spelling: Option<&Path>) -> Result<bool, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Confirmation {
        confirmed: bool,
    }
    // The native picker may return decomposed Unicode. The broker must
    // compare the held directory spelling before showing it for approval.
    let line = if let Some(path) = spelling {
        let mut request = b"SG_CONFIRM primary-spelling ".to_vec();
        serde_json::to_writer(&mut request, path).map_err(|_| PICKER)?;
        request.push(b'\n');
        exchange(&request)?
    } else {
        exchange(b"SG_CONFIRM primary\n")?
    };
    let reply: Confirmation = serde_json::from_slice(&line).map_err(|_| PICKER)?;
    Ok(reply.confirmed)
}

fn selected(prompt: &[u8]) -> Result<Option<PathBuf>, String> {
    let line = exchange(prompt)?;
    let answer: Pick = serde_json::from_slice(&line).map_err(|_| PICKER)?;
    if answer.path.as_ref().is_some_and(|p| !p.is_absolute()) {
        return Err(PICKER.into());
    }
    Ok(answer.path)
}

#[derive(Serialize)]
pub struct Review {
    token: String,
    title: String,
    items: Vec<Item>,
    more: bool,
    summary: String,
}

#[derive(Serialize)]
struct Item {
    id: usize,
    name: String,
    path: String,
    branch: String,
    main: bool,
    family: String,
    registered: bool,
    available: bool,
    reason: Option<String>,
}

pub struct Proposal {
    token: String,
    title: String,
    pub root: Option<(PathBuf, String)>,
    pub next: Option<Cursor>,
    candidates: Vec<Checkout>,
    issues: Vec<Issue>,
    issue_count: usize,
    total: usize,
    partial: Option<String>,
}

impl Proposal {
    pub fn family(path: &Path, entries: Vec<Checkout>) -> Self {
        Self {
            token: uuid::Uuid::new_v4().to_string(),
            title: format!("Checkout family · {}", path.display()),
            root: None,
            next: None,
            total: entries.len(),
            issues: vec![],
            issue_count: 0,
            candidates: entries,
            partial: None,
        }
    }

    pub fn scan(batch: Batch) -> Result<Self, String> {
        let mut result = Self::family(&batch.root, vec![]);
        result.title = format!("Search · {}", batch.root.display());
        result.root = Some((batch.root.clone(), batch.root_id.clone()));
        result.append(batch)?;
        Ok(result)
    }

    pub fn append(&mut self, batch: Batch) -> Result<(), String> {
        let (root, id) = self.root.as_ref().ok_or(STALE)?;
        if root.as_os_str() != batch.root.as_os_str()
            || id != &batch.root_id
            || batch.checked < self.total
            || batch.checked > 2_000
            || batch.entries.len() > 100
            || self.candidates.len() + batch.entries.len() > 2_000
        {
            return Err(STALE.into());
        }
        self.total = batch.checked;
        self.issue_count += batch.issue_count;
        self.next = batch.next;
        self.partial = batch.partial;
        self.candidates.extend(batch.entries);
        self.issues.extend(
            batch
                .issues
                .into_iter()
                .take(100usize.saturating_sub(self.issues.len())),
        );
        self.token = uuid::Uuid::new_v4().to_string();
        Ok(())
    }

    pub fn check(&self, token: &str) -> Result<(), String> {
        if self.token != token {
            return Err(STALE.into());
        }
        Ok(())
    }

    pub fn selected(&self, ids: &[usize], workspace: &Workspace) -> Result<Vec<Checkout>, String> {
        let mut unique = HashSet::new();
        if ids.is_empty() || ids.len() > 100 || ids.iter().any(|id| !unique.insert(*id)) {
            return Err("Choose 1 to 100 different verified checkouts.".into());
        }
        let shown = self.review(workspace);
        if ids.iter().any(|&id| {
            shown
                .items
                .get(id)
                .is_none_or(|i| i.registered || !i.available)
        }) {
            return Err(STALE.into());
        }
        ids.iter()
            .map(|&id| self.candidates.get(id).cloned().ok_or_else(|| STALE.into()))
            .collect()
    }

    pub fn has_queue(&self, workspace: &Workspace) -> bool {
        self.next.is_some()
            || self
                .review(workspace)
                .items
                .iter()
                .filter(|i| i.available && !i.registered)
                .count()
                > 100
    }
    pub fn has_remaining(&self, workspace: &Workspace) -> bool {
        self.next.is_some()
            || self
                .review(workspace)
                .items
                .iter()
                .any(|i| i.available && !i.registered)
    }
    pub fn review(&self, workspace: &Workspace) -> Review {
        let snapshot = workspace.snapshot();
        let known: HashMap<_, _> = snapshot
            .entries
            .iter()
            .filter_map(|e| {
                workspace
                    .entry(e.id)
                    .map(|entry| (entry.path.as_os_str(), (e.id, entry)))
            })
            .collect();
        let mut families = HashMap::new();
        let mut items = Vec::new();
        for (id, e) in self.candidates.iter().enumerate() {
            let key = (&e.family, &e.instance);
            let next = families.len();
            let group = families.entry(key).or_insert(next);
            let old = known.get(e.path.as_os_str());
            let conflict = old.is_some_and(|(_, c)| {
                c.git_dir.as_os_str() != e.git_dir.as_os_str()
                    || c.member_id != e.member_id
                    || c.instance != e.instance
                    || c.family != e.family
                    || c.main != e.main
            });
            let root = self.root.as_ref().map(|(p, s)| (p.as_path(), s.as_str()));
            let refresh = old.is_some_and(|(id, _)| workspace.can_refresh(*id, e, root));
            let reason = if conflict {
                Some("A different checkout now occupies this path. Nothing was replaced.".into())
            } else if refresh {
                Some("Review again: settings or branch changed. Select this checkout individually to renew its original scope.".into())
            } else {
                None
            };
            items.push(Item {
                id,
                name: e.name.clone(),
                path: e.path.display().to_string(),
                branch: e.branch.clone(),
                main: e.main,
                family: group.to_string(),
                registered: old.is_some() && !refresh,
                available: !conflict,
                reason,
            });
        }
        let new = items.iter().filter(|i| !i.registered).count();
        for issue in &self.issues {
            let path = issue.path.display().to_string();
            items.push(Item {
                id: items.len(),
                name: "Skipped".into(),
                path,
                branch: String::new(),
                main: true,
                family: format!("issue-{}", items.len()),
                registered: false,
                available: false,
                reason: Some(issue.reason.clone()),
            });
        }
        let mut summary = format!(
            "{} checked · {} new · {} already listed · {} skipped",
            self.total,
            new,
            self.candidates.len() - new,
            self.issue_count
        );
        if let Some(reason) = &self.partial {
            summary.push_str(" · ");
            summary.push_str(reason);
        }
        if self.issue_count > self.issues.len() {
            summary.push_str(" · Some skipped paths omitted");
        }
        Review {
            token: self.token.clone(),
            title: self.title.clone(),
            items,
            more: self.next.is_some(),
            summary,
        }
    }
}

fn exchange(prompt: &[u8]) -> Result<Vec<u8>, String> {
    let name = if prompt.starts_with(b"SG_VERIFY") {
        "verify"
    } else {
        "picker"
    };
    let _span = crate::timing::Span::start("host", name);
    {
        let mut out = io::stdout().lock();
        out.write_all(prompt)
            .and_then(|_| out.flush())
            .map_err(|_| PICKER)?;
    }
    let mut line = Vec::new();
    io::stdin()
        .lock()
        .take(65536)
        .read_until(b'\n', &mut line)
        .map_err(|_| PICKER)?;
    if !line.ends_with(b"\n") {
        return Err(PICKER.into());
    }
    Ok(line)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StampCheck {
    intact: bool,
}

pub fn verify_sample() -> Result<(), String> {
    let line = exchange(b"SG_VERIFY sample\n")?;
    let reply: StampCheck = serde_json::from_slice(&line).map_err(|_| PICKER)?;
    if !reply.intact {
        return Err("EXAMPLE_CHANGED".into());
    }
    Ok(())
}
