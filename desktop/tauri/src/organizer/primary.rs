//! A separate native catalog of primary-only grants. A grant never becomes
//! a Workspace Member, a log-row ticket, a working target or a family root.
mod resident;
use super::{proposal, Organizer, Prepared, Response, State, BUSY, INVALID, STALE};
use crate::{changes::settings, worker};
use resident::Resident;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use super_git_core::git::log::{
    self,
    catalog::{inspect_primary, Primary, QuarantinedSlot, TagTip},
    primary_page::{self, Page},
};
use uuid::Uuid;

const UNAVAILABLE: &str = "Cannot verify the main checkout or fit the store within its limits (128 MiB, 200,000 objects). No history was opened.";
const EXPIRED: &str = "The review or page is no longer current. Reopen the main checkout.";
const EXAMPLE_HEAD: &str = "d495503433db9477516a7a0fa83de722e4e5ec73";
const LARGE_HEAD: &str = "f39815fc6880ee37c6930b3ccdf299630a339ab8";
const REMOTE_TIP: &str = "55cca8320c68f3f1d31de03527d69fe237abc40b";
const LARGE_COUNT: usize = 10_100;
const TTL: Duration = Duration::from_secs(300);

fn example(base: &Path, check: bool) -> Result<(), String> {
    let expected = if check {
        "practice-check-"
    } else {
        "practice-v1"
    };
    let name = base.file_name().and_then(|v| v.to_str()).ok_or(INVALID)?;
    if !base.is_absolute()
        || (!check && name != expected && !name.starts_with("practice-v1-"))
        || !base.parent().is_some_and(|p| {
            p.ends_with("primary-refs/organizer/v1")
                || p.ends_with("primary-refs-large/organizer/v1")
        })
        || !name.starts_with(expected)
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || base.components().collect::<PathBuf>().as_os_str() != base.as_os_str()
    {
        return Err(INVALID.into());
    }
    settings::require_local(base)?;
    let meta = std::fs::symlink_metadata(base).map_err(|_| INVALID)?;
    use std::os::unix::fs::MetadataExt;
    // The trusted broker checks the full example digest. Require its
    // private, non-redirected marker even before opening the profile.
    let seal = std::fs::symlink_metadata(base.join("examples.sha256")).map_err(|_| INVALID)?;
    if meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
        || !seal.is_file()
        || seal.uid() != meta.uid()
        || seal.nlink() != 1
        || seal.mode() & 0o077 != 0
        || seal.len() != 64
    {
        return Err(INVALID.into());
    }
    Ok(())
}

pub(crate) fn check_launch(profile: &Path, check: bool) -> Result<(), String> {
    let base = profile.parent().ok_or(INVALID)?;
    example(base, check)?;
    let home = base.join("home");
    if profile.as_os_str() != base.join("profile").as_os_str()
        || std::env::current_dir().map_err(|_| INVALID)?.as_os_str() != home.as_os_str()
        || ["HOME", "TMPDIR", "XDG_CONFIG_HOME"]
            .iter()
            .any(|name| std::env::var_os(name).as_deref() != Some(home.as_os_str()))
    {
        return Err(INVALID.into());
    }
    settings::require_local(&home)?;
    settings::require_local(profile)
}

fn sample_slots() -> Vec<QuarantinedSlot> {
    ["absent", "active", "offline", "opaque"]
        .into_iter()
        .map(|name| QuarantinedSlot {
            name: name.to_owned(),
            locked: name == "offline",
        })
        .collect()
}

// Each broker profile has a known, independent Git oracle. Non-HEAD
// object IDs can participate in integrity checks only, never a walk.
fn large_example(path: &Path) -> bool {
    path.ancestors()
        .nth(3)
        .is_some_and(|p| p.ends_with("primary-refs-large/organizer/v1"))
}

fn sample_tips(large: bool) -> (&'static str, &'static str, &'static str) {
    if large {
        (
            LARGE_HEAD,
            "05dcacfc65ae122d30f8c4607f55714aedd3d47e",
            "207f062895905eb89c6c5ee6dde237e4f9f2ee26",
        )
    } else {
        (
            EXAMPLE_HEAD,
            "bb8c16d72cda42738e526fbe2686bc9510fbdfdc",
            "628080d679fa0860de84241da1bbb4b1a29aaa80",
        )
    }
}

fn sample_tags(large: bool, packed: bool) -> Vec<TagTip> {
    let (head, second, tag) = sample_tips(large);
    vec![
        TagTip {
            oid: tag.into(),
            peeled: packed.then(|| second.into()),
            packed,
        },
        TagTip {
            oid: head.into(),
            peeled: None,
            packed,
        },
    ]
}

fn matches_example(entry: &Primary, path: &Path) -> bool {
    let large = large_example(path);
    let (head, second, _) = sample_tips(large);
    let mut required = [REMOTE_TIP, head, second];
    required.sort_unstable();
    let [annotation, light] = entry.tags.as_slice() else {
        return false;
    };
    let tags = sample_tags(large, annotation.packed);

    let digest = |field: &str, prefix: &str| {
        field.strip_prefix(prefix).is_some_and(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    };
    entry.path.as_os_str() == path.as_os_str()
        && entry.git_dir.as_os_str() == path.join(".git").as_os_str()
        && entry.name == "Atlas"
        && entry.branch == "main"
        && entry.head == head
        && entry.slots == sample_slots()
        && entry.refs == required
        && annotation == &tags[0]
        && light.oid == head
        && light.peeled.is_none()
        && digest(&entry.proof, "v3:")
        && [&entry.family, &entry.instance, &entry.member_id]
            .into_iter()
            .all(|s| digest(s, "sha256:"))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Query {
    expected: Option<Primary>,
    offset: usize,
    oldest: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read {
    grant: Primary,
    page: Page,
}

// The dedicated child has its own empty HOME. Its only Git commands run
// inside a private bare object copy, with no live worktree configuration.
fn authorize(path: &Path, expected: Option<&Primary>) -> Result<(), String> {
    let scratch = std::env::current_dir().map_err(|_| INVALID)?;
    let home = scratch.parent().ok_or(INVALID)?;
    let base = home.parent().ok_or(INVALID)?;
    if !scratch
        .file_name()
        .is_some_and(|v| v.to_string_lossy().starts_with("sg-history-"))
        || home.file_name() != Some("home".as_ref())
        || ["HOME", "TMPDIR", "XDG_CONFIG_HOME"]
            .iter()
            .any(|k| std::env::var_os(k).as_deref() != Some(scratch.as_os_str()))
        || path.as_os_str() != base.join("repos/Atlas").as_os_str()
    {
        return Err(INVALID.into());
    }
    example(
        base,
        base.file_name()
            .is_some_and(|v| v.to_string_lossy().starts_with("practice-check-")),
    )?;
    settings::require_local(&scratch)?;
    settings::require_local(path)?;
    settings::require_local(&path.join(".git"))?;
    if let Some(expected) = expected {
        if !matches_example(expected, path)
            || log::read_member_generation(path, &expected.git_dir).map_err(|_| UNAVAILABLE)?
                != expected.member_id
        {
            return Err(UNAVAILABLE.into());
        }
    }
    Ok(())
}

// Only the private worker speaks this protocol. A proof request accepts
// the original grant, never a previously returned witness or a row buffer.
pub(crate) fn seed(path: &Path, grant: &Primary) -> Result<primary_page::Seed, String> {
    authorize(path, Some(grant))?;
    primary_page::build_index(grant).map_err(|_| UNAVAILABLE.to_owned())
}

pub(crate) fn proof(path: &Path, grant: &Primary) -> Result<primary_page::Witness, String> {
    authorize(path, Some(grant))?;
    primary_page::observe(grant).map_err(|_| UNAVAILABLE.to_owned())
}

pub(crate) fn read(path: &Path, query: Query) -> Result<Read, String> {
    if query.expected.is_none() && (query.offset != 0 || query.oldest) {
        return Err(INVALID.into());
    }
    authorize(path, query.expected.as_ref())?;
    let grant = match query.expected {
        Some(saved) => saved,
        None => inspect_primary(path).map_err(|_| UNAVAILABLE)?,
    };
    if !matches_example(&grant, path) {
        return Err(UNAVAILABLE.into());
    }
    let page = primary_page::read(&grant, query.offset, query.oldest).map_err(|_| UNAVAILABLE)?;
    Ok(Read { grant, page })
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    List {},
    Pick {},
    Register {
        token: String,
    },
    Open {
        id: usize,
    },
    Paged {
        token: String,
    },
    Page {
        ticket: String,
        direction: Direction,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Next,
    Previous,
    First,
    Oldest,
}

#[derive(Serialize)]
struct Item {
    id: usize,
    name: String,
    path: PathBuf,
    branch: String,
    head: String,
    slots: Vec<QuarantinedSlot>,
}

fn item(entry: &Primary) -> Item {
    Item {
        id: 0,
        name: entry.name.clone(),
        path: entry.path.clone(),
        branch: entry.branch.clone(),
        head: entry.head.clone(),
        slots: entry.slots.clone(),
    }
}

#[derive(Serialize)]
struct Review {
    item: Item,
    token: String,
}

#[derive(Serialize)]
struct Offer {
    item: Item,
    #[serde(rename = "remainingMs")]
    remaining_ms: u64,
    token: String,
    total: usize,
}

#[derive(Serialize)]
struct Log {
    mode: &'static str,
    item: Item,
    ticket: String,
    #[serde(rename = "remainingMs")]
    remaining_ms: u64,
    offset: usize,
    total: Option<usize>,
    more: bool,
    commits: Vec<log::LogCommit>,
}

#[derive(Serialize)]
pub(super) struct Display {
    saved: Vec<Item>,
    review: Option<Review>,
    offer: Option<Offer>,
    log: Option<Log>,
}

struct Cursor {
    offset: usize,
    first: (String, Vec<String>),
    next: Option<(String, Vec<String>)>,
}

impl Cursor {
    fn from(page: &Page) -> Result<Self, String> {
        let first = page.commits.first().ok_or(STALE)?;
        let next = match (page.next, &page.next_sha, &page.next_parents) {
            (None, None, None) => None,
            (Some(offset), Some(sha), Some(parents))
                if offset == page.offset + 100 && page.commits.len() == 100 =>
            {
                Some((sha.clone(), parents.clone()))
            }
            _ => return Err(STALE.into()),
        };
        Ok(Self {
            offset: page.offset,
            first: (first.sha.clone(), first.parents.clone()),
            next,
        })
    }
    fn destination(&self, direction: &Direction) -> Result<(usize, bool), String> {
        match direction {
            Direction::First => Ok((0, false)),
            Direction::Oldest => Ok((0, true)),
            Direction::Previous if self.offset >= 100 => Ok((self.offset - 100, false)),
            Direction::Next if self.next.is_some() => Ok((self.offset + 100, false)),
            _ => Err(EXPIRED.into()),
        }
    }
    fn check(&self, direction: &Direction, after: &Self) -> Result<(), String> {
        let valid = match direction {
            Direction::Next => self.next.as_ref() == Some(&after.first),
            Direction::Previous => after.next.as_ref() == Some(&self.first),
            Direction::Oldest => after.next.is_none(),
            Direction::First => after.offset == 0,
        };
        valid.then_some(()).ok_or(STALE.into())
    }
}

// Single use, window-local. Reset and dismiss revoke every kind. No token
// crosses into the saved profile, a normal viewer or the Git process.
pub(super) struct Pending {
    token: String,
    grant: Primary,
    purpose: Purpose,
    expires: Instant,
}

enum Purpose {
    Register,
    Offer(Box<Resident>),
    Page(Cursor, Box<Resident>),
}

impl Pending {
    fn consume(self, token: &str) -> Result<Self, String> {
        if self.token != token || self.expires <= Instant::now() {
            return Err(EXPIRED.into());
        }
        Ok(self)
    }
}

pub(super) enum PreparedRead {
    List,
    Review(Primary),
    Register(Primary, Instant),
    Offer(Primary, Box<Resident>),
    Page(Read, Box<Resident>),
}

impl Organizer {
    pub(crate) fn primary_large(&self) -> bool {
        self.examples
            .as_ref()
            .is_some_and(|p| large_example(&p.join("Atlas")))
    }

    pub(crate) fn check_primary_profile(&self) -> Result<(), String> {
        let path = self.examples.as_ref().ok_or(INVALID)?.join("Atlas");
        if self
            .lock()?
            .model
            .primary_logs()?
            .iter()
            .any(|g| !matches_example(g, &path))
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    pub(super) fn prepare_primary(
        &self,
        action: &Action,
        cancel: &AtomicBool,
        owner: &str,
    ) -> Result<Prepared, String> {
        let (prior, saved, profile, revision) = {
            let mut state = self.lock()?;
            if cancel.load(Ordering::Acquire) {
                return Err(STALE.into());
            }
            (
                state.primary.take(),
                state.model.primary_logs()?.first().cloned(),
                state.model.verified_generation()?.to_owned(),
                state.model.snapshot().revision,
            )
        };
        self.check_primary_profile()?;
        let root = self.examples.as_ref().ok_or(INVALID)?.join("Atlas");
        // Review and registration prove the whole store independently.
        // Only an explicit Open can build and retain a history index.
        let review = |expected: Option<Primary>| {
            let read = worker::primary_log(
                root.clone(),
                Query {
                    expected: expected.clone(),
                    offset: 0,
                    oldest: false,
                },
                cancel,
            )?;
            if !matches_example(&read.grant, &root)
                || expected.is_some_and(|e| e != read.grant)
                || read.page.offset != 0
                || read.page.total.is_some()
                || read.page.commits.len() != 100
                || read.page.commits[0].sha != read.grant.head
            {
                return Err(UNAVAILABLE.to_owned());
            }
            Ok(read.grant)
        };
        let outcome = match action {
            Action::List {} => PreparedRead::List,
            Action::Pick {} if saved.is_none() => {
                let selected = {
                    let _pick = self.picker.try_lock().map_err(|_| BUSY)?;
                    proposal::choose(false)?
                };
                if let Some(path) = selected {
                    if path.as_os_str() != root.as_os_str() {
                        return Err(INVALID.into());
                    }
                    PreparedRead::Review(review(None)?)
                } else {
                    PreparedRead::List
                }
            }
            Action::Register { token } if saved.is_none() => {
                let approval = prior.ok_or(EXPIRED)?.consume(token)?;
                if !matches!(approval.purpose, Purpose::Register) {
                    return Err(EXPIRED.into());
                }
                PreparedRead::Register(review(Some(approval.grant))?, approval.expires)
            }
            Action::Open { id: 0 } => {
                drop(prior);
                let grant = saved.ok_or(STALE)?;
                if large_example(&root) {
                    // Only a separately verified count can offer paged reading.
                    // Never retry a failed index, integrity or access check.
                    let session = Resident::offer(&grant, owner, profile, revision, cancel)?;
                    PreparedRead::Offer(grant, Box::new(session))
                } else {
                    let (session, page) = Resident::open(&grant, owner, profile, revision, cancel)?;
                    PreparedRead::Page(Read { grant, page }, Box::new(session))
                }
            }
            Action::Paged { token } => {
                let prior = prior.ok_or(EXPIRED)?.consume(token)?;
                let Purpose::Offer(session) = prior.purpose else {
                    return Err(EXPIRED.into());
                };
                if saved.as_ref() != Some(&prior.grant) || !large_example(&root) {
                    return Err(STALE.into());
                }
                session.check(owner, &profile, revision)?;
                let grant = prior.grant;
                let page = resident::bounded(cancel, session.expires, || {
                    session.page(&grant, 0, false, cancel)
                })?;
                PreparedRead::Page(Read { grant, page }, session)
            }
            Action::Page { ticket, direction } => {
                let prior = prior.ok_or(EXPIRED)?.consume(ticket)?;
                if saved.as_ref() != Some(&prior.grant) {
                    return Err(STALE.into());
                }
                let Purpose::Page(cursor, session) = prior.purpose else {
                    return Err(EXPIRED.into());
                };
                session.check(owner, &profile, revision)?;
                let (offset, oldest) = cursor.destination(direction)?;
                let grant = prior.grant;
                let page = resident::bounded(cancel, session.expires, || {
                    session.page(&grant, offset, oldest, cancel)
                })?;
                cursor.check(direction, &Cursor::from(&page)?)?;
                PreparedRead::Page(Read { grant, page }, session)
            }
            _ => return Err(STALE.into()),
        };
        Ok(Prepared::Primary(Box::new(outcome)))
    }
}

pub(super) fn publish(
    state: &mut State,
    owner: &str,
    result: PreparedRead,
) -> Result<Response, String> {
    let mut display = Display {
        saved: Vec::new(),
        review: None,
        offer: None,
        log: None,
    };
    state.model.primary_logs()?;
    let mut next = None;
    let token = Uuid::new_v4().to_string();
    let expires = Instant::now() + TTL;
    match result {
        PreparedRead::List => (),
        PreparedRead::Register(grant, until) => {
            if until <= Instant::now() {
                return Err(EXPIRED.into());
            }
            state.model.register_primary(grant)?;
        }
        PreparedRead::Review(grant) => {
            display.review = Some(Review {
                item: item(&grant),
                token: token.clone(),
            });
            next = Some(Pending {
                token,
                grant,
                purpose: Purpose::Register,
                expires,
            });
        }
        PreparedRead::Offer(grant, session) => {
            session.check(
                owner,
                state.model.verified_generation()?,
                state.model.snapshot().revision,
            )?;
            if state.model.primary_logs()?.first() != Some(&grant) {
                return Err(STALE.into());
            }
            let total = session.paged_count().ok_or(STALE)?;
            let remaining_ms = session
                .expires
                .saturating_duration_since(Instant::now())
                .as_millis() as u64;
            if remaining_ms == 0 {
                return Err(EXPIRED.into());
            }
            display.offer = Some(Offer {
                remaining_ms,
                item: item(&grant),
                token: token.clone(),
                total,
            });
            next = Some(Pending {
                token,
                grant,
                expires: session.expires,
                purpose: Purpose::Offer(session),
            });
        }
        PreparedRead::Page(Read { grant, page }, session) => {
            session.check(
                owner,
                state.model.verified_generation()?,
                state.model.snapshot().revision,
            )?;
            let expires = session.expires;
            let remaining_ms = expires
                .saturating_duration_since(Instant::now())
                .as_millis() as u64;
            if remaining_ms == 0 || state.model.primary_logs()?.first() != Some(&grant) {
                return Err(EXPIRED.into());
            }
            let cursor = Cursor::from(&page)?;
            display.log = Some(Log {
                mode: if session.paged_count().is_some() {
                    "paged"
                } else {
                    "indexed"
                },
                item: item(&grant),
                ticket: token.clone(),
                remaining_ms,
                offset: page.offset,
                total: page.total,
                more: page.next.is_some(),
                commits: page.commits,
            });
            next = Some(Pending {
                token,
                grant,
                purpose: Purpose::Page(cursor, session),
                expires,
            });
        }
    }
    display.saved = state.model.primary_logs()?.iter().map(item).collect();
    // A failed final profile check must drop an unpublished index immediately.
    if next.as_ref().is_some_and(|p| p.expires <= Instant::now()) {
        return Err(EXPIRED.into());
    }
    state.primary = next;
    Ok(Response {
        workspace: state.model.snapshot(),
        proposal: None,
        primary: Some(display),
    })
}

#[cfg(test)]
mod tests;
