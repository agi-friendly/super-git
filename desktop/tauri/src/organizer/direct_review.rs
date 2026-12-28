//! Window-local marker proposals and a separate native direct-family consent.
//! A marker review token alone is never permission to consult a family.
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IsWindow, MessageBoxW, IDNO, IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO,
};

use crate::discovery::windows::{DirectCandidate, FinderBatch, FinderCursor};

const STALE: &str = "The Finder review changed or expired. Search again.";
const INVALID: &str = "Cannot verify this Finder selection. Search again.";
const MAX_CANDIDATES: usize = 2_000;
const MAX_PAGE: usize = 100;
const MAX_ISSUES: usize = 100;
const MAX_ISSUE_COUNT: usize = 22_000;
const MAX_MARKER_BYTES: usize = 4096;
const LIFETIME: Duration = Duration::from_secs(300);

pub(crate) const FINDER_NOTICE: &str =
    "Review this checkout and its linked worktrees inside the example folder? A family with worktrees outside the searched folder is blocked. Nothing is registered until you choose the exact worktrees in the next review.";

fn bounded_text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn exact_path(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| bounded_text(s, 1023) && !s.contains('/'))
        && matches!(
            path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_))
        )
        && path.is_absolute()
        && !path
            .components()
            .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn valid_candidate(root: &Path, candidate: &DirectCandidate) -> bool {
    exact_path(&candidate.path)
        && candidate.path.as_os_str() != root.as_os_str()
        && candidate.path.starts_with(root)
        && candidate.path.file_name() == Some(OsStr::new(&candidate.name))
        && bounded_text(&candidate.name, 1024)
        && candidate
            .branch
            .as_ref()
            .is_none_or(|b| bounded_text(b, 1024))
        && candidate
            .reason
            .as_ref()
            .is_none_or(|r| bounded_text(r, 256))
        && (candidate.branch.is_some() || candidate.reason.is_some())
        && (!candidate.linked_marker || candidate.branch.is_none())
        && serde_json::to_vec(candidate).is_ok_and(|bytes| bytes.len() <= MAX_MARKER_BYTES)
}

fn validate_batch(batch: &FinderBatch) -> Result<(), String> {
    if !exact_path(&batch.root)
        || !digest(&batch.root_id)
        || batch.candidates.len() > MAX_PAGE
        || batch.issues.len() > MAX_ISSUES
        || batch.issue_count < batch.issues.len()
        || batch.issue_count > MAX_ISSUE_COUNT
        || !(1..=MAX_CANDIDATES).contains(&batch.directories)
        || batch
            .checked
            .checked_add(batch.remaining)
            .is_none_or(|n| n > MAX_CANDIDATES)
        || batch.next.is_some() != (batch.remaining != 0)
        || (batch.remaining != 0 && batch.candidates.is_empty())
        || batch
            .next
            .as_ref()
            .is_some_and(|cursor| !serde_json::to_vec(cursor).is_ok_and(|bytes| bytes.len() <= 256))
        || batch
            .partial
            .as_ref()
            .is_some_and(|s| !bounded_text(s, 256))
    {
        return Err(INVALID.into());
    }
    let mut paths = BTreeSet::new();
    if batch.candidates.iter().any(|candidate| {
        !valid_candidate(&batch.root, candidate) || !paths.insert(candidate.path.as_os_str())
    }) || batch.issues.iter().any(|issue| {
        !exact_path(&issue.path)
            || !issue.path.starts_with(&batch.root)
            || !bounded_text(&issue.reason, 256)
    }) {
        return Err(INVALID.into());
    }
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct FinderItem {
    pub id: usize,
    pub name: String,
    pub path: String,
    pub branch: Option<String>,
    pub linked_marker: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Serialize)]
pub(crate) struct FinderIssue {
    pub path: String,
    pub reason: String,
}

#[derive(Serialize)]
pub(crate) struct FinderReview {
    pub token: String,
    pub title: String,
    pub items: Vec<FinderItem>,
    pub issues: Vec<FinderIssue>,
    pub more: bool,
    pub summary: String,
    pub notice: &'static str,
}

/// Stored only by the native host for a single verified window owner. The
/// renderer never receives the native marker witness or worker cursor.
pub(crate) struct PendingFinder {
    owner: String,
    token: Option<String>,
    root: PathBuf,
    root_id: String,
    items: Vec<DirectCandidate>,
    issues: Vec<FinderIssue>,
    issue_count: usize,
    checked: usize,
    remaining: usize,
    partial: Option<String>,
    next: Option<FinderCursor>,
    expires: Instant,
    revoked: Arc<AtomicBool>,
}

impl PendingFinder {
    pub(crate) fn new(owner: &str, batch: FinderBatch) -> Result<Self, String> {
        validate_batch(&batch)?;
        if !bounded_text(owner, 128) || batch.checked != batch.candidates.len() {
            return Err(INVALID.into());
        }
        let issues = batch
            .issues
            .into_iter()
            .map(|i| FinderIssue {
                path: i.path.display().to_string(),
                reason: i.reason,
            })
            .collect();
        Ok(Self {
            owner: owner.to_owned(),
            token: Some(uuid::Uuid::new_v4().to_string()),
            root: batch.root,
            root_id: batch.root_id,
            items: batch.candidates,
            issues,
            issue_count: batch.issue_count,
            checked: batch.checked,
            remaining: batch.remaining,
            partial: batch.partial,
            next: batch.next,
            expires: Instant::now() + LIFETIME,
            revoked: Arc::new(AtomicBool::new(false)),
        })
    }

    pub(super) fn deadline(&self) -> Instant {
        self.expires
    }

    fn current(&self, owner: &str) -> Result<&str, String> {
        if self.owner != owner
            || Instant::now() >= self.expires
            || self.revoked.load(Ordering::Acquire)
        {
            return Err(STALE.into());
        }
        self.token.as_deref().ok_or_else(|| STALE.into())
    }

    fn authorize(&self, owner: &str, token: &str) -> Result<(), String> {
        if self.current(owner)? != token {
            return Err(STALE.into());
        }
        Ok(())
    }

    pub(crate) fn review(&self, owner: &str) -> Result<FinderReview, String> {
        let mut summary = format!(
            "{} checked · {} direct-review candidates · {} skipped",
            self.checked,
            self.items.len(),
            self.issue_count
        );
        if let Some(partial) = &self.partial {
            summary.push_str(" · ");
            summary.push_str(partial);
        }
        if self.issue_count > self.issues.len() {
            summary.push_str(" · Some skipped paths omitted");
        }
        Ok(FinderReview {
            token: self.current(owner)?.to_owned(),
            title: format!("Find checkouts · {}", self.root.display()),
            items: self
                .items
                .iter()
                .enumerate()
                .map(|(id, item)| FinderItem {
                    id,
                    name: item.name.clone(),
                    path: item.path.display().to_string(),
                    branch: item.branch.clone(),
                    linked_marker: item.linked_marker,
                    reason: item.reason.clone(),
                })
                .collect(),
            issues: self.issues.clone(),
            more: self.next.is_some(),
            summary,
            notice: FINDER_NOTICE,
        })
    }

    pub(crate) fn continuation(
        &self,
        owner: &str,
        token: &str,
    ) -> Result<(PathBuf, String, FinderCursor), String> {
        self.authorize(owner, token)?;
        Ok((
            self.root.clone(),
            self.root_id.clone(),
            self.next.clone().ok_or(STALE)?,
        ))
    }

    /// The host may explicitly remember this search root; it is not a
    /// registration or a direct family grant.
    pub(crate) fn saved_root(&self, owner: &str, token: &str) -> Result<(PathBuf, String), String> {
        self.authorize(owner, token)?;
        Ok((self.root.clone(), self.root_id.clone()))
    }

    pub(crate) fn append(
        &mut self,
        owner: &str,
        token: &str,
        batch: FinderBatch,
    ) -> Result<(), String> {
        self.authorize(owner, token)?;
        validate_batch(&batch)?;
        let len = batch.candidates.len();
        let total = self.checked.checked_add(len).ok_or(INVALID)?;
        if self.next.is_none()
            || len == 0
            || batch.root.as_os_str() != self.root.as_os_str()
            || batch.root_id != self.root_id
            || batch.checked != total
            || self.remaining.checked_sub(len) != Some(batch.remaining)
            || total > MAX_CANDIDATES
        {
            return Err(STALE.into());
        }
        let count = self
            .issue_count
            .checked_add(batch.issue_count)
            .ok_or(INVALID)?;
        if count > MAX_ISSUE_COUNT {
            return Err(INVALID.into());
        }
        let paths = self
            .items
            .iter()
            .map(|item| item.path.as_os_str())
            .collect::<BTreeSet<_>>();
        if batch
            .candidates
            .iter()
            .any(|item| paths.contains(item.path.as_os_str()))
        {
            return Err(STALE.into());
        }
        self.items.extend(batch.candidates);
        self.issues.extend(
            batch
                .issues
                .into_iter()
                .take(MAX_ISSUES.saturating_sub(self.issues.len()))
                .map(|i| FinderIssue {
                    path: i.path.display().to_string(),
                    reason: i.reason,
                }),
        );
        self.issue_count = count;
        self.checked = batch.checked;
        self.remaining = batch.remaining;
        self.partial = batch.partial;
        self.next = batch.next;
        self.revoked.store(true, Ordering::Release);
        self.revoked = Arc::new(AtomicBool::new(false));
        self.token = Some(uuid::Uuid::new_v4().to_string());
        self.expires = Instant::now() + LIFETIME;
        Ok(())
    }

    /// Consume the marker token BEFORE requesting separate native consent.
    /// No worker grant is returned from this method.
    pub(crate) fn begin_direct(
        &mut self,
        owner: &str,
        token: &str,
        id: usize,
    ) -> Result<DirectReviewPrompt, String> {
        self.authorize(owner, token)?;
        self.token.take();
        let Some(item) = self.items.get(id).cloned() else {
            self.revoke();
            return Err(STALE.into());
        };
        Ok(DirectReviewPrompt {
            root: self.root.clone(),
            root_id: self.root_id.clone(),
            item: Some(item),
            expires: self.expires,
            revoked: self.revoked.clone(),
        })
    }

    pub(crate) fn revoke(&mut self) {
        self.revoked.store(true, Ordering::Release);
        self.token.take();
    }
}
impl Drop for PendingFinder {
    fn drop(&mut self) {
        self.revoke();
    }
}

/// Native worker pipe only, not a renderer DTO. The only host constructor
/// is a successful, separate, native Yes consent on DirectReviewPrompt.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectGrant {
    root: PathBuf,
    root_id: String,
    item: DirectCandidate,
}
impl DirectGrant {
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }
    pub(crate) fn root_id(&self) -> &str {
        &self.root_id
    }
    pub(crate) fn item(&self) -> &DirectCandidate {
        &self.item
    }
}

/// Non-serializable, single-use native consent object. The PendingFinder
/// must remain live until the modal dialog returns; dropping it revokes this.
pub(crate) struct DirectReviewPrompt {
    root: PathBuf,
    root_id: String,
    item: Option<DirectCandidate>,
    expires: Instant,
    revoked: Arc<AtomicBool>,
}
impl DirectReviewPrompt {
    fn live(&self, cancel: &AtomicBool) -> Result<(), String> {
        if self.item.is_none()
            || self.revoked.load(Ordering::Acquire)
            || cancel.load(Ordering::Acquire)
            || Instant::now() >= self.expires
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn message(&self) -> Result<String, String> {
        let path = self
            .item
            .as_ref()
            .ok_or(STALE)?
            .path
            .to_str()
            .ok_or(INVALID)?;
        if !bounded_text(path, 1023) {
            return Err(INVALID.into());
        }
        let message = format!("{FINDER_NOTICE}\n\n{path}");
        if message.contains('\0') || message.encode_utf16().count() > 2048 {
            return Err(INVALID.into());
        }
        Ok(message)
    }

    fn finish(mut self, cancel: &AtomicBool, yes: bool) -> Result<Option<DirectGrant>, String> {
        self.live(cancel)?;
        if yes {
            Ok(Some(DirectGrant {
                root: self.root.clone(),
                root_id: self.root_id.clone(),
                item: self.item.take().ok_or(STALE)?,
            }))
        } else {
            Ok(None)
        }
    }

    /// Only a real native IDYES on the actual owner's modal dialog creates
    /// the worker grant. NO/default, invalid HWND, expiry and cancel deny.
    pub(crate) fn confirm_native(
        self,
        owner_hwnd: HWND,
        cancel: &AtomicBool,
    ) -> Result<Option<DirectGrant>, String> {
        self.live(cancel)?;
        // SAFETY: IsWindow merely checks the native supplied HWND.
        if owner_hwnd.is_null() || unsafe { IsWindow(owner_hwnd) } == 0 {
            return Err(STALE.into());
        }
        let message = self.message()?;
        let body = OsStr::new(&message)
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        let title = OsStr::new("Review this checkout directly")
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        // SAFETY: actual owner HWND checked above, bounded NUL-terminated
        // UTF-16 strings live for the modal call; default No.
        let answer = unsafe {
            MessageBoxW(
                owner_hwnd,
                body.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        };
        if unsafe { IsWindow(owner_hwnd) } == 0 {
            return Err(STALE.into());
        }
        match answer {
            IDYES => self.finish(cancel, true),
            IDNO => self.finish(cancel, false),
            _ => Err(STALE.into()),
        }
    }

    #[cfg(test)]
    fn confirm_test(
        self,
        cancel: &AtomicBool,
        ask: impl FnOnce(&str) -> bool,
    ) -> Result<Option<DirectGrant>, String> {
        self.live(cancel)?;
        let answer = ask(&self.message()?);
        self.finish(cancel, answer)
    }
}
impl Drop for DirectReviewPrompt {
    fn drop(&mut self) {
        self.revoked.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::windows::{review_direct, scan};
    use std::fs;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::Builder::new()
            .prefix("sg-finder-consent-")
            .tempdir()
            .unwrap();
        let root = tmp
            .path()
            .canonicalize()
            .unwrap()
            .join("organizer")
            .join("v1")
            .join("practice-check-finder")
            .join("repos");
        fs::create_dir_all(&root).unwrap();
        (tmp, root)
    }
    fn repo(path: &Path) {
        let git = path.join(".git");
        fs::create_dir_all(git.join("objects")).unwrap();
        fs::create_dir_all(git.join("refs/heads")).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            git.join("config"),
            "[core]\n repositoryformatversion=0\n bare=false\n",
        )
        .unwrap();
    }
    fn one(root: &Path) -> PendingFinder {
        PendingFinder::new("native-window-a", scan(root, None, None).unwrap()).unwrap()
    }
    fn token(pending: &PendingFinder) -> String {
        pending.review("native-window-a").unwrap().token
    }

    #[test]
    fn renderer_review_is_display_only_and_native_no_consumes_token() {
        let (_tmp, root) = fixture();
        repo(&root.join("Garden"));
        let mut pending = one(&root);
        let review = pending.review("native-window-a").unwrap();
        let json = serde_json::to_value(&review).unwrap();
        assert!(json["items"][0]["path"].is_string());
        for forbidden in [
            "witness",
            "metadata_proof",
            "root_id",
            "cursor",
            "grant",
            "git_dir",
            "member_id",
        ] {
            assert!(!json.to_string().contains(forbidden), "{forbidden}");
        }
        assert!(pending
            .begin_direct("another-window", &review.token, 0)
            .is_err());
        assert!(pending
            .begin_direct("native-window-a", "forged-token", 0)
            .is_err());
        let prompt = pending
            .begin_direct("native-window-a", &review.token, 0)
            .unwrap();
        assert!(pending
            .begin_direct("native-window-a", &review.token, 0)
            .is_err());
        assert!(pending.review("native-window-a").is_err());
        let cancel = AtomicBool::new(false);
        let refused = prompt
            .confirm_test(&cancel, |message| {
                assert!(message.contains(&root.join("Garden").display().to_string()));
                assert!(message.contains("outside the searched folder is blocked"));
                assert!(message.contains("Nothing is registered"));
                false
            })
            .unwrap();
        assert!(refused.is_none());
        assert!(pending.review("native-window-a").is_err());
    }

    #[test]
    fn invalid_id_expiry_revoke_and_cancel_cannot_create_grant() {
        let (_tmp, root) = fixture();
        repo(&root.join("Garden"));
        let mut pending = one(&root);
        let t = token(&pending);
        assert!(pending.begin_direct("native-window-a", &t, 999).is_err());
        assert!(pending.review("native-window-a").is_err());

        let cancel = AtomicBool::new(false);
        let mut pending = one(&root);
        let t = token(&pending);
        let prompt = pending.begin_direct("native-window-a", &t, 0).unwrap();
        pending.revoke();
        assert!(prompt
            .confirm_test(&cancel, |_| panic!("revoked prompt"))
            .is_err());

        let mut pending = one(&root);
        pending.expires = Instant::now();
        assert!(pending.review("native-window-a").is_err());

        let mut pending = one(&root);
        let t = token(&pending);
        let mut prompt = pending.begin_direct("native-window-a", &t, 0).unwrap();
        prompt.expires = Instant::now();
        assert!(prompt
            .confirm_test(&cancel, |_| panic!("expired prompt"))
            .is_err());

        let mut pending = one(&root);
        let t = token(&pending);
        let prompt = pending.begin_direct("native-window-a", &t, 0).unwrap();
        assert!(prompt
            .confirm_test(&cancel, |_| {
                cancel.store(true, Ordering::Release);
                true
            })
            .is_err());
        cancel.store(false, Ordering::Release);

        let mut pending = one(&root);
        let t = token(&pending);
        let prompt = pending.begin_direct("native-window-a", &t, 0).unwrap();
        drop(pending);
        assert!(prompt
            .confirm_test(&cancel, |_| panic!("dropped owner"))
            .is_err());

        let mut pending = one(&root);
        let t = token(&pending);
        let prompt = pending.begin_direct("native-window-a", &t, 0).unwrap();
        // Actual native boundary check without opening or activating a dialog.
        assert!(prompt
            .confirm_native(std::ptr::null_mut(), &cancel)
            .is_err());
    }

    #[test]
    fn continuation_rotates_token_and_does_not_approve_any_marker() {
        let (_tmp, root) = fixture();
        for n in 0..101 {
            repo(&root.join(format!("Repo-{n:03}")));
        }
        let mut pending = one(&root);
        let first = token(&pending);
        let (path, id, cursor) = pending.continuation("native-window-a", &first).unwrap();
        assert_eq!(path, root);
        assert_eq!(
            pending.saved_root("native-window-a", &first).unwrap(),
            (root.clone(), id.clone())
        );
        let second = scan(&path, Some(&cursor), Some(&id)).unwrap();
        let mut invalid = second.clone();
        invalid.checked += 1;
        assert!(pending.append("native-window-a", &first, invalid).is_err());
        assert_eq!(token(&pending), first);
        pending.append("native-window-a", &first, second).unwrap();
        let review = pending.review("native-window-a").unwrap();
        assert_ne!(review.token, first);
        assert_eq!(review.items.len(), 101);
        assert!(!review.more);
        assert!(pending.continuation("native-window-a", &first).is_err());
        assert!(pending
            .begin_direct("native-window-a", &first, 100)
            .is_err());
        let prompt = pending
            .begin_direct("native-window-a", &review.token, 100)
            .unwrap();
        assert!(prompt
            .confirm_test(&AtomicBool::new(false), |_| false)
            .unwrap()
            .is_none());
    }

    fn git(path: &Path, args: &[&str]) {
        let result = std::process::Command::new("git")
            .current_dir(path)
            .args([
                "-c",
                "user.name=Finder Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fn linked_family(main: &Path, side: &Path) {
        fs::create_dir(main).unwrap();
        git(main, &["init", "-b", "main", "--template="]);
        git(
            main,
            &["commit", "--allow-empty", "--no-gpg-sign", "-m", "fixture"],
        );
        git(
            main,
            &[
                "worktree",
                "add",
                "-b",
                "side",
                side.to_str().unwrap().strip_prefix(r"\\?\").unwrap(),
            ],
        );
    }

    #[test]
    fn direct_review_cannot_follow_an_outside_family_even_with_test_consent() {
        let (_tmp, root) = fixture();
        let outside = root.parent().unwrap().join("MainOutside");
        let side = root.join("Linked");
        linked_family(&outside, &side);
        let marker = fs::read(side.join(".git")).unwrap();
        let mut pending = one(&root);
        let review = pending.review("native-window-a").unwrap();
        assert_eq!(review.items.len(), 1);
        assert!(review.items[0].linked_marker && review.items[0].branch.is_none());
        let prompt = pending
            .begin_direct("native-window-a", &review.token, 0)
            .unwrap();
        // Test-only replacement for modal IDYES. No real GUI activation.
        let grant = prompt
            .confirm_test(&AtomicBool::new(false), |_| true)
            .unwrap()
            .unwrap();
        assert!(
            review_direct(grant, Some(&root)).is_err(),
            "Practice restriction still applies"
        );

        assert_eq!(fs::read(side.join(".git")).unwrap(), marker);
    }

    #[test]
    fn direct_review_needs_a_fresh_in_scope_marker_and_exact_practice_boundary() {
        let (_tmp, root) = fixture();
        let main = root.join("Main");
        let side = root.join("Linked");
        linked_family(&main, &side);
        let marker = fs::read(side.join(".git")).unwrap();
        let consent = || {
            let mut pending = one(&root);
            let t = token(&pending);
            let id = pending.items.iter().position(|c| c.path == side).unwrap();
            pending
                .begin_direct("native-window-a", &t, id)
                .unwrap()
                .confirm_test(&AtomicBool::new(false), |_| true)
                .unwrap()
                .unwrap()
        };
        assert!(review_direct(consent(), None).is_err());
        assert!(review_direct(consent(), root.parent()).is_err());
        let family = review_direct(consent(), Some(&root)).unwrap();
        assert_eq!(family.len(), 2);
        assert!(family.iter().all(|row| row.scope.is_none()));
        assert!(family.iter().any(|row| row.path == main));
        assert!(family.iter().any(|row| row.path == side));
        assert_eq!(fs::read(side.join(".git")).unwrap(), marker);
        // A separate later consent cannot be used after that marker drifts.
        let grant = consent();
        fs::write(side.join(".git"), "changed").unwrap();
        assert!(review_direct(grant, Some(&root)).is_err());
    }
}
