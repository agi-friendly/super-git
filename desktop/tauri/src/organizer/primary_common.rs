//! Shared presentation and read lifetime for two distinct grants.
//! The example and the direct picker never accept each other's tickets.
use super::STALE;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::{
    thread,
    time::{Duration, Instant},
};
use super_git_core::git::log::{
    self,
    catalog::{Primary, QuarantinedSlot},
    primary_page::Page,
};

pub(super) const TTL: Duration = Duration::from_secs(300);
pub(super) const EXPIRED: &str =
    "The review or page is no longer current. Reopen the main checkout.";

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Next,
    Previous,
    First,
    Oldest,
}

#[derive(Serialize)]
pub(super) struct Item {
    pub(super) id: usize,
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) branch: String,
    pub(super) head: String,
    pub(super) slots: Vec<QuarantinedSlot>,
}

pub(super) fn item(entry: &Primary) -> Item {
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
pub(super) struct Review {
    #[serde(rename = "remainingMs", skip_serializing_if = "Option::is_none")]
    pub(super) remaining_ms: Option<u64>,
    pub(super) item: Item,
    pub(super) token: String,
}

#[derive(Serialize)]
pub(super) struct Offer {
    pub(super) item: Item,
    #[serde(rename = "remainingMs")]
    pub(super) remaining_ms: u64,
    pub(super) token: String,
    pub(super) total: usize,
}

#[derive(Serialize)]
pub(super) struct Log {
    pub(super) mode: &'static str,
    pub(super) item: Item,
    pub(super) ticket: String,
    #[serde(rename = "remainingMs")]
    pub(super) remaining_ms: u64,
    pub(super) offset: usize,
    pub(super) total: Option<usize>,
    pub(super) more: bool,
    pub(super) commits: Vec<log::LogCommit>,
}

pub(super) struct Cursor {
    pub(super) offset: usize,
    pub(super) first: (String, Vec<String>),
    pub(super) next: Option<(String, Vec<String>)>,
}

impl Cursor {
    pub(super) fn from(page: &Page) -> Result<Self, String> {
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
    pub(super) fn destination(&self, direction: &Direction) -> Result<(usize, bool), String> {
        match direction {
            Direction::First => Ok((0, false)),
            Direction::Oldest => Ok((0, true)),
            Direction::Previous if self.offset >= 100 => Ok((self.offset - 100, false)),
            Direction::Next if self.next.is_some() => Ok((self.offset + 100, false)),
            _ => Err(EXPIRED.into()),
        }
    }
    pub(super) fn check(&self, direction: &Direction, after: &Self) -> Result<(), String> {
        let valid = match direction {
            Direction::Next => self.next.as_ref() == Some(&after.first),
            Direction::Previous => after.next.as_ref() == Some(&self.first),
            Direction::Oldest => after.next.is_none(),
            Direction::First => after.offset == 0,
        };
        valid.then_some(()).ok_or(STALE.into())
    }
}

// Only one owner holds the strong reference. Dropping it wakes the timer,
// which cannot keep the index alive or clear a later opening of the same tip.
pub(super) struct Expiring<T> {
    pub(super) value: Arc<Mutex<Option<T>>>,
    _wake: mpsc::Sender<()>,
}

impl<T: Send + 'static> Expiring<T> {
    pub(super) fn new(value: T, until: Instant) -> Result<Self, String> {
        let value = Arc::new(Mutex::new(Some(value)));
        let weak = Arc::downgrade(&value);
        let (wake, rx) = mpsc::channel();
        thread::Builder::new()
            .spawn(move || {
                if rx.recv_timeout(until.saturating_duration_since(Instant::now()))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    if let Some(current) = weak.upgrade() {
                        current.lock().unwrap_or_else(|err| err.into_inner()).take();
                    }
                }
            })
            .map_err(|_| STALE)?;
        Ok(Self { value, _wake: wake })
    }
}

// Share one budget across process launches. The existing cancellation
// flag stops the whole worker tree, including any Git still using scratch.
pub(super) fn bounded<T>(
    cancel: &AtomicBool,
    expires: Instant,
    work: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let until = expires.min(Instant::now() + Duration::from_secs(20));
    if cancel.load(Ordering::Acquire) || Instant::now() >= until {
        return Err(EXPIRED.into());
    }
    thread::scope(|scope| {
        let (wake, rx) = mpsc::channel::<()>();
        let watch = thread::Builder::new()
            .spawn_scoped(scope, move || {
                if rx.recv_timeout(until.saturating_duration_since(Instant::now()))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    cancel.store(true, Ordering::Release);
                }
            })
            .map_err(|_| STALE)?;
        let result = work();
        drop(wake);
        watch.join().map_err(|_| STALE)?;
        if cancel.load(Ordering::Acquire) || Instant::now() >= until {
            return Err(EXPIRED.into());
        }
        result
    })
}
