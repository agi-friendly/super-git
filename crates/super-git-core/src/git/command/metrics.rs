//! Bounded, thread-local observations for one synchronous Manager check worker.
//! This is independent of the commit journal. Only fixed categories and
//! integer totals survive the scope, never command lines or Git output.
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Environment,
    Input,
    Decode,
    Dispatch,
    Bind,
    Layout,
    Identity,
    Store,
    Preflight,
    Postflight,
    Checkout,
    NativePre,
    NativePost,
    RowProof,
    Parsing,
    Serialize,
    Output,
    RevParse,
    WorktreeList,
    SymbolicRef,
    ForEachRef,
    Log,
    LsTree,
    CatFile,
    Blame,
    RevList,
    Diff,
    DiffTree,
    Status,
    LsFiles,
    Config,
    OtherGit,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cost {
    pub count: u16,
    pub self_us: u64,
    pub max_us: u64,
}

#[derive(Default)]
struct Totals {
    costs: BTreeMap<Kind, Cost>,
    stack: Vec<Frame>,
    invalid: bool,
}
struct Frame {
    kind: Kind,
    start: Instant,
    children: Duration,
}

thread_local! {
    static RECORDING:RefCell<Option<Totals>>=const {RefCell::new(None)};
}

pub fn enabled() -> bool {
    RECORDING.with_borrow(Option::is_some)
}

pub struct Recording;
impl Recording {
    pub fn begin() -> Option<Self> {
        RECORDING.with_borrow_mut(|slot| {
            if slot.is_some() {
                return None;
            }
            *slot = Some(Totals::default());
            Some(Self)
        })
    }
    pub fn finish(self) -> Option<BTreeMap<Kind, Cost>> {
        let totals = RECORDING.take()?;
        (!totals.invalid && totals.stack.is_empty()).then_some(totals.costs)
    }
}
impl Drop for Recording {
    fn drop(&mut self) {
        RECORDING.take();
    }
}

pub struct Span(Option<usize>);

pub fn start(kind: Kind) -> Span {
    Span(RECORDING.with_borrow_mut(|slot| {
        let totals = slot.as_mut()?;
        if totals.stack.len() >= 64 {
            totals.invalid = true;
            return None;
        }
        totals.stack.push(Frame {
            kind,
            start: Instant::now(),
            children: Duration::ZERO,
        });
        Some(totals.stack.len())
    }))
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(level) = self.0 else {
            return;
        };
        RECORDING.with_borrow_mut(|slot| {
            if let Some(totals) = slot {
                totals.close(level, Instant::now());
            }
        });
    }
}

impl Totals {
    fn close(&mut self, level: usize, now: Instant) {
        // Only charge the part of each scope not covered by nested work.
        // An out-of-order drop invalidates diagnostics, never the operation.
        if self.stack.len() != level {
            self.invalid = true;
            return;
        }
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let elapsed = now.saturating_duration_since(frame.start);
        if let Some(parent) = self.stack.last_mut() {
            parent.children += elapsed;
        }
        let us = elapsed
            .saturating_sub(frame.children)
            .as_micros()
            .min(u64::MAX as u128) as u64;
        let entry = self.costs.entry(frame.kind).or_default();
        let Some(count) = entry.count.checked_add(1) else {
            self.invalid = true;
            return;
        };
        entry.count = count;
        entry.self_us = entry.self_us.saturating_add(us);
        entry.max_us = entry.max_us.max(us);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_time_is_charged_once_and_repeated_commands_aggregate() {
        let mut totals = Totals::default();
        let start = Instant::now();
        let at = |us| start + Duration::from_micros(us);
        let frame = |kind, us| Frame {
            kind,
            start: at(us),
            children: Duration::ZERO,
        };
        totals.stack.push(frame(Kind::Bind, 0));
        totals.stack.push(frame(Kind::Identity, 5));
        totals.stack.push(frame(Kind::RevParse, 6));
        totals.close(3, at(16));
        totals.stack.push(frame(Kind::RevParse, 17));
        totals.close(3, at(19));
        totals.close(2, at(20));
        totals.close(1, at(30));
        let git = totals.costs[&Kind::RevParse];
        assert_eq!((git.count, git.self_us, git.max_us), (2, 12, 10));
        assert_eq!(totals.costs[&Kind::Identity].self_us, 3);
        assert_eq!(totals.costs[&Kind::Bind].self_us, 15);
        assert!(!totals.invalid);
    }

    #[test]
    fn enabling_one_worker_never_records_another_thread_or_later_calls() {
        assert!(!enabled());
        let recording = Recording::begin().unwrap();
        assert!(Recording::begin().is_none());
        assert!(!std::thread::spawn(enabled).join().unwrap());
        drop(start(Kind::Layout));
        assert_eq!(recording.finish().unwrap()[&Kind::Layout].count, 1);
        assert!(!enabled());
        let recording = Recording::begin().unwrap();
        let a = start(Kind::Bind);
        let b = start(Kind::Store);
        drop(a);
        drop(b);
        assert!(recording.finish().is_none());
        assert!(!enabled());
    }
}
