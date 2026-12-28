//! An Open Tabs review is a local observation. The standard target has
//! no request variant, credential input or code path to start a transfer.
use crate::{
    organizer::Organizer,
    overview,
    reader::{Checkout, Library},
    session::View,
    Host, DENIED,
};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use super_git_core::git::{
    log,
    space_fetch::{self, Report, Target},
};
use tauri::{State, WebviewWindow};

#[cfg(feature = "fetch-practice")]
mod consent;
#[cfg(feature = "fetch-practice")]
mod fixture;
#[cfg(feature = "fetch-practice")]
mod practice;
#[cfg(test)]
mod tests;

const LIMIT: &str =
    "Review one to four worktrees per origin. Close extra tabs in this family first.";
const STALE: &str = "Open Tabs or checkout evidence changed. Review again.";
const BLOCKED: &str = "Cannot verify this group's checkout or local origin settings.";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    pub(crate) repo: usize,
    pub(crate) checkout: Checkout,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Observation {
    repo: usize,
    branch: Option<String>,
    head: Option<String>,
    upstream: Option<String>,
    tip: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Group {
    id: usize,
    members: Vec<Observation>,
    transport: Option<String>,
    host: Option<String>,
    incremental: bool,
    blocked: Option<String>,
    previous: Option<Receipt>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    time: u64,
    state: String,
    updates: Vec<Change>,
    bytes: Option<u64>,
    objects: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Change {
    upstream: String,
    before: Option<String>,
    after: String,
    count: u64,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Review {
        revision: u64,
    },
    Cancel {},
    #[cfg(feature = "fetch-practice")]
    #[serde(rename = "request")]
    Confirm {
        token: String,
        group: usize,
    },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Reply {
    Review {
        revision: u64,
        token: String,
        groups: Vec<Group>,
    },
    Cancelled,
    #[cfg(feature = "fetch-practice")]
    Result {
        group: usize,
        receipt: Receipt,
    },
}

fn observe(
    member: &Member,
    boundary: Option<&std::path::Path>,
) -> Result<Observation, &'static str> {
    let c = &member.checkout;
    for path in [&c.path, &c.git_dir] {
        crate::changes::settings::require_local(path).map_err(|_| BLOCKED)?;
    }
    let library = Library::checkout_bound(c, member.repo, boundary).map_err(|_| BLOCKED)?;
    let summary = overview::inspect(&library, member.repo).map_err(|_| BLOCKED)?;
    let current = library.catalog();
    let [repo] = current.as_slice() else {
        return Err(BLOCKED);
    };
    if repo.identity != c.identity || library.location(member.repo).map_err(|_| BLOCKED)? != *c {
        return Err(STALE);
    }
    match summary.tracking.as_str() {
        "remote" | "missing" => (),
        "unborn" => return Err("Create an initial commit before fetching."),
        "detached" => return Err("Detached HEAD has no checked-out tracking branch."),
        "none" => return Err("A checked-out branch in this group has no upstream."),
        "local" => return Err("The configured upstream is local."),
        _ => return Err("The upstream could not be verified."),
    }
    let upstream = summary
        .upstream
        .filter(|s| s.starts_with("refs/remotes/origin/"))
        .ok_or("Only standard origin tracking branches are supported.")?;
    Ok(Observation {
        repo: repo.id,
        branch: repo.branch.clone(),
        head: repo.head.clone(),
        upstream: Some(upstream),
        tip: summary.upstream_tip,
    })
}

impl Group {
    fn unavailable(input: &[Member], reason: &str) -> Self {
        Self {
            id: 0,
            members: input
                .iter()
                .map(|item| Observation {
                    repo: item.repo,
                    branch: None,
                    head: None,
                    upstream: None,
                    tip: None,
                })
                .collect(),
            transport: None,
            host: None,
            incremental: false,
            blocked: Some(reason.into()),
            previous: None,
        }
    }
    fn inspect(
        input: &[Member],
        boundary: Option<&std::path::Path>,
    ) -> (Self, Option<Vec<Target>>) {
        if !(1..=4).contains(&input.len()) {
            return (Self::unavailable(input, LIMIT), None);
        }
        let mut result = Self::unavailable(input, BLOCKED);
        let mut targets = vec![];
        let first = &input[0].checkout;
        for (position, member) in input.iter().enumerate() {
            let c = &member.checkout;
            if c.family != first.family
                || c.instance != first.instance
                || input[..position]
                    .iter()
                    .any(|old| old.repo == member.repo || old.checkout.git_dir == c.git_dir)
            {
                return (result, None);
            }
            let obs = match observe(member, boundary) {
                Ok(obs) => obs,
                Err(reason) => {
                    result.blocked = Some(reason.into());
                    return (result, None);
                }
            };
            let (Some(branch), Some(head), Some(upstream)) =
                (&obs.branch, &obs.head, &obs.upstream)
            else {
                return (result, None);
            };
            if log::worktree_generation(&c.path, &c.git_dir).ok().as_ref() != Some(&c.member_id) {
                return (result, None);
            }
            targets.push(Target {
                path: c.path.clone(),
                git_dir: c.git_dir.clone(),
                family: c.family.clone(),
                instance: c.instance.clone(),
                member_id: c.member_id.clone(),
                branch: branch.clone(),
                head: head.clone(),
                upstream: upstream.clone(),
                upstream_tip: obs.tip.clone(),
            });
            result.members[position] = obs;
        }
        (result, Some(targets))
    }
    fn accept(&mut self, report: &Report) {
        if report.state() != "ready" || report.remote() != "origin" {
            return;
        }
        // A validated host is enough for offline readiness. Paths, credentials
        // and approval or provenance IDs never cross the display boundary.
        self.host = report
            .source()
            .and_then(|s| s.strip_prefix("https://"))
            .and_then(|s| s.split_once('/'))
            .map(|(host, _)| host.into());
        self.transport = Some(report.transport().into());
        self.incremental = report.incremental();
        self.blocked = None;
    }
}

// The ordinary worker must never dereference a configured local remote or
// inherit demo trust. Even a positive result has no transferable authority.
pub(crate) fn offline(input: &[Member]) -> Group {
    let (mut group, targets) = Group::inspect(input, None);
    if let Some(targets) = targets {
        match space_fetch::preview_https(&targets) {
            Ok(report) if report.transport() == "https" && !report.is_demo() => {
                group.accept(&report)
            }
            Err(failure) => group.blocked = Some(failure.message.into()),
            _ => (),
        }
    }
    group
}

fn inventory(manager: &Organizer, revision: u64) -> Result<Vec<Vec<Member>>, String> {
    manager.with_layout(revision, |model| {
        let tabs = model.snapshot().tabs;
        if !(1..=32).contains(&tabs.len()) {
            return Err(STALE.into());
        }
        let mut groups: Vec<Vec<Member>> = Vec::new();
        for repo in tabs {
            let checkout = model.entry(repo).ok_or(STALE)?.clone();
            // The current policy accepts exactly one remote, origin. Keep
            // the whole family together, including any unavailable member.
            let peers = groups.iter_mut().find(|g| {
                g[0].checkout.family == checkout.family
                    && g[0].checkout.instance == checkout.instance
            });
            let member = Member { repo, checkout };
            if let Some(peers) = peers {
                peers.push(member);
            } else {
                groups.push(vec![member]);
            }
        }
        Ok(groups)
    })
}

#[derive(Default)]
struct Owner {
    key: String,
    generation: u64,
    active: Option<Arc<AtomicBool>>,
    dispatched: bool,
    #[cfg(feature = "fetch-practice")]
    ticket: Option<practice::Ticket>,
}

#[cfg_attr(not(feature = "fetch-practice"), derive(Default))]
pub(crate) struct Service {
    owner: Mutex<Owner>,
    busy: AtomicBool,
    #[cfg(feature = "fetch-practice")]
    lab: practice::Lab,
}

struct Job<'a> {
    service: &'a Service,
    cancel: Arc<AtomicBool>,
    view: &'a View,
    key: &'a str,
    #[cfg(feature = "fetch-practice")]
    generation: u64,
}

impl Job<'_> {
    fn current(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        self.view.authorize(self.key)
    }
}
impl Drop for Job<'_> {
    fn drop(&mut self) {
        if let Ok(mut owner) = self.service.owner.lock() {
            owner.active = None;
            owner.dispatched = false;
        }
        self.service.busy.store(false, Ordering::Release);
    }
}

impl Service {
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
    pub fn revoke(&self) {
        if let Ok(mut owner) = self.owner.lock() {
            if owner.dispatched {
                return;
            }
            if let Some(flag) = &owner.active {
                flag.store(true, Ordering::Release);
            }
            *owner = Owner::default();
        }
    }
    fn handle(
        &self,
        manager: &Organizer,
        view: &View,
        key: &str,
        generation: u64,
        request: Request,
        #[cfg(feature = "fetch-practice")] ask: impl FnOnce(String, Arc<AtomicBool>) -> bool,
    ) -> Result<Reply, String> {
        view.authorize(key)?;
        #[cfg(not(feature = "fetch-practice"))]
        if manager.practice() {
            return Err(DENIED.into());
        }
        #[cfg(feature = "fetch-practice")]
        let prior;
        let job = {
            let mut owner = self.owner.lock().map_err(|_| STALE)?;
            if owner.dispatched {
                return Err("A confirmed transfer is finishing.".into());
            }
            if generation == 0
                || generation > 9_007_199_254_740_991
                || (owner.key == key && generation <= owner.generation)
            {
                return Err(STALE.into());
            }
            if owner.key != key {
                if let Some(active) = &owner.active {
                    active.store(true, Ordering::Release);
                }
                *owner = Owner {
                    key: key.to_owned(),
                    ..Owner::default()
                };
            }
            owner.generation = generation;
            #[cfg(feature = "fetch-practice")]
            {
                prior = owner.ticket.take();
            }
            if matches!(request, Request::Cancel {}) {
                if let Some(active) = &owner.active {
                    active.store(true, Ordering::Release);
                }
                return Ok(Reply::Cancelled);
            }
            if self.busy.swap(true, Ordering::AcqRel) {
                return Err("Wait for the current review to finish.".into());
            }
            let cancel = Arc::new(AtomicBool::new(false));
            owner.active = Some(cancel.clone());
            Job {
                view,
                key,
                service: self,
                #[cfg(feature = "fetch-practice")]
                generation,
                cancel,
            }
        };
        job.current()?;
        match request {
            Request::Cancel {} => unreachable!(),
            #[cfg(feature = "fetch-practice")]
            Request::Confirm { token, group } => {
                self.lab
                    .run(&job, manager, prior.ok_or(STALE)?, token, group, ask)
            }
            Request::Review { revision } => {
                let members = inventory(manager, revision)?;
                #[cfg(feature = "fetch-practice")]
                let (groups, token) = self.lab.review(&job, manager, revision, &members)?;
                #[cfg(not(feature = "fetch-practice"))]
                let (groups, token) = {
                    let mut groups = Vec::new();
                    let started = std::time::Instant::now();
                    for (id, input) in members.iter().enumerate() {
                        job.current()?;
                        let mut group = if input.len() > 4 {
                            Group::unavailable(input, LIMIT)
                        } else if started.elapsed().as_secs() >= 45 {
                            Group::unavailable(
                                input,
                                "Review time limit reached. Try a smaller set of tabs.",
                            )
                        } else {
                            crate::worker::fetch_review(input, &job.cancel)
                                .unwrap_or_else(|_| Group::unavailable(input, BLOCKED))
                        };
                        group.id = id;
                        groups.push(group);
                    }
                    (groups, String::new())
                };
                if inventory(manager, revision)? != members {
                    return Err(STALE.into());
                }
                job.current()?;
                Ok(Reply::Review {
                    revision,
                    token,
                    groups,
                })
            }
        }
    }
}

#[tauri::command]
pub async fn fetch_review(
    window: WebviewWindow,
    host: State<'_, Host>,
    session: String,
    generation: u64,
    request: Request,
) -> Result<Reply, String> {
    let manager = host.manager(&window, &session)?;
    let service = host.fetch.clone();
    let view = host.views[0].clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.handle(
            &manager,
            &view,
            &session,
            generation,
            request,
            #[cfg(feature = "fetch-practice")]
            |text, flag| consent::approve(&window, text, flag),
        )
    })
    .await
    .map_err(|_| DENIED)?
}
