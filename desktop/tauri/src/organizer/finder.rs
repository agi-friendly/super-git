//! The Windows marker list cannot authorize registration. Only a fresh
//! native confirmation in its originating window can start a direct review.
use super::{
    direct_review::{FinderReview, PendingFinder},
    proposal, worker, Organizer, Prepared, Proposal, Request, View, BUSY, STALE,
};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows_sys::Win32::Foundation::HWND;

pub(super) const PRACTICE_ONLY: &str =
    "Folder search requires Manager Practice. Choose an exact checkout with Add Folder.";

// The broker can return only the fixed example directory. The scanner
// returns its verbatim disk spelling. Never accept a subfolder or alias.
fn check_root(manager: &Organizer, root: &Path) -> Result<(), String> {
    let expected = manager.examples.as_deref().ok_or(PRACTICE_ONLY)?;
    if root.as_os_str() != expected.as_os_str() {
        let mut verbatim = std::ffi::OsString::from(r"\\?\");
        verbatim.push(expected);
        if root.as_os_str() != verbatim {
            return Err(STALE.into());
        }
    }
    Ok(())
}

pub(super) struct Session {
    markers: PendingFinder,
    revision: u64,
    window: usize,
}

impl Session {
    pub(super) fn review(&self, owner: &str) -> Result<FinderReview, String> {
        self.markers.review(owner)
    }
}

pub(super) struct Job<'a> {
    pub window: Option<&'a tauri::WebviewWindow>,
    pub view: &'a View,
    pub key: &'a str,
    pub revision: u64,
    pub generation: u64,
    pub prior: Option<Box<Session>>,
}

impl Job<'_> {
    fn owner(&self) -> Result<HWND, String> {
        let window = self.window.ok_or(STALE)?;
        if window.label() != "primary" {
            return Err(STALE.into());
        }
        let hwnd = window.hwnd().map_err(|_| STALE)?.0;
        if hwnd.is_null() {
            return Err(STALE.into());
        }
        Ok(hwnd)
    }

    // Do not hold the profile lock over the native picker, MessageBox or
    // worker. Cancellation and a new catalog session must stay responsive.
    fn check(&self, manager: &Organizer, cancel: &AtomicBool, hwnd: HWND) -> Result<(), String> {
        if self.owner()? != hwnd {
            return Err(STALE.into());
        }
        let state = manager.lock()?;
        self.view.authorize(self.key)?;
        if state.generation != self.generation
            || state.model.snapshot().revision != self.revision
            || cancel.load(Ordering::Acquire)
            || state
                .active
                .as_deref()
                .is_none_or(|active| !std::ptr::eq(active, cancel))
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    pub(super) fn prepare(
        mut self,
        manager: &Organizer,
        request: &Request,
        cancel: &AtomicBool,
    ) -> Result<Prepared, String> {
        let hwnd = self.owner()?;
        self.check(manager, cancel, hwnd)?;
        if matches!(request, Request::Find {}) {
            let path = {
                let _picker = manager.picker.try_lock().map_err(|_| BUSY)?;
                proposal::choose(true)?
            };
            let Some(root) = path else {
                return Ok(Prepared::Dismissed);
            };
            check_root(manager, &root)?;
            self.check(manager, cancel, hwnd)?;
            let batch = worker::find(root, None, None, cancel)?;
            self.check(manager, cancel, hwnd)?;
            check_root(manager, &batch.root)?;
            return Ok(Prepared::Finder(Box::new(Session {
                markers: PendingFinder::new(self.key, batch)?,
                revision: self.revision,
                window: hwnd as usize,
            })));
        }
        let mut prior = self.prior.take().ok_or(STALE)?;
        if prior.revision != self.revision || prior.window != hwnd as usize {
            return Err(STALE.into());
        }
        match request {
            Request::FindMore { token } => {
                let (root, id, cursor) = prior.markers.continuation(self.key, token)?;
                check_root(manager, &root)?;
                manager.verify_sample()?;
                self.check(manager, cancel, hwnd)?;
                let batch = worker::find(root, Some(cursor), Some(id), cancel)?;
                self.check(manager, cancel, hwnd)?;
                prior.markers.append(self.key, token, batch)?;
                Ok(Prepared::Finder(prior))
            }
            Request::ReviewDirect { token, id } => {
                let (root, _) = prior.markers.saved_root(self.key, token)?;
                check_root(manager, &root)?;
                let deadline = prior.markers.deadline();
                let prompt = prior.markers.begin_direct(self.key, token, *id)?;
                let grant = {
                    let _picker = manager.picker.try_lock().map_err(|_| BUSY)?;
                    // Hidden checks must never display a dialog or simulate Yes.
                    if !self.window.ok_or(STALE)?.is_visible().map_err(|_| STALE)? {
                        return Err(STALE.into());
                    }
                    self.check(manager, cancel, hwnd)?;
                    prompt.confirm_native(hwnd, cancel)?
                };
                let Some(grant) = grant else {
                    return Ok(Prepared::Dismissed);
                };
                let selected = grant.item().path.clone();
                manager.allow_path(&selected)?;
                manager.verify_sample()?;
                let current = || {
                    self.check(manager, cancel, hwnd)?;
                    if Instant::now() >= deadline {
                        return Err(STALE.to_owned());
                    }
                    Ok(())
                };
                current()?;
                // Move the sole grant into one private worker request.
                // Never retry a failed request or reuse the Finder token.
                // The Practice picker offers only its example root. Use
                // that verified root in the worker's exact verbatim spelling,
                // even if the launch path was a regular Windows disk path.
                let family = worker::review_direct(grant, Some(root), cancel, current)?;
                current()?;
                if !family
                    .iter()
                    .any(|c| c.path.as_os_str() == selected.as_os_str())
                    || family.iter().any(|c| c.scope.is_some())
                {
                    return Err(STALE.into());
                }
                for checkout in &family {
                    manager.allow_checkout(checkout)?;
                }
                Ok(Prepared::Confirmed(
                    Box::new(Proposal::family(&selected, family)),
                    deadline,
                ))
            }
            _ => Err(STALE.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::windows::scan;
    use std::fs;

    #[test]
    fn ordinary_manager_rejects_finder_before_opening_a_picker_or_invalidating_a_job() {
        let temp = tempfile::Builder::new()
            .prefix("sg-finder-local-")
            .tempdir()
            .unwrap();
        let base = temp
            .path()
            .canonicalize()
            .unwrap()
            .join("organizer")
            .join("v1")
            .join("local");
        fs::create_dir_all(&base).unwrap();
        let manager = Organizer::open(&base.join("profile"), false, false).unwrap();
        let view = View::default();
        let owner = view.begin().unwrap();
        let active = std::sync::Arc::new(AtomicBool::new(false));
        manager.lock().unwrap().active = Some(active.clone());
        for request in [
            Request::Find {},
            Request::FindMore { token: "t".into() },
            Request::ReviewDirect {
                token: "t".into(),
                id: 0,
            },
        ] {
            let error = manager.handle(&view, &owner, 0, 1, request, None).err();
            assert_eq!(error.as_deref(), Some(PRACTICE_ONLY));
        }
        assert!(!active.load(Ordering::Acquire));
        assert_eq!(manager.lock().unwrap().generation, 0);
        assert!(check_root(&manager, &base.join("repos")).is_err());
    }

    #[test]
    fn finder_cannot_register_and_hidden_missing_owner_never_prompts() {
        let temp = tempfile::Builder::new()
            .prefix("sg-finder-central-")
            .tempdir()
            .unwrap();
        let dir = temp.path().canonicalize().unwrap();
        let base = dir.join("organizer").join("v1").join("practice-check");
        let root = base.join("repos");
        let checkout = root.join("Garden");
        fs::create_dir_all(&checkout).unwrap();
        fs::write(checkout.join(".git"), "gitdir: missing\n").unwrap();
        let manager = Organizer::open(&base.join("profile"), true, true).unwrap();
        check_root(&manager, &root).unwrap();
        assert!(check_root(&manager, &checkout).is_err());
        assert!(check_root(&manager, &base).is_err());
        let view = View::default();
        let owner = view.begin().unwrap();
        let issue = || {
            let markers = PendingFinder::new(&owner, scan(&root, None, None).unwrap()).unwrap();
            let review = markers.review(&owner).unwrap();
            assert_eq!(review.items.len(), 1);
            manager.lock().unwrap().finder = Some(Box::new(Session {
                markers,
                revision: 0,
                window: 1,
            }));
            review.token
        };
        let token = issue();
        let register = Request::Register {
            token,
            ids: vec![0],
        };
        assert!(manager.handle(&view, &owner, 0, 1, register, None).is_err());
        assert!(manager.lock().unwrap().finder.is_none());

        let token = issue();
        let direct = Request::ReviewDirect { token, id: 0 };
        assert!(manager.handle(&view, &owner, 0, 2, direct, None).is_err());
        assert!(manager.lock().unwrap().finder.is_none());
        issue();
        manager.cancel(&view, &owner, 3).unwrap();
        assert!(manager.lock().unwrap().finder.is_none());
        issue();
        manager.reset().unwrap();
        let state = manager.lock().unwrap();
        assert!(state.finder.is_none() && state.pending.is_none());
        assert!(state.snapshot().entries.is_empty());
        assert!(state.snapshot().roots.is_empty());
    }
}
