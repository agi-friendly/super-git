//! Synthetic-only, single-member history. The native choice supplies BOTH
//! paths. A roster label alone can never be converted into a location.
use super::super::catalog::{inspect_partial, Partial};
use super::*;
use std::cell::Cell;
use std::sync::Arc;

mod fixture;
#[cfg(feature = "partial-practice")]
pub mod sample;
#[cfg(test)]
mod tests;

const REVIEW_TTL: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Owner {
    identity: Arc<()>,
    generation: Cell<u64>,
}

struct Review {
    owner: Arc<()>,
    generation: u64,
    expires: Instant,
    boundary: PathBuf,
    held: File,
    grant: Partial,
}

// No IPC representation, persistence, or conversion to a family or writer.
// Consuming the cursor also consumes the right to publish on any failure.
struct Cursor {
    review: Review,
    store: Witness,
    offset: usize,
    first: String,
    parents: Option<Vec<String>>,
    count: Option<usize>,
}

impl Owner {
    fn invalidate(&self) {
        // A retained review must never be valid for a newly created owner.
        self.generation.set(
            self.generation
                .get()
                .checked_add(1)
                .expect("selection generation exhausted"),
        );
    }

    fn review(
        &self,
        fixture: &fixture::Fixture,
        selected: &Path,
        slot: Option<&str>,
    ) -> Result<Review> {
        self.invalidate();
        let expires = Instant::now() + REVIEW_TTL;
        let boundary = fixture.root();
        // Neither a selected path nor a gitfile can redefine the synthetic
        // sandbox. Only direct checkouts under its private groups qualify.
        if boundary.parent() != Some(std::env::temp_dir().canonicalize()?.as_path())
            || [&fixture.main, selected]
                .iter()
                .any(|path| path.parent().and_then(Path::parent) != Some(&boundary))
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        let held = directory(&boundary)?;
        let root = held.metadata()?;
        if root.mode() & 0o077 != 0 || directory(&fixture.main)?.metadata()?.dev() != root.dev() {
            return Err(invalid(UNAVAILABLE).into());
        }
        let grant = inspect_partial(&fixture.main, selected, slot).map_err(invalid)?;
        Ok(Review {
            owner: Arc::clone(&self.identity),
            generation: self.generation.get(),
            expires,
            boundary,
            held,
            grant,
        })
    }
}

impl Review {
    fn current(&self, caller: &Owner) -> Result<()> {
        check(self.expires)?;
        if !Arc::ptr_eq(&self.owner, &caller.identity) || self.generation != caller.generation.get()
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        let held = self.held.metadata()?;
        let live = directory(&self.boundary)?.metadata()?;
        if live.mode() & 0o077 != 0 || (live.dev(), live.ino()) != (held.dev(), held.ino()) {
            return Err(invalid(UNAVAILABLE).into());
        }
        Ok(())
    }

    fn verify(&self, caller: &Owner) -> Result<()> {
        self.current(caller)?;
        let g = &self.grant;
        if inspect_partial(&g.primary.path, &g.selected, g.slot.as_deref()).map_err(invalid)? != *g
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        self.current(caller)
    }

    // A synthetic decision, never a renderer-supplied approval. Review
    // alone may inspect markers but cannot start a history subprocess.
    fn decide(self, caller: &Owner, allow: bool) -> Result<Cursor> {
        if !allow {
            return Err(invalid(UNAVAILABLE).into());
        }
        self.verify(caller)?;
        let store = observe(&self.grant.primary)?;
        self.verify(caller)?;
        Ok(Cursor {
            first: self.grant.head.clone(),
            review: self,
            store,
            offset: 0,
            parents: None,
            count: None,
        })
    }
}

impl Cursor {
    fn verify(&self, caller: &Owner) -> Result<()> {
        self.review.verify(caller)?;
        if observe(&self.review.grant.primary)? != self.store {
            return Err(invalid(UNAVAILABLE).into());
        }
        self.review.verify(caller)
    }

    fn read(
        mut self,
        caller: &Owner,
        before_publish: impl FnOnce(),
    ) -> Result<(Page, Option<Self>)> {
        self.verify(caller)?;
        let grant = &self.review.grant;
        // Keep the actual primary proof intact. Only the independently
        // resolved selected HEAD is the starting point in the private copy.
        let mut rows = with_private(
            &grant.primary.path,
            &grant.head,
            &grant.primary.refs,
            &grant.primary.tags,
            |admin, files, deadline| {
                if !index::confirms(&self.store, files) {
                    return Err(invalid(UNAVAILABLE).into());
                }
                let count = private_count(admin, &grant.head, deadline)?;
                if count > 1000 || self.count.is_some_and(|old| old != count) {
                    return Err(invalid(LIMIT).into());
                }
                let mut rows = page(admin, &grant.head, self.offset, false, deadline)?;
                let first = rows.commits.first().ok_or_else(|| invalid(UNAVAILABLE))?;
                let end = self.offset + rows.commits.len();
                if first.sha != self.first
                    || self
                        .parents
                        .as_ref()
                        .is_some_and(|parents| *parents != first.parents)
                    || end > count
                    || rows.next != (end < count).then_some(end)
                {
                    return Err(invalid(UNAVAILABLE).into());
                }
                rows.total = Some(count);
                check_encoded(&rows)?;
                Ok(rows)
            },
        )?;
        before_publish();
        self.verify(caller)?;
        let next = if let Some(offset) = rows.next {
            self.offset = offset;
            self.first = rows.next_sha.take().ok_or_else(|| invalid(UNAVAILABLE))?;
            self.parents = Some(
                rows.next_parents
                    .take()
                    .ok_or_else(|| invalid(UNAVAILABLE))?,
            );
            self.count = rows.total;
            Some(self)
        } else {
            None
        };
        Ok((rows, next))
    }
}
