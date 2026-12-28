//! One family in the primary Manager Practice window. A base choice refers
//! only to a row from the last native reply, never to a revision expression.
use super::{Inspector, View, CANCELED};
use crate::{
    changes::settings::require_local,
    organizer::Organizer,
    reader::Checkout,
    worker::{self, Source},
    workspace::Workspace,
    Host, DENIED,
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use super_git_core::git::log::{
    branches::{self, Snapshot},
    catalog::Entry,
};
use tauri::{State, WebviewWindow};

const EXPIRED: &str = "This branch review expired. Open Branches again.";
const INCOMPLETE: &str =
    "Unavailable. Register the main folder and all linked worktrees in this example first.";
const CHANGED: &str =
    "Unavailable. The registered family, local references or example files changed. Reopen Practice.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    repo: usize,
    revision: u64,
    choice: Option<Choice>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    ticket: String,
    row: usize,
}

#[derive(Serialize)]
pub struct Reply {
    ticket: String,
    repo: usize,
    revision: u64,
    current: usize,
    #[serde(flatten)]
    report: Snapshot,
}

struct Ticket {
    id: String,
    created: Instant,
    repo: usize,
    revision: u64,
    members: Vec<Checkout>,
    report: Snapshot,
}

#[derive(Default)]
pub(super) struct Panel {
    inspector: Inspector,
    previous: Option<Ticket>,
}

impl Panel {
    pub(super) fn cancel(&mut self, generation: u64) {
        if generation >= self.inspector.generation {
            self.inspector.cancel(generation);
            self.previous = None;
        }
    }
    pub(super) fn invalidate(&mut self) {
        self.inspector.stop();
        self.previous = None;
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    members: Vec<Checkout>,
    base: Option<(String, String)>,
}

impl Plan {
    fn entry(member: &Checkout) -> Entry {
        Entry {
            path: member.path.clone(),
            git_dir: member.git_dir.clone(),
            family: member.family.clone(),
            instance: member.instance.clone(),
            member_id: member.member_id.clone(),
            name: member.name.clone(),
            branch: member.branch.clone(),
            main: member.main,
            available: true,
        }
    }

    // The approved sample is not a generic parent-directory grant. Check
    // every path lexically before looking up any endpoint in the filesystem.
    fn scope(&self, root: &Path, selected: &Checkout) -> Result<(), String> {
        if !worker::practice_boundary(root)
            || !root
                .ancestors()
                .nth(2)
                .is_some_and(|p| p.ends_with("branch-manager/organizer/v1"))
            || !self.members.contains(selected)
        {
            return Err(CHANGED.into());
        }
        let groups: &[&[&str]] = &[
            &["Map 1k"],
            &["north/Garden", "north/기록 하나", "north/Second"],
            &["south/Garden", "south/Third"],
        ];
        let group = groups
            .iter()
            .find(|group| {
                group
                    .iter()
                    .any(|s| root.join(s).as_os_str() == selected.path.as_os_str())
            })
            .ok_or(CHANGED)?;
        let common = root.join(group[0]).join(".git");
        if group.len() != self.members.len() {
            return Err(INCOMPLETE.into());
        }
        for (i, name) in group.iter().enumerate() {
            let path = root.join(name);
            let c = self
                .members
                .iter()
                .find(|c| c.path.as_os_str() == path.as_os_str())
                .ok_or(INCOMPLETE)?;
            let admin = if i == 0 {
                c.git_dir.as_os_str() == common.as_os_str()
            } else {
                c.git_dir
                    .parent()
                    .is_some_and(|p| p.as_os_str() == common.join("worktrees").as_os_str())
            };
            if !admin
                || c.main != (i == 0)
                || c.instance != selected.instance
                || c.family != selected.family
                || c.identity.is_empty()
                || c.member_id.is_empty()
                || c.scope
                    .as_ref()
                    .is_some_and(|s| s.root.as_os_str() != root.as_os_str() || s.proof.is_empty())
            {
                return Err(CHANGED.into());
            }
        }
        Ok(())
    }

    pub(crate) fn read(&self, source: &Source) -> Result<Snapshot, String> {
        let Source::Member {
            checkout,
            boundary: Some(root),
            ..
        } = source
        else {
            return Err(CHANGED.into());
        };
        self.scope(root, checkout)?;
        let entries: Vec<_> = self.members.iter().map(Self::entry).collect();
        let verify = || -> Result<(), String> {
            for c in &self.members {
                require_local(&c.path).map_err(|_| CHANGED)?;
                require_local(&c.git_dir).map_err(|_| CHANGED)?;
            }
            // Resolve the exact allowlist before the regular checkout
            // verifier can ask Git about a sibling or a discovery root.
            branches::verify_registered(&entries).map_err(|_| CHANGED)?;
            for c in &self.members {
                c.verify_branch_member(root).map_err(|_| CHANGED)?;
            }
            Ok(())
        };
        verify()?;
        let base = self
            .base
            .as_ref()
            .map(|(name, id)| (name.as_str(), id.as_str()));
        let report = branches::inspect_registered(&entries, base).map_err(|_| CHANGED)?;
        verify()?;
        Ok(report)
    }
}

fn siblings(model: &Workspace, repo: usize) -> Result<Vec<Checkout>, String> {
    model.verify_current()?;
    let selected = model.entry(repo).ok_or(EXPIRED)?;
    let snapshot = model.snapshot();
    let family = snapshot
        .entries
        .iter()
        .find(|e| e.id == repo)
        .ok_or(EXPIRED)?
        .family;
    let mut members = Vec::new();
    for row in snapshot
        .entries
        .iter()
        .filter(|entry| entry.family == family)
    {
        let member = model.entry(row.id).ok_or(EXPIRED)?;
        if member.family != selected.family
            || member.instance != selected.instance
            || members.len() >= 32
        {
            return Err(INCOMPLETE.into());
        }
        members.push(member.clone());
    }
    Ok(members)
}

impl Ticket {
    fn resolve(&self, request: &Request, choice: &Choice) -> Result<(String, String), String> {
        if self.created.elapsed() >= Duration::from_secs(300)
            || self.id != choice.ticket
            || self.repo != request.repo
            || self.revision != request.revision
        {
            return Err(EXPIRED.into());
        }
        let row = self
            .report
            .rows
            .get(choice.row)
            .filter(|r| !r.branch.is_empty())
            .ok_or(EXPIRED)?;
        Ok((row.branch.clone(), row.sha.clone()))
    }
}

impl View {
    fn branches(
        &self,
        manager: &Organizer,
        key: &str,
        generation: u64,
        request: Request,
    ) -> Result<Reply, String> {
        let (job, previous) = {
            let mut window = self.review_state(key)?;
            let panel = &mut window.reviews.branches;
            let job = panel.inspector.reserve(generation, &self.pending)?;
            (job, panel.previous.take())
        };
        let base = request
            .choice
            .as_ref()
            .map(|choice| previous.as_ref().ok_or(EXPIRED)?.resolve(&request, choice))
            .transpose()?;
        let repo = request.repo;
        let revision = request.revision;
        let members = manager.with_layout(revision, |model| siblings(model, repo))?;
        if base.is_some() && previous.as_ref().is_none_or(|p| p.members != members) {
            return Err(EXPIRED.into());
        }
        let grant = manager.grant(repo)?;
        let Source::Member {
            checkout,
            boundary: Some(root),
            ..
        } = &grant.source
        else {
            return Err(DENIED.into());
        };
        let plan = Plan {
            members: members.clone(),
            base: base.clone(),
        };
        plan.scope(root, checkout)?;
        let report = {
            let _permit = self.worker.lock().map_err(|_| CANCELED)?;
            if job.cancel.load(Ordering::Acquire) {
                return Err(CANCELED.into());
            }
            manager.verify_sample().map_err(|_| CHANGED)?;
            let result = worker::branches(&grant.source, plan, &job.cancel);
            manager.verify_sample().map_err(|_| CHANGED)?;
            result?
        };

        let current = report
            .rows
            .iter()
            .position(|r| {
                r.path
                    .as_ref()
                    .is_some_and(|p| p.as_os_str() == checkout.path.as_os_str())
            })
            .ok_or(CHANGED)?;
        if let Some((name, sha)) = base {
            let old = previous.ok_or(EXPIRED)?.report;
            // Only the reachability column may change across a comparison.
            if name != report.base
                || sha != report.base_sha
                || old.rows.len() != report.rows.len()
                || old
                    .rows
                    .into_iter()
                    .zip(&report.rows)
                    .any(|(mut prior, now)| {
                        prior.merged = now.merged;
                        prior != *now
                    })
            {
                return Err(EXPIRED.into());
            }
        }
        // Organizer -> window, identical to the other independent panels.
        manager.with_layout(revision, |model| {
            if siblings(model, repo)? != members {
                return Err(EXPIRED.into());
            }
            let mut window = self.review_state(key)?;
            let panel = &mut window.reviews.branches;
            panel.inspector.complete(&job)?;
            let ticket = uuid::Uuid::new_v4().to_string();
            let reply = Reply {
                ticket: ticket.clone(),
                repo,
                revision,
                current,
                report,
            };
            if serde_json::to_vec(&reply).map_err(|_| CHANGED)?.len() > 2 * 1024 * 1024 {
                return Err(CHANGED.into());
            }
            panel.previous = Some(Ticket {
                id: ticket,
                repo,
                revision,
                created: Instant::now(),
                members,
                report: reply.report.clone(),
            });
            Ok(reply)
        })
    }
}

#[tauri::command]
pub async fn manager_branches(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: Request,
) -> Result<Reply, String> {
    let manager = host.manager(&window, &session)?;
    if !manager.practice() {
        return Err(DENIED.into());
    }
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        view.branches(&manager, &session, generation, request)
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicUsize, Arc};
    use super_git_core::git::log::branches::{Row, Status};

    fn ticket() -> Ticket {
        let sha = "a".repeat(40);
        let row = Row {
            branch: "main".into(),
            sha: sha.clone(),
            status: Status::Clean,
            upstream: None,
            subject: String::new(),
            authored_at: String::new(),
            committed_at: String::new(),
            merged: Some(true),
            path: None,
            main: true,
            locked: false,
        };
        Ticket {
            id: "issued".into(),
            created: Instant::now(),
            repo: 3,
            revision: 5,
            members: vec![],
            report: Snapshot {
                base: "main".into(),
                base_sha: sha,
                rows: vec![row],
            },
        }
    }

    #[test]
    fn no_renderer_coordinates_or_git_expressions() {
        for data in [
            r#"{"repo":3,"revision":5,"path":"/example","choice":null}"#,
            r#"{"repo":3,"revision":5,"base":"main"}"#,
            r#"{"repo":3,"revision":5,"choice":{"ticket":"t","row":0,"sha":"abc"}}"#,
            r#"{"repo":3,"revision":5,"choice":{"ticket":"t","row":-1}}"#,
        ] {
            assert!(serde_json::from_str::<Request>(data).is_err());
        }
    }

    #[test]
    fn reject_detached_and_expired_rows_even_with_the_same_full_id() {
        let request = Request {
            repo: 3,
            revision: 5,
            choice: None,
        };
        let choice = Choice {
            ticket: "issued".into(),
            row: 0,
        };
        let mut active = ticket();
        assert_eq!(
            active.resolve(&request, &choice).unwrap(),
            ("main".into(), "a".repeat(40))
        );
        active.report.rows[0].branch.clear();
        assert!(active.resolve(&request, &choice).is_err());
        let mut old = ticket();
        old.created -= Duration::from_secs(301);
        assert!(old.resolve(&request, &choice).is_err());
    }

    #[test]
    fn a_late_worker_cannot_replace_a_newer_ticket_or_resurrect_a_closed_panel() {
        let mut panel = Panel::default();
        let pending = Arc::new(AtomicUsize::new(0));
        let previous = panel.inspector.reserve(1, &pending).unwrap();
        let next = panel.inspector.reserve(2, &pending).unwrap();
        assert!(previous.cancel.load(Ordering::Acquire));
        assert!(panel.inspector.complete(&previous).is_err());
        panel.inspector.complete(&next).unwrap();
        panel.previous = Some(ticket());
        panel.cancel(1);
        assert!(panel.previous.is_some());
        panel.cancel(3);
        assert!(panel.previous.is_none());
        assert!(panel.inspector.reserve(3, &pending).is_err());
        let late = panel.inspector.reserve(4, &pending).unwrap();
        panel.invalidate();
        assert!(late.cancel.load(Ordering::Acquire));
        assert!(panel.inspector.complete(&late).is_err());
    }
}
