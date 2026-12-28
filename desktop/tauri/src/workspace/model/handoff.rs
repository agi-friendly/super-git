//! Explicit same-Mac copies of small direct profiles. Nothing from an
//! AppKit registry is itself a grant, approval or worker request.
use super::{exact, id_hash, simple, valid_reading, Checkout, Reading, Space, State};
use crate::changes::settings::require_local;
use crate::reader::{Page, ReadRequest};
use crate::worker::{self, Source};
use crate::workspace::{store::legacy::Closed, DraftRequest};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use super_git_core::git::log::read_member_generation;
use uuid::Uuid;

const INVALID: &str =
    "This AppKit session is unsupported or incomplete. Keep using the original profile.";
const STALE: &str =
    "Cannot match every checkout, branch, draft and reading. No copy was published.";
const TERMINAL: &str = "Run the copy command in an interactive terminal.";
const CANCEL: &str = "Copy cancelled. The original and other profiles are unchanged.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Session {
    manager: Manager,
    target: Location,
    space: Vec<String>,
    visits: Vec<Visit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ref_history: Option<Vec<History>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drafts: Option<Vec<Draft>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manager {
    version: u8,
    viewing: String,
    entries: Vec<Entry>,
    spaces: Vec<Layout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    active: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    location: Location,
    main: bool,
    available: bool,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Location {
    path: String,
    git_dir: String,
    name: String,
    branch: String,
    family: String,
    instance: String,
    member_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Layout {
    id: String,
    name: String,
    paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_viewed: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Visit {
    location: Location,
    selection: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct History {
    location: Location,
    current: Scope,
    bookmarks: [Bookmark; 1],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bookmark {
    scope: Scope,
    selection: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    kind: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    location: Location,
    head: String,
    message: String,
    files: Vec<Pick>,
}

// Parse only the old choices needed to give an exact exclusion count.
// No part of a pick may be used as a path or copied to a new profile.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    path: String,
    index: String,
    worktree: String,
    conflict: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    original: Option<String>,
}

impl Session {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let source: Self = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        // Derived structs also accept tuples. Require the exact JSON object
        // shapes from AppKit, including omitted rather than null optionals.
        if serde_json::to_value(&source).map_err(|_| INVALID)?
            != serde_json::from_slice::<serde_json::Value>(bytes).map_err(|_| INVALID)?
        {
            return Err(INVALID.into());
        }
        let entries = &source.manager.entries;
        let Some(first) = entries.first() else {
            return Err(INVALID.into());
        };
        if source.manager.version != 1
            || !first.main
            || entries.len() > 8
            || source.manager.spaces.len() > 32
            || source.visits.len() > entries.len()
            || source
                .ref_history
                .as_ref()
                .is_some_and(|h| h.len() > entries.len())
            || source.drafts.as_ref().is_some_and(|d| d.len() > 1)
        {
            return Err(INVALID.into());
        }
        let root = source.boundary()?;
        let common = Path::new(&first.location.path).join(".git");
        let mut paths = HashSet::new();
        for (id, entry) in entries.iter().enumerate() {
            let loc = &entry.location;
            let path = Path::new(&loc.path);
            let admin = Path::new(&loc.git_dir);
            if !entry.available
                || entry.main != (id == 0)
                || !paths.insert(path)
                || !exact(path)
                || !exact(admin)
                || !path.starts_with(root)
                || loc.path.len() > 4096
                || loc.git_dir.len() > 4096
                || (entry.main && admin != common)
                || (!entry.main && admin.parent() != Some(&common.join("worktrees")))
                || loc.family != first.location.family
                || loc.instance != first.location.instance
                || !id_hash(&loc.family)
                || !id_hash(&loc.instance)
                || !id_hash(&loc.member_id)
                || !simple(&loc.name, 1024)
                || !simple(&loc.branch, 4096)
            {
                return Err(INVALID.into());
            }
        }
        if !paths.contains(Path::new(&source.manager.viewing)) {
            return Err(INVALID.into());
        }
        source.manager.location(&source.target)?;
        Ok(source)
    }

    fn boundary(&self) -> Result<&Path, String> {
        Path::new(&self.manager.entries[0].location.path)
            .parent()
            .filter(|p| p.file_name().is_some())
            .ok_or(INVALID.into())
    }

    fn confirm_reads(&self, source: &Path) -> Result<(), String> {
        println!("Copy a closed AppKit workspace from {source:?} on this Mac.");
        println!(
            "Verify these direct checkouts, including linked metadata under {:?}.",
            self.boundary()?
        );
        for entry in &self.manager.entries {
            println!("  {:?}  ({:?})", entry.location.path, entry.location.branch);
        }
        println!("Only a complete matching family can be copied. No scan, tracking permission or Git writes.");
        confirm("VERIFY")
    }

    fn layout(&self, entries: Vec<Checkout>) -> Result<State, String> {
        let mut state = State::new();
        state.register(entries, None)?;
        state.revision = 1;
        let manager = &self.manager;
        state.tabs = manager.order(&self.space)?;
        state.viewing = Some(manager.path(&manager.viewing)?);
        state.target = Some(manager.location(&self.target)?);
        for place in &self.visits {
            state.recent.push(manager.location(&place.location)?);
        }
        for layout in &manager.spaces {
            let id = Uuid::try_parse(&layout.id).map_err(|_| INVALID)?;
            if id.hyphenated().to_string().to_ascii_uppercase() != layout.id {
                return Err(INVALID.into());
            }
            let space = Space {
                id: Uuid::new_v4().to_string(),
                name: layout.name.clone(),
                members: manager.order(&layout.paths)?,
                last_viewed: layout
                    .last_viewed
                    .as_deref()
                    .map(|p| manager.path(p))
                    .transpose()?,
            };
            if manager.active.as_ref() == Some(&layout.id) {
                state.active = Some(space.id.clone());
            }
            state.spaces.push(space);
        }
        let ids: HashSet<_> = manager.spaces.iter().map(|s| &s.id).collect();
        if ids.len() != manager.spaces.len() || manager.active.is_some() != state.active.is_some() {
            return Err(INVALID.into());
        }
        state.validate()?;
        Ok(state)
    }

    fn verify(&self) -> Result<(State, Vec<String>), String> {
        let boundary = self.boundary()?;
        let cancel = AtomicBool::new(false);
        for entry in &self.manager.entries {
            let loc = &entry.location;
            let path = Path::new(&loc.path);
            let admin = Path::new(&loc.git_dir);
            require_local(path)?;
            require_local(admin)?;
            if read_member_generation(path, admin).map_err(|_| STALE)? != loc.member_id {
                return Err(STALE.into());
            }
        }
        let main = Path::new(&self.manager.entries[0].location.path);
        let family = worker::family(main.into(), Some(boundary.into()), &cancel)?;
        if family.len() != self.manager.entries.len() {
            return Err(STALE.into());
        }
        let entries = self
            .manager
            .entries
            .iter()
            .map(|entry| {
                family
                    .iter()
                    .find(|checkout| entry.matches(checkout))
                    .cloned()
                    .ok_or(STALE)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut state = self.layout(entries.clone())?;
        // The same selected commit may occupy the same row on two tips.
        // Compare the actual HEAD snapshots across the consent boundary.
        let mut snapshots = Vec::new();
        let mut histories = HashSet::new();
        for history in self.ref_history.as_deref().unwrap_or_default() {
            let id = self.manager.location(&history.location)?;
            if !state.recent.contains(&id) || !histories.insert(id) {
                return Err(INVALID.into());
            }
        }
        for visit in &self.visits {
            let id = self.manager.location(&visit.location)?;
            let checkout = &entries[id];
            let source = Source::Member {
                id,
                checkout: Box::new(checkout.clone()),
                boundary: Some(boundary.into()),
            };
            let read = |scope: &str| -> Result<Page, String> {
                let page = worker::read(
                    &source,
                    &checkout.identity,
                    ReadRequest {
                        repo: id,
                        scope: scope.into(),
                        offset: 0,
                        snapshot: None,
                        mode: "page".into(),
                    },
                    &cancel,
                )?;
                if page.shallow
                    || page.identity != checkout.identity
                    || page.repo != id
                    || page.branch.as_ref() != Some(&checkout.branch)
                    || page.scope != scope
                {
                    return Err(STALE.into());
                }
                Ok(page)
            };
            let head = read("HEAD")?;
            snapshots.push(head.snapshot.clone());
            let member = state.members[id].as_mut().ok_or(INVALID)?;
            member.reading = Some(reading(&head, &visit.selection)?);
            if let Some(history) = self
                .ref_history
                .iter()
                .flatten()
                .find(|h| h.location == visit.location)
            {
                let bookmark = &history.bookmarks[0];
                let scope = &history.current;
                if scope.kind != "ref"
                    || scope.snapshot.is_some()
                    || bookmark.scope.kind != "ref"
                    || scope.name != bookmark.scope.name
                {
                    return Err(INVALID.into());
                }
                // Resolve from the freshly verified catalog, never from a
                // saved rev expression, and reject a moved named history.
                let found = head
                    .refs
                    .iter()
                    .find(|r| r.name == scope.name && r.tip.is_some())
                    .ok_or(STALE)?;
                let named = read(&found.name)?;
                if named.head != head.head
                    || bookmark.scope.snapshot.as_ref() != Some(&named.snapshot)
                {
                    return Err(STALE.into());
                }
                let current = reading(&named, &bookmark.selection)?;
                member
                    .other_scopes
                    .push(member.reading.replace(current).ok_or(INVALID)?);
            }
        }
        if let Some(draft) = self.drafts.as_ref().and_then(|d| d.first()) {
            if draft.location != self.target {
                return Err(INVALID.into());
            }
            let id = self.manager.location(&self.target)?;
            let source = Source::Member {
                id,
                checkout: Box::new(entries[id].clone()),
                boundary: Some(boundary.into()),
            };
            let repos = worker::catalog(&source, &cancel)?;
            let [pin] = repos.as_slice() else {
                return Err(STALE.into());
            };
            if pin.head.as_ref() != Some(&draft.head)
                || pin.branch.as_ref() != Some(&self.target.branch)
            {
                return Err(STALE.into());
            }
            let edit = state.draft(Some(pin), DraftRequest::Open {})?;
            state.draft(
                Some(pin),
                DraftRequest::Save {
                    token: edit.token,
                    message: draft.message.clone(),
                },
            )?;
        }
        state.validate()?;
        worker::verify(None, &entries, Some(boundary), &cancel)?;
        Ok((state, snapshots))
    }
}

impl Entry {
    fn matches(&self, checkout: &Checkout) -> bool {
        let loc = &self.location;
        self.main == checkout.main
            && checkout.scope.is_none()
            && checkout.path.to_str() == Some(&loc.path)
            && checkout.git_dir.to_str() == Some(&loc.git_dir)
            && checkout.member_id == loc.member_id
            && checkout.instance == loc.instance
            && checkout.family == loc.family
            && checkout.name == loc.name
            && checkout.branch == loc.branch
    }
}

impl Manager {
    fn path(&self, path: &str) -> Result<usize, String> {
        self.entries
            .iter()
            .position(|e| e.location.path == path)
            .ok_or(INVALID.into())
    }

    fn location(&self, location: &Location) -> Result<usize, String> {
        self.entries
            .iter()
            .position(|e| e.location == *location)
            .ok_or(INVALID.into())
    }

    fn order(&self, paths: &[String]) -> Result<Vec<usize>, String> {
        paths.iter().map(|p| self.path(p)).collect()
    }
}

fn reading(page: &Page, selected: &str) -> Result<Reading, String> {
    let offset = page
        .commits
        .iter()
        .position(|row| row.sha == selected)
        .ok_or(STALE)?;
    let reading = Reading {
        scope: page.scope.clone(),
        sha: selected.into(),
        offset,
        first: 0,
        pixel: 0.0,
    };
    valid_reading(&reading)
        .then_some(reading)
        .ok_or(STALE.into())
}

fn confirm(action: &str) -> Result<(), String> {
    // Distinct one-shot phrases prevent pasted or buffered lines approving
    // the next stage before its review. No renderer command can reach here.
    let phrase = format!("{action} {}", &Uuid::new_v4().to_string()[..6]);
    print!("Type {phrase} to continue, or press Return to cancel: ");
    io::stdout().flush().map_err(|_| TERMINAL)?;
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(64)
        .read_line(&mut line)
        .map_err(|_| TERMINAL)?;
    if line != format!("{phrase}\n") {
        return Err(CANCEL.into());
    }
    Ok(())
}

pub(crate) fn copy(source: &Path, base: &Path) -> Result<(), String> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(TERMINAL.into());
    }
    let closed = Closed::open(source, base)?;
    let old = Session::parse(closed.bytes())?;
    old.confirm_reads(source)?;
    closed.recheck()?;
    let (plan, snapshots) = old.verify()?;
    let draft = old.drafts.as_ref().and_then(|d| d.first());
    println!(
        "Verified {} worktrees, {} tabs, {} spaces and {} draft messages.",
        plan.members.len(),
        plan.tabs.len(),
        plan.spaces.len(),
        usize::from(draft.is_some())
    );
    println!(
        "Work Target: {:?}\nViewing: {:?}",
        old.target.path, old.manager.viewing
    );
    println!(
        "File choices left in AppKit: {}. No approval transfers. Review files again.",
        draft.map_or(0, |d| d.files.len())
    );
    println!("Save to a separate new Organizer profile under {base:?}. The original remains available for rollback.");
    confirm("COPY")?;
    closed.recheck()?;
    let (current, rechecked) = old.verify()?;
    if snapshots != rechecked
        || current
            .members
            .iter()
            .zip(&plan.members)
            .any(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => {
                    a.checkout != b.checkout
                        || a.reading != b.reading
                        || a.other_scopes != b.other_scopes
                }
                _ => true,
            })
    {
        return Err(STALE.into());
    }
    let id = closed.publish(plan)?;
    println!("Copy verified. Reopen with Organizer.command --copied {id}");
    Ok(())
}
