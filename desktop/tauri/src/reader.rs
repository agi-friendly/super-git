//! In-process contract for the isolated, offline worker. A renderer cannot
//! choose a path, provide checkout identity or submit a Git revision expression.
use std::path::{Path, PathBuf};
use super_git_core::git::command::metrics::{self, Kind};

use super_git_core::git::log::{self, catalog, refs};

mod family;
mod guard;
mod wire;

pub use family::{Checkout, Scope};

#[cfg(target_os = "macos")]
pub(crate) fn main_hint(reason: &str) -> bool {
    guard::Layout::main_hint(reason)
}

pub use wire::{Page, ReadRequest, Repository};

const PRACTICE: [&str; 3] = ["Map 1k", "Harbor 10k", "Routes 100k"];
const INVALID: &str = "Choose a valid repository, history scope and page.";
const UNAVAILABLE: &str =
    "Cannot verify this standalone checkout or its settings. Check the folder and Git installation.";
const CHANGED: &str = "The checkout or its settings changed. Reopen the folder.";
const HISTORY: &str =
    "Cannot verify this history. Refresh the log or choose a narrower branch or tag.";
const LIMIT: &str =
    "The history exceeds the reader limits. Choose a smaller checkout or narrower history.";

pub struct Library(Vec<Slot>);

struct Slot {
    summary: Repository,
    target: Option<Target>,
}

struct Target {
    checkout: Checkout,
    grant: Grant,
}

enum Grant {
    Standalone { practice: Option<PathBuf> },
    Workspace { boundary: Option<PathBuf> },
}

impl Library {
    pub fn practice(root: &Path) -> Result<Self, String> {
        let root = guard::practice_root(root)?;
        let slots = PRACTICE
            .iter()
            .enumerate()
            .map(|(id, name)| {
                // A broken example must not silently substitute a neighboring one.
                Slot::example(&root, id, name, None).unwrap_or_else(|reason| Slot {
                    summary: Repository {
                        id,
                        name: name.to_string(),
                        branch: None,
                        head: None,
                        identity: String::new(),
                        available: false,
                        reason: Some(reason),
                    },
                    target: None,
                })
            })
            .collect();
        Ok(Self(slots))
    }

    pub fn practice_member(root: &Path, id: usize, identity: &str) -> Result<Self, String> {
        let name = PRACTICE.get(id).ok_or(INVALID)?;
        let root = guard::practice_root(root)?;
        Ok(Self(vec![Slot::example(&root, id, name, Some(identity))?]))
    }

    pub fn folder(path: &Path) -> Result<Self, String> {
        Ok(Self(vec![Slot::open(
            guard::exact_path(path)?,
            0,
            None,
            None,
        )?]))
    }

    pub fn folder_bound(path: &Path, identity: &str) -> Result<Self, String> {
        Ok(Self(vec![Slot::open(
            guard::exact_path(path)?,
            0,
            None,
            Some(identity),
        )?]))
    }

    pub fn catalog(&self) -> Vec<Repository> {
        self.0.iter().map(|slot| slot.summary.clone()).collect()
    }

    /// Return private coordinates only to another native reader after checking
    /// the same grant as the log. Never infer a location from a label or SHA.
    pub fn location(&self, id: usize) -> Result<Checkout, String> {
        let _phase = metrics::start(Kind::Identity);
        let slot = self.slot(id)?;
        let target = slot.target.as_ref().ok_or(UNAVAILABLE)?;
        target.preflight(&slot.summary.identity)?;
        Ok(target.checkout.clone())
    }

    // Only the launcher's bounded examples can try line-log until historical
    // object isolation and resource limits are proven for ordinary folders.
    pub fn trace_example(&self, id: usize) -> bool {
        self.slot(id)
            .ok()
            .and_then(|slot| slot.target.as_ref())
            .is_some_and(|target| {
                target.checkout.main
                    && matches!(
                        target.grant,
                        Grant::Standalone { practice: Some(_) }
                            | Grant::Workspace { boundary: Some(_) }
                    )
            })
    }

    pub fn read_bound(&self, request: ReadRequest, identity: &str) -> Result<Page, String> {
        if identity.is_empty() || self.slot(request.repo)?.summary.identity != identity {
            return Err(CHANGED.into());
        }
        self.read(request)
    }

    fn slot(&self, repo: usize) -> Result<&Slot, String> {
        self.0
            .iter()
            .find(|slot| slot.summary.id == repo)
            .ok_or_else(|| INVALID.into())
    }

    pub fn read(&self, request: ReadRequest) -> Result<Page, String> {
        let scope = request.checked_scope()?;
        let slot = self.slot(request.repo)?;
        let target = slot.target.as_ref().ok_or(UNAVAILABLE)?;
        target.preflight(&slot.summary.identity)?;
        let checkout = &target.checkout;
        let input = refs::RefRequest {
            path: checkout.path.clone(),
            git_dir: checkout.git_dir.clone(),
            family: checkout.family.clone(),
            instance: checkout.instance.clone(),
            head: slot.summary.head.clone(),
            branch: slot.summary.branch.clone(),
            scope,
            offset: request.offset,
            selection: None,
        };
        let result = if request.mode == "page" {
            refs::read(input)
        } else {
            // WindowRequest deliberately hides its fields. Its deserializer
            // accepts only a core destination and our verified generation.
            let kind = if request.mode == "oldest" {
                "oldest"
            } else {
                "page"
            };
            let window = serde_json::from_value(serde_json::json!({
                "kind": kind, "member_id": checkout.member_id
            }))
            .map_err(|_| INVALID)?;
            refs::read_window(input, window)
        }
        .map_err(|_| HISTORY)?;
        target.verify(&slot.summary.identity)?;
        make_page(request, &slot.summary, result)
    }
}

impl Target {
    fn preflight(&self, expected: &str) -> Result<(), String> {
        let _phase = metrics::start(Kind::Preflight);
        if let Grant::Workspace { boundary } = &self.grant {
            if expected != self.checkout.identity {
                return Err(CHANGED.into());
            }
            return self.checkout.preflight(boundary.as_deref());
        }
        self.verify(expected)?;
        // A caller may hold a Library while local metadata changes. Reapply
        // the core's pointer, alternates and settings policy before reading.
        // On Windows every checkout read already runs that preflight.
        #[cfg(unix)]
        {
            let path = &self.checkout.path;
            catalog::discover(path, path).map_err(|_| UNAVAILABLE)?;
        }
        Ok(())
    }

    fn verify(&self, expected: &str) -> Result<(), String> {
        let _phase = metrics::start(Kind::Postflight);
        let checkout = &self.checkout;
        if expected != checkout.identity {
            return Err(CHANGED.into());
        }
        match &self.grant {
            Grant::Standalone { practice } => {
                let now =
                    guard::identity(&checkout.path, practice.as_deref(), &checkout.member_id)?;
                if expected != now {
                    return Err(CHANGED.into());
                }
                Ok(())
            }
            Grant::Workspace { boundary } => checkout.verify(boundary.as_deref()),
        }
    }
}

impl Slot {
    fn example(root: &Path, id: usize, name: &str, expected: Option<&str>) -> Result<Self, String> {
        Self::open(
            root.join("repos").join(name),
            id,
            Some(root.to_owned()),
            expected,
        )
    }

    fn open(
        path: PathBuf,
        id: usize,
        practice: Option<PathBuf>,
        expected: Option<&str>,
    ) -> Result<Self, String> {
        let admin = path.join(".git");
        let member_id = log::read_member_generation(&path, &admin).map_err(|_| UNAVAILABLE)?;
        let identity = guard::identity(&path, practice.as_deref(), &member_id)?;
        // A path may now point to another clone. Even a metadata-only Git
        // process in that replacement is outside the original launch grant.
        if expected.is_some_and(|prior| prior != identity) {
            return Err(CHANGED.into());
        }
        // Direct registration normally allows a wider family lookup. Require
        // the discovery policy first, including refusal of review-only config.
        // Windows applies this policy inside the core's checkout preflight.
        #[cfg(unix)]
        catalog::discover(&path, &path).map_err(|_| UNAVAILABLE)?;
        let catalog = catalog::register(catalog::CatalogRequest { path: path.clone() })
            .map_err(|_| UNAVAILABLE)?;
        let [entry] = catalog.entries.as_slice() else {
            return Err(UNAVAILABLE.into());
        };
        if catalog.selected.as_os_str() != path.as_os_str()
            || !entry.main
            || !entry.available
            || entry.path.as_os_str() != path.as_os_str()
            || entry.git_dir.as_os_str() != admin.as_os_str()
            || entry.instance.is_empty()
            || entry.family.is_empty()
            || entry.member_id != member_id
        {
            return Err(CHANGED.into());
        }

        let checkout = Checkout::new(entry, identity, None);
        Self::metadata(id, checkout, Grant::Standalone { practice })
    }

    fn metadata(id: usize, mut checkout: Checkout, grant: Grant) -> Result<Self, String> {
        // Resolve unborn and detached checkouts without loading any history
        // or inspecting the index. Labels are never parsed to obtain a tip.
        let metadata = log::read_desktop_log_at(
            log::LogRequest {
                path: checkout.path.clone(),
                family: Some(checkout.family.clone()),
                git_dir: Some(checkout.git_dir.clone()),
                cursor: None,
                selection: None,
                metadata_only: true,
                include_changes: false,
            },
            &checkout.path,
        )
        .map_err(|_| UNAVAILABLE)?;
        let label = match (&metadata.branch, &metadata.head) {
            (Some(branch), _) => branch.clone(),
            (None, Some(head)) => format!("Detached HEAD  {}", head.get(..10).ok_or(UNAVAILABLE)?),
            _ => return Err(UNAVAILABLE.into()),
        };
        if metadata.member_id != checkout.member_id
            || metadata.instance != checkout.instance
            || metadata.family != checkout.family
            || metadata.path.as_os_str() != checkout.path.as_os_str()
            || metadata.git_dir.as_os_str() != checkout.git_dir.as_os_str()
            || metadata.name != checkout.name
            || (matches!(grant, Grant::Standalone { .. }) && metadata.worktrees.len() != 1)
        {
            return Err(CHANGED.into());
        }
        // A direct registration follows its checkout across branch changes.
        // A discovery proof also binds HEAD text and needs a new review.
        if matches!(grant, Grant::Workspace { .. }) && checkout.scope.is_none() {
            checkout.branch = label;
        } else if label != checkout.branch {
            return Err(CHANGED.into());
        }
        let target = Target { checkout, grant };
        target.verify(&target.checkout.identity)?;
        Ok(Self {
            summary: Repository {
                id,
                name: target.checkout.name.clone(),
                branch: metadata.branch,
                head: metadata.head,
                identity: target.checkout.identity.clone(),
                available: true,
                reason: None,
            },
            target: Some(target),
        })
    }
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

impl ReadRequest {
    pub(crate) fn checked_scope(&self) -> Result<refs::Scope, String> {
        let fresh = self.mode == "page" && self.offset == 0;
        if !matches!(self.mode.as_str(), "page" | "window" | "oldest")
            || (self.mode == "oldest" && self.offset != 0)
            || self.offset >= 200_000
            || !self.offset.is_multiple_of(100)
            || self.snapshot.is_none() != fresh
            || self.snapshot.as_deref().is_some_and(|s| !digest(s))
        {
            return Err(INVALID.into());
        }
        // Named scopes are exact catalog keys. Core compares them byte for
        // byte and forwards only the corresponding verified commit IDs.
        let (kind, name) = match self.scope.as_str() {
            "HEAD" => ("head", None),
            "ALL" => ("all", None),
            name if name.len() <= 1024
                && ["refs/heads/", "refs/remotes/", "refs/tags/"]
                    .iter()
                    .any(|prefix| name.starts_with(prefix))
                && !name.chars().any(char::is_control) =>
            {
                ("ref", Some(name.to_owned()))
            }
            _ => return Err(INVALID.into()),
        };
        Ok(refs::Scope {
            kind: kind.into(),
            name,
            snapshot: self.snapshot.clone(),
        })
    }
}

pub(crate) fn make_page(
    request: ReadRequest,
    repo: &Repository,
    result: refs::RefPage,
) -> Result<Page, String> {
    let _phase = metrics::start(Kind::Parsing);
    if result.refs.len() > 4096 || result.commits.len() > 100 {
        return Err(LIMIT.into());
    }
    // A single-root walk must begin at its catalog tip. An unborn HEAD
    // legitimately has neither a tip nor a row. ALL has no single top row.
    if request.mode == "page" && request.offset == 0 && request.scope != "ALL" {
        let tip = if request.scope == "HEAD" {
            repo.head.as_ref()
        } else {
            Some(
                result
                    .refs
                    .iter()
                    .find(|entry| entry.name == request.scope)
                    .and_then(|entry| entry.tip.as_ref())
                    .ok_or(HISTORY)?,
            )
        };
        if result.commits.first().map(|row| &row.sha) != tip {
            return Err(HISTORY.into());
        }
    }
    let mut page = Page {
        repo: repo.id,
        identity: repo.identity.clone(),
        scope: request.scope,
        snapshot: result.snapshot,
        branch: repo.branch.clone(),
        head: repo.head.clone(),
        offset: request.offset,
        total: None,
        shallow: result.shallow,
        lanes: (request.offset == 0).then(Vec::new),
        commits: result.commits.into_iter().map(Into::into).collect(),
        next: result.next,
        next_sha: result.next_sha,
        next_parents: result.next_parents,
        refs: result.refs.into_iter().map(Into::into).collect(),
    };
    // A jump carries its seam and graph frontier inside the window, unlike
    // a sequential page. Do not discard the witness when resuming a jump.
    if let Some(window) = result.window {
        page.offset = window.offset;
        page.total = Some(window.total);
        page.lanes = Some(window.lanes);
        page.next_sha = window.next_sha;
        page.next_parents = window.next_parents;
    }
    if serde_json::to_vec(&page).map_err(|_| HISTORY)?.len() > 4 * 1024 * 1024 {
        return Err(LIMIT.into());
    }
    Ok(page)
}

#[cfg(test)]
mod tests;
