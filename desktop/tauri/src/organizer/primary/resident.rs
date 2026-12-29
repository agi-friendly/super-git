//! The parent owns only a short-lived log projection. Disk checks always
//! run in fresh children. No private object store or worker survives a call.
use super::*;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

const CHANGED: &str = "The source or session changed. Choose Open HEAD to verify it again.";
const INDEX_LIMIT: &str =
    "Could not verify the history or fit it within 10,000 rows and 4 MiB. No rows retained.";

// Only one owner holds the strong reference. Dropping it wakes the timer,
// which cannot keep the index alive or clear a later opening of the same tip.
struct Expiring<T> {
    value: Arc<Mutex<Option<T>>>,
    _wake: mpsc::Sender<()>,
}

impl<T: Send + 'static> Expiring<T> {
    fn new(value: T, until: Instant) -> Result<Self, String> {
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
            .map_err(|_| CHANGED)?;
        Ok(Self { value, _wake: wake })
    }
}

pub(in crate::organizer) struct Resident {
    binding: Binding,
    pub(super) expires: Instant,
    history: History,
}

enum History {
    Indexed(Expiring<primary_page::Index>),
    // A paged session retains no log or object copy. Even a repack
    // requires a new offer, despite an unchanged checkout and tip.
    Paged {
        total: usize,
        source: primary_page::Witness,
    },
}

struct Binding {
    owner: String,
    profile: String,
    revision: u64,
}

impl Binding {
    fn check(&self, owner: &str, profile: &str, revision: u64) -> Result<(), String> {
        if owner != self.owner || profile != self.profile || revision != self.revision {
            return Err(CHANGED.into());
        }
        Ok(())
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
            .map_err(|_| CHANGED)?;
        let result = work();
        drop(wake);
        watch.join().map_err(|_| CHANGED)?;
        if cancel.load(Ordering::Acquire) || Instant::now() >= until {
            return Err(EXPIRED.into());
        }
        result
    })
}

impl Resident {
    pub(super) fn open(
        grant: &Primary,
        owner: &str,
        profile: String,
        revision: u64,
        cancel: &AtomicBool,
    ) -> Result<(Self, Page), String> {
        let expires = Instant::now() + TTL;
        bounded(cancel, expires, || {
            let seed = worker::primary_seed(grant, cancel).map_err(|_| INDEX_LIMIT)?;
            let index = seed.bind(grant).map_err(|_| INDEX_LIMIT)?;
            if index.len() != 1000 || owner.is_empty() || profile.is_empty() {
                return Err(CHANGED.into());
            }
            let session = Self {
                binding: Binding {
                    owner: owner.into(),
                    profile,
                    revision,
                },
                expires,
                history: History::Indexed(Expiring::new(index, expires)?),
            };
            let page = session.page(grant, 0, false, cancel)?;
            Ok((session, page))
        })
    }

    pub(super) fn offer(
        grant: &Primary,
        owner: &str,
        profile: String,
        revision: u64,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        if !large_example(&grant.path) || owner.is_empty() || profile.is_empty() {
            return Err(CHANGED.into());
        }
        let expires = Instant::now() + TTL;
        bounded(cancel, expires, || {
            let source = worker::primary_proof(grant, cancel)?;
            // Establish the true length with a complete private read. No
            // integrity error or generic index refusal can issue an offer.
            let page = full_page(grant, 0, true, &source, cancel)?;
            let total = page
                .total
                .filter(|n| *n == LARGE_COUNT && *n > 10_000)
                .ok_or(CHANGED)?;
            Ok(Self {
                binding: Binding {
                    owner: owner.into(),
                    profile,
                    revision,
                },
                expires,
                history: History::Paged { total, source },
            })
        })
    }

    pub(super) fn paged_count(&self) -> Option<usize> {
        match &self.history {
            History::Indexed(_) => None,
            History::Paged { total, .. } => Some(*total),
        }
    }

    pub(super) fn check(&self, owner: &str, profile: &str, revision: u64) -> Result<(), String> {
        self.binding.check(owner, profile, revision)?;
        if Instant::now() >= self.expires {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn page(
        &self,
        grant: &Primary,
        offset: usize,
        oldest: bool,
        cancel: &AtomicBool,
    ) -> Result<Page, String> {
        if cancel.load(Ordering::Acquire) || Instant::now() >= self.expires {
            return Err(EXPIRED.into());
        }
        let index = match &self.history {
            History::Paged { source, .. } => {
                if &worker::primary_proof(grant, cancel)? != source {
                    return Err(CHANGED.into());
                }
                return full_page(grant, offset, oldest, source, cancel);
            }
            History::Indexed(index) => index,
        };
        let slot = index.value.lock().map_err(|_| CHANGED)?;
        let index = slot.as_ref().ok_or(EXPIRED)?;
        let page = index
            .with_proofs(grant, offset, oldest, || {
                if cancel.load(Ordering::Acquire) || Instant::now() >= self.expires {
                    return Err(std::io::Error::other(CHANGED).into());
                }
                worker::primary_proof(grant, cancel)
                    .map_err(|_| std::io::Error::other(CHANGED).into())
            })
            .map_err(|_| CHANGED)?;
        // The packaged role remains bound to the fixed 1k example.
        if page.offset != if oldest { 900 } else { offset }
            || page.commits.len() != 100
            || (oldest && page.total != Some(1000))
            || (page.offset == 0 && page.commits[0].sha != grant.head)
            || page.commits.iter().any(|row| row.sha == REMOTE_TIP)
        {
            return Err(CHANGED.into());
        }
        Ok(page)
    }
}

// This is intentionally the existing full verification path. Only HEAD
// supplies the walk. Tag objects and tracking tips are integrity inputs.
fn full_page(
    grant: &Primary,
    offset: usize,
    oldest: bool,
    source: &primary_page::Witness,
    cancel: &AtomicBool,
) -> Result<Page, String> {
    if !large_example(&grant.path) || cancel.load(Ordering::Acquire) {
        return Err(CHANGED.into());
    }
    let Read {
        grant: observed,
        mut page,
    } = worker::primary_log(
        grant.path.clone(),
        Query {
            expected: Some(grant.clone()),
            offset,
            oldest,
        },
        cancel,
    )?;
    let expected = if oldest { LARGE_COUNT - 100 } else { offset };
    if observed != *grant
        || page.offset != expected
        || expected >= LARGE_COUNT
        || page.total != oldest.then_some(LARGE_COUNT)
        || page.commits.len() != 100
        || (expected == 0 && page.commits[0].sha != grant.head)
        || page.next != (expected + 100 < LARGE_COUNT).then_some(expected + 100)
        || page.commits.iter().any(|row| row.sha == REMOTE_TIP)
        || &worker::primary_proof(grant, cancel)? != source
    {
        return Err(CHANGED.into());
    }
    page.total = Some(LARGE_COUNT);
    Ok(page)
}

#[cfg(test)]
mod tests;
