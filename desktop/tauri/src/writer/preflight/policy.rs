//! A synchronous, test-only boundary for the existing sealed comparison.
//! There is no wire representation, token, journal, writer or packaged route.
use super::*;
use crate::session::View;
use std::cell::Cell;
use std::os::unix::fs::MetadataExt;
use std::process::Command;

pub(in crate::writer) enum Choice {
    Cancel,
    ReadOnce,
}

// Only the native owner supplies the selection generation and the decision.
// The displayed source is always the pinned target, even on another tab.
pub(in crate::writer) struct Owner<'a> {
    pub manager: &'a Organizer,
    pub displayed: &'a Pin,
    pub view: &'a View,
    pub key: &'a str,
    pub selection: &'a Cell<(u64, usize)>,
    pub cancel: &'a AtomicBool,
    // Distinguish refusal before identity lookup from a discarded result.
    pub lookups: &'a Cell<usize>,
}

pub(in crate::writer) struct Notice<'a> {
    pub checkout: &'a Checkout,
    pub head: &'a str,
    pub path: &'a str,
    pub reads: &'static [&'static str],
}

// No Debug or Serialize. Only the test oracle sees the two actual values.
pub(in crate::writer) struct LocalIdentity {
    pub author: String,
    pub committer: String,
}

fn local_value(c: &Checkout, key: &str) -> Result<String, String> {
    // After the sealed grammar has ruled out includes, multiple values,
    // role overrides and custom paths, still require Git's actual origin.
    let output = Command::new("/usr/bin/git")
        .current_dir(&c.path)
        .args([
            "--no-lazy-fetch",
            "config",
            "--no-includes",
            "--null",
            "--show-scope",
            "--show-origin",
            "--get-all",
            key,
        ])
        .output()
        .map_err(|_| INELIGIBLE)?;
    let raw = std::str::from_utf8(&output.stdout).map_err(|_| INELIGIBLE)?;
    let value = raw
        .strip_prefix("local\0file:.git/config\0")
        .and_then(|v| v.strip_suffix('\0'))
        .ok_or(INELIGIBLE)?;
    if !output.status.success()
        || !output.stderr.is_empty()
        || value.is_empty()
        || value.chars().any(char::is_control)
    {
        return Err(INELIGIBLE.into());
    }
    Ok(value.to_owned())
}

fn config_stamp(c: &Checkout) -> Result<(u64, u64, i64, i64), String> {
    settings::verify_member(c)?;
    let meta = std::fs::symlink_metadata(c.git_dir.join("config")).map_err(|_| STALE)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(STALE.into());
    }
    Ok((meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()))
}

impl Owner<'_> {
    pub(in crate::writer) fn inspect(
        &self,
        list: &changes::Reply,
        decide: impl FnOnce(Notice<'_>) -> Choice,
        before_publish: impl FnOnce(),
    ) -> Result<LocalIdentity, String> {
        let selection = self.selection.get();
        let current_owner = || {
            current(self.cancel)?;
            self.view.authorize(self.key)?;
            if self.selection.get() != selection {
                return Err(STALE.to_owned());
            }
            Ok(())
        };
        current_owner()?;
        let pin = self.manager.with_review_pin(Pin::capture)?;
        if !pin.same(self.displayed) {
            return Err(STALE.into());
        }
        let c = &pin.checkout;
        let scratch = std::env::current_dir().map_err(|_| STALE)?;
        let base = scratch.parent().ok_or(STALE)?;
        if !scratch.ends_with("organizer/v1/workspace-check-preflight/run-preflight")
            || std::env::var("SG_CHANGES_MODE").as_deref() != Ok("fixture")
            || std::env::var_os("HOME").as_deref() != Some(base.join("home").as_os_str())
            || std::env::var_os("XDG_CONFIG_HOME").as_deref() != Some(base.join("xdg").as_os_str())
            || std::env::var_os("EMAIL").is_some()
            || c.path.as_os_str() != base.join("repos/Work Target").as_os_str()
            || c.git_dir.as_os_str() != c.path.join(".git").as_os_str()
            || !c.main
            || c.scope.is_some()
        {
            return Err(INELIGIBLE.into());
        }
        let changes::Reply::List {
            rows,
            head: Some(head),
            branch: Some(branch),
            snapshot,
            ..
        } = list
        else {
            return Err(STALE.into());
        };
        let row = rows.get(selection.1).ok_or(STALE)?;
        preview::validate_rows(rows)?;
        if row.index != 'M' || !matches!(row.worktree, ' ' | 'M') || branch != &c.branch {
            return Err(INELIGIBLE.into());
        }
        // Observe metadata only while the choice is outstanding. A policy
        // change here cannot silently become the input to a later read.
        let stamp = config_stamp(c)?;
        let notice = Notice {
            checkout: c,
            head,
            path: &row.path,
            reads: &[
                "Local author and committer names, emails and source keys, including isolated HOME/XDG config and ignore checks",
                "Commit settings, signing requirements and hook presence",
                "Checkout metadata, local objects, index and changed tracked contents",
            ],
        };
        if matches!(decide(notice), Choice::Cancel) {
            return Err(STALE.into());
        }
        current_owner()?;
        let _slot = self.view.history_slot(self.cancel)?;
        if stamp != config_stamp(c)? || !pin.same(&self.manager.with_review_pin(Pin::capture)?) {
            return Err(STALE.into());
        }
        let observed = Observation::read(
            pin,
            preview::Request {
                snapshot: snapshot.clone(),
                rows: vec![selection.1],
                version: Version::Staged,
            },
            self.cancel,
        )?;
        let c = &observed.pin.checkout;
        if &observed.head != head || observed.paths.as_slice() != std::slice::from_ref(&row.path) {
            return Err(STALE.into());
        }
        let check_owner = |model: &mut Workspace| {
            current_owner()?;
            let draft = observed.bind(model)?;
            if local_commit::message_blocker(draft.review_message()?.ok_or(MESSAGE)?).is_some() {
                return Err(MESSAGE.into());
            }
            Ok(())
        };
        self.manager.with_review_pin(check_owner)?;

        // The guard only accepts plain local user.* and no hooks directory.
        // Never consult a custom hook path. The broader policy matrix is
        // exercised separately inside the core's disposable test fixtures.
        self.lookups.set(self.lookups.get() + 1);
        let name = local_value(c, "user.name")?;
        let email = local_value(c, "user.email")?;
        let expected = format!("{name} <{email}>");
        let input = commit_input(c, head, &observed.paths, "", None);
        let review = local_commit::inspect(&input).map_err(|_| INELIGIBLE)?;
        if !review.blockers.is_empty()
            || review.branch != *branch
            || review.head != *head
            || review.staged_paths != observed.paths
            || review.index_hash != observed.index_hash()
            || review.author != expected
            || review.committer != expected
        {
            return Err(INELIGIBLE.into());
        }
        before_publish();
        observed.verify_contents(self.cancel)?;
        if stamp != config_stamp(c)? {
            return Err(STALE.into());
        }
        self.manager.with_review_pin(|model| {
            check_owner(model)?;
            Ok(LocalIdentity {
                author: review.author,
                committer: review.committer,
            })
        })
    }
}
