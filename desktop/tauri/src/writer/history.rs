//! The journal can select evidence, never authority to resume a write.
//! A history read cannot take an outstanding approval or close an intent.
use super::{
    environment, guard, preflight, validate_location, Attempt, Checkout, Kind, Organizer, Proof,
    View, Writer, TTL,
};
use crate::{Host, DENIED};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};
use super_git_core::git::local_commit::{history as core, stage};
use tauri::{State, WebviewWindow};
use uuid::Uuid;

mod evidence;
pub(super) use evidence::inspect_record;
pub(crate) use evidence::{read_proof, Evidence, ProofRead};

const PAGE: usize = 50;
const REFRESH: &str = "Work History changed or is busy. Refresh and choose a record again.";
const UNVERIFIED: &str =
    "The original checkout or its evidence cannot be verified. No action was taken.";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Request {
    List { offset: usize },
    Inspect { ticket: String, row: usize },
    Cancel { dismiss: bool },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Row {
    id: String,
    ordinal: usize,
    action: Kind,
    repository: String,
    branch: String,
    head: String,
    outcome: &'static str,
    recovered: bool,
    path_count: usize,
    commit: Option<String>,
    tree: Option<String>,
    index: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Detail {
    row: Row,
    verified: &'static str,
    reason: &'static str,
    paths: Vec<String>,
    message: Option<String>,
    patch: Option<String>,
    author: Option<String>,
    date: Option<String>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Reply {
    List {
        ticket: String,
        total: usize,
        offset: usize,
        rows: Vec<Row>,
    },
    Detail(Box<Detail>),
}

#[derive(Clone)]
struct Page {
    token: String,
    newest: usize,
    length: usize,
    seal: [u8; 32],
    issued: Instant,
}

#[derive(Default)]
struct Reader {
    key: String,
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    page: Option<Page>,
}

#[derive(Default)]
pub(super) struct Browser {
    reader: Mutex<Reader>,
    recovered: Mutex<HashSet<String>>,
}

impl Reader {
    // AbortSignal cancels the in-flight generation itself. It can also
    // arrive first, so reserve its generation without cancelling a later read.
    fn begin(
        &mut self,
        key: &str,
        generation: u64,
        request: &Request,
    ) -> Result<Option<Arc<AtomicBool>>, String> {
        if generation == 0
            || generation > 9_007_199_254_740_991
            || (self.key == key
                && (generation < self.generation
                    || (generation == self.generation
                        && !matches!(request, Request::Cancel { dismiss: false }))))
        {
            return Err(REFRESH.into());
        }
        if let Some(old) = self.cancel.take() {
            old.store(true, Ordering::Release);
        }
        if self.key != key
            || matches!(
                request,
                Request::List { .. } | Request::Cancel { dismiss: true }
            )
        {
            self.page = None;
        }
        self.key = key.to_owned();
        self.generation = generation;
        if matches!(request, Request::Cancel { .. }) {
            return Ok(None);
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.cancel = Some(stop.clone());
        Ok(Some(stop))
    }
}

impl Browser {
    pub(super) fn revoke(&self) {
        if let Ok(mut reader) = self.reader.lock() {
            if let Some(active) = reader.cancel.take() {
                active.store(true, Ordering::Release);
            }
            *reader = Reader::default();
        }
    }

    pub(super) fn recovered(&self, id: &str) {
        if let Ok(mut ids) = self.recovered.lock() {
            ids.insert(id.to_owned());
        }
    }

    fn row(&self, profile: &Path, attempt: &Attempt, ordinal: usize) -> Result<Row, String> {
        let i = &attempt.intent;
        validate_location(profile, &i.checkout)?;
        let repository = i
            .checkout
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(REFRESH)?;
        let hex = |s: &str, n| {
            s.len() == n
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        if i.checkout.name != repository
            || i.checkout.branch.len() > 255
            || i.checkout.branch.is_empty()
            || i.checkout.branch.chars().any(char::is_control)
            || !hex(&i.index, 64)
            || !hex(&i.plan, 64)
            || !hex(&i.head, 40)
            || !(1..=128).contains(&i.paths.len())
            || i.paths
                .iter()
                .any(|s| s.is_empty() || s.len() > 4096 || s.chars().any(char::is_control))
            || i.paths.iter().collect::<HashSet<_>>().len() != i.paths.len()
        {
            return Err(REFRESH.into());
        }
        let mut row = Row {
            id: i.id.clone(),
            ordinal,
            action: i.action,
            repository: repository.to_owned(),
            branch: i.checkout.branch.clone(),
            head: i.head.clone(),
            recovered: self.recovered.lock().map_err(|_| REFRESH)?.contains(&i.id),
            path_count: i.paths.len(),
            outcome: "pending",
            commit: None,
            tree: None,
            index: None,
        };
        if let Some(result) = &attempt.outcome {
            if i.id != result.id {
                return Err(REFRESH.into());
            }
            match (&result.proof, i.action) {
                (Proof::Committed { commit, tree }, Kind::Commit)
                    if hex(commit, 40) && hex(tree, 40) =>
                {
                    row.outcome = "committed";
                    row.commit = Some(commit.clone());
                    row.tree = Some(tree.clone());
                }
                (Proof::Staged { index }, Kind::Stage) if hex(index, 64) => {
                    row.outcome = "staged";
                    row.index = Some(index.clone());
                }
                (Proof::NotApplied, _) => row.outcome = "notApplied",
                _ => return Err(REFRESH.into()),
            }
        }
        Ok(row)
    }
}

impl Writer {
    pub(super) fn read_history(
        &self,
        manager: &Organizer,
        view: &View,
        key: &str,
        generation: u64,
        request: Request,
    ) -> Result<Option<Reply>, String> {
        let (stop, prior) = {
            let mut owner = self.history.reader.lock().map_err(|_| REFRESH)?;
            view.authorize(key)?;
            let Some(stop) = owner.begin(key, generation, &request)? else {
                return Ok(None);
            };
            (stop, owner.page.clone())
        };
        // Never queue a journal read behind a confirmation dialog. In
        // particular, browsing is independent of the active write target.
        if self.busy() {
            return Err(REFRESH.into());
        }
        let layout = manager.with_review_pin(|m| Ok(m.snapshot().revision))?;
        let mut journal = self.journal.try_lock().map_err(|_| REFRESH)?;
        let mut issued = None;
        let result = match request {
            Request::List { offset } => {
                if offset % PAGE != 0 {
                    return Err(REFRESH.into());
                }
                let (total, attempts, seal) = journal.page(offset, PAGE)?;
                let newest = total - offset;
                let rows = attempts
                    .iter()
                    .enumerate()
                    .map(|(n, attempt)| self.history.row(&self.profile, attempt, newest - n))
                    .collect::<Result<Vec<_>, _>>()?;
                let ticket = Uuid::new_v4().to_string();
                issued = Some(Page {
                    token: ticket.clone(),
                    newest,
                    length: rows.len(),
                    seal,
                    issued: Instant::now(),
                });
                Reply::List {
                    ticket,
                    total,
                    offset,
                    rows,
                }
            }
            Request::Inspect { ticket, row } => {
                let page = prior
                    .filter(|p| p.token == ticket && row < p.length && p.issued.elapsed() < TTL)
                    .ok_or(REFRESH)?;
                let ordinal = page.newest - row;
                let attempt = journal.recorded(ordinal, page.seal)?;
                let row = self.history.row(&self.profile, &attempt, ordinal)?;
                drop(journal);
                let mut detail = Detail {
                    row,
                    paths: attempt.intent.paths.clone(),
                    verified: "recorded",
                    reason: "The operation did not apply. History cannot repeat it.",
                    message: None,
                    patch: None,
                    author: None,
                    date: None,
                };
                match attempt.outcome.as_ref().map(|r| &r.proof) {
                    None => {
                        detail.reason = "Outcome unknown. Do not retry. Check Record is separate.";
                    }
                    Some(Proof::NotApplied) => {}
                    Some(_) => {
                        let _slot = view.history_slot(&stop)?;
                        match inspect_record(self, manager, &attempt, &stop) {
                            Ok(Evidence::Stage) => {
                                detail.verified = "stage";
                                detail.reason = "The installation receipt and current index match.";
                            }
                            Ok(Evidence::Commit {
                                message,
                                author,
                                date,
                                patch,
                            }) => {
                                detail.verified = "commit";
                                detail.reason = "Receipt, checkout, parent, tree, paths and reachable commit match.";
                                detail.message = Some(message);
                                detail.author = Some(author);
                                detail.date = Some(date);
                                detail.patch = Some(patch);
                            }
                            Err(_) => {
                                detail.verified = "unavailable";
                                detail.reason = if detail.row.action == Kind::Stage {
                                    "The staging receipt or live index could not be matched. Later changes can supersede a stage."
                                } else {
                                    UNVERIFIED
                                };
                            }
                        }
                    }
                }
                if stop.load(Ordering::Acquire) {
                    return Err(REFRESH.into());
                }
                // A recovery can finish without changing the layout. Keep the
                // revalidated journal locked through publication, just as for
                // List, but never hold it across the Git evidence read.
                journal = self.journal.try_lock().map_err(|_| REFRESH)?;
                let same = journal.recorded(ordinal, page.seal)?;
                if page.issued.elapsed() >= TTL
                    || attempt.intent != same.intent
                    || attempt.outcome != same.outcome
                {
                    return Err(REFRESH.into());
                }
                Reply::Detail(Box::new(detail))
            }
            Request::Cancel { .. } => return Err(REFRESH.into()),
        };
        if serde_json::to_vec(&result).map_err(|_| REFRESH)?.len() > 2 * 1024 * 1024 {
            return Err(REFRESH.into());
        }
        let reply = manager.with_review_pin(|m| {
            if self.busy() || m.snapshot().revision != layout || stop.load(Ordering::Acquire) {
                return Err(REFRESH.into());
            }
            let mut current = self.history.reader.lock().map_err(|_| REFRESH)?;
            view.authorize(key)?;
            if current.key != key
                || current.generation != generation
                || current
                    .cancel
                    .as_ref()
                    .is_none_or(|active| !Arc::ptr_eq(active, &stop))
            {
                return Err(REFRESH.into());
            }
            #[cfg(test)]
            tests::assert_publication_fenced(self);
            if let Some(page) = issued {
                current.page = Some(page);
            }
            current.cancel = None;
            Ok(Some(result))
        });
        drop(journal);
        reply
    }
}

#[tauri::command]
pub(crate) async fn work_history(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: Request,
) -> Result<Option<Reply>, String> {
    let manager = host.manager(&window, &session)?;
    let view = host.views[0].clone();
    let writer = host.writer.clone();
    tauri::async_runtime::spawn_blocking(move || {
        writer.read_history(&manager, &view, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
    .map_err(|_| REFRESH.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run on the real publication path, after checking the final seal.
    // A separate thread makes contention deterministic without a sleep or
    // requiring a second Git operation inside the critical section.
    pub(super) fn assert_publication_fenced(writer: &Writer) {
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(
                    matches!(
                        writer.journal.try_lock(),
                        Err(std::sync::TryLockError::WouldBlock)
                    ),
                    "a writer could change the verified journal before history publication"
                );
            });
        });
    }

    #[test]
    fn abort_belongs_only_to_the_request_that_issued_it() {
        let mut reader = Reader::default();
        let list = Request::List { offset: 0 };
        let abort = Request::Cancel { dismiss: false };
        let first = reader.begin("one", 1, &list).unwrap().unwrap();
        assert!(reader.begin("one", 1, &list).is_err());
        assert!(!first.load(Ordering::Acquire));
        assert!(reader.begin("one", 1, &abort).unwrap().is_none());
        assert!(first.load(Ordering::Acquire));
        assert!(reader.begin("one", 2, &abort).unwrap().is_none());
        assert!(reader.begin("one", 2, &list).is_err());
        let recent = reader.begin("one", 3, &list).unwrap().unwrap();
        assert!(reader.begin("one", 2, &abort).is_err());
        assert!(!recent.load(Ordering::Acquire));
        reader.begin("two", 1, &list).unwrap();
        assert!(recent.load(Ordering::Acquire));
    }

    #[test]
    fn a_later_row_can_wait_for_the_previous_worker_but_never_run_after_cancellation() {
        let view = View::default();
        let active = AtomicBool::new(false);
        let held = view.history_slot(&active).unwrap();
        std::thread::scope(|s| {
            let next = s.spawn(|| view.history_slot(&active).is_ok());
            assert!(view.history_slot(&AtomicBool::new(true)).is_err());
            std::thread::sleep(std::time::Duration::from_millis(30));
            drop(held);
            assert!(next.join().unwrap());
        });
        assert!(view.history_slot(&AtomicBool::new(true)).is_err());
    }

    #[test]
    fn work_history_cannot_supply_a_command_or_commit_coordinates() {
        for raw in [
            r#"{"kind":"confirm","token":"x"}"#,
            r#"{"kind":"verify","token":"x"}"#,
            r#"{"kind":"inspect","row":0,"ticket":"x","path":"fixture"}"#,
            r#"{"kind":"list","offset":0,"approved":true}"#,
            r#"{"kind":"inspect","row":0,"ticket":"x","sha":"abc"}"#,
            r#"{"kind":"inspect","row":-1,"ticket":"x"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(raw).is_err());
        }
    }
}
