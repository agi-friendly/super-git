//! The normal application never compiles this module. The native owner
//! consumes one bounded group and authorizes only a generated destination.
use super::{fixture::Fixture, *};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const AGE: Duration = Duration::from_secs(300);
const LOGIN: &str = "The disposable login is not available. Start a fresh HTTPS practice.";
const UNCERTAIN: &str =
    "The last outcome is unclear. Check local refs. This session cannot start another transfer.";

pub(super) struct Lab {
    fixture: Fixture,
    check: bool,
    login_used: AtomicBool,
    unresolved: AtomicBool,
    last: Mutex<HashMap<String, Receipt>>,
}
pub(super) struct Ticket {
    token: String,
    issued: Instant,
    revision: u64,
    groups: Vec<Vec<Member>>,
    selected: Vec<Option<Plan>>,
}
struct Plan {
    approval: String,
    origin: String,
    key: String,
    destination: String,
    name: String,
    targets: Vec<Target>,
    group: Group,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

impl Job<'_> {
    pub(super) fn dispatch(&self, issued: Instant) -> Result<(), String> {
        // Cancellation and dispatch are serialized under the same short
        // lock. A close after this point must not report cancellation.
        let mut owner = self.service.owner.lock().map_err(|_| STALE)?;
        self.current()?;
        if owner.key != self.key
            || owner.generation != self.generation
            || owner.dispatched
            || owner
                .active
                .as_ref()
                .is_none_or(|active| !Arc::ptr_eq(active, &self.cancel))
            || issued.elapsed() >= AGE
        {
            return Err(STALE.into());
        }
        owner.dispatched = true;
        Ok(())
    }
}

impl Service {
    pub(crate) fn open(profile: &Path, check: bool) -> Result<(Self, Organizer), String> {
        let fixture = Fixture::prepare(profile)?;
        let root = fixture.root();
        let mut entries = Vec::new();
        for name in ["atlas", "comet", "beacon"] {
            entries.extend(Library::preview_family(&root.join(name), Some(root))?);
        }
        if entries.len() != 4 {
            return Err(BLOCKED.into());
        }
        let mut ordered = Vec::new();
        for name in ["atlas", "comet", "beacon", "Atlas Review"] {
            let i = entries
                .iter()
                .position(|entry| entry.path.as_os_str() == root.join(name).as_os_str())
                .ok_or(STALE)?;
            let c = entries.remove(i);
            if c.main != (name != "Atlas Review") || c.scope.is_some() {
                return Err(STALE.into());
            }
            ordered.push(c);
        }
        let manager = Organizer::fetch_fixture(profile, root, ordered)?;
        fixture.verify()?;
        let service = Self {
            owner: Mutex::default(),
            busy: AtomicBool::new(false),
            lab: Lab {
                fixture,
                check,
                login_used: AtomicBool::new(false),
                unresolved: AtomicBool::new(false),
                last: Mutex::default(),
            },
        };
        Ok((service, manager))
    }
}

impl Lab {
    fn plan(&self, id: usize, members: &[Member]) -> Result<Plan, String> {
        self.fixture.verify()?;
        let root = self.fixture.root();
        let (mut group, targets) = Group::inspect(members, Some(root));
        let targets = targets.ok_or(BLOCKED)?;
        let name = match targets[0].path.file_name().and_then(|s| s.to_str()) {
            Some("Atlas Review" | "atlas") => "atlas",
            Some("comet") => "comet",
            Some("beacon") => "beacon",
            _ => return Err(BLOCKED.into()),
        };
        let destination = self.fixture.destination(name)?;
        let report = space_fetch::preview(&targets).map_err(|_| BLOCKED)?;
        if report.source() != Some(&destination)
            || report.is_demo() != self.fixture.https()
            || report.transport()
                != if self.fixture.https() {
                    "https"
                } else {
                    "local"
                }
        {
            return Err(BLOCKED.into());
        }
        self.fixture.verify()?;
        group.accept(&report);
        if group.blocked.is_some() {
            return Err(BLOCKED.into());
        }
        group.id = id;
        let mut scope = targets
            .iter()
            .map(|t| (&t.family, &t.instance, &t.member_id, &t.branch, &t.upstream))
            .collect::<Vec<_>>();
        scope.sort_unstable();
        let key = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(report.origin_id(), scope)).map_err(|_| STALE)?)
        );
        Ok(Plan {
            approval: report.plan_id().into(),
            origin: report.origin_id().into(),
            key,
            destination,
            name: name.into(),
            targets,
            group,
        })
    }

    pub(super) fn review(
        &self,
        job: &Job<'_>,
        manager: &Organizer,
        revision: u64,
        groups: &[Vec<Member>],
    ) -> Result<(Vec<Group>, String), String> {
        self.fixture.verify()?;
        manager.with_layout(revision, |m| m.verify_current())?;
        let mut selected = Vec::new();
        let mut rows = Vec::new();
        for (id, entries) in groups.iter().enumerate() {
            job.current()?;
            let plan = self.plan(id, entries).ok();
            let mut row = plan
                .as_ref()
                .map_or_else(|| Group::unavailable(entries, BLOCKED), |p| p.group.clone());
            row.id = id;
            if let Some(p) = &plan {
                row.previous = self.last.lock().map_err(|_| STALE)?.get(&p.key).cloned();
                if self.unresolved.load(Ordering::Acquire) {
                    row.blocked = Some(UNCERTAIN.into());
                } else if p.needs_login() && self.login_used.load(Ordering::Acquire) {
                    row.blocked = Some(LOGIN.into());
                }
            }
            selected.push(if row.blocked.is_some() { None } else { plan });
            rows.push(row);
        }
        self.fixture.verify()?;
        if inventory(manager, revision)? != groups {
            return Err(STALE.into());
        }
        let token = Uuid::new_v4().to_string();
        let mut owner = job.service.owner.lock().map_err(|_| STALE)?;
        job.current()?;
        owner.ticket = Some(Ticket {
            token: token.clone(),
            issued: Instant::now(),
            revision,
            groups: groups.to_owned(),
            selected,
        });
        Ok((rows, token))
    }

    pub(super) fn run(
        &self,
        job: &Job<'_>,
        manager: &Organizer,
        mut ticket: Ticket,
        token: String,
        id: usize,
        ask: impl FnOnce(String, Arc<AtomicBool>) -> bool,
    ) -> Result<Reply, String> {
        if token != ticket.token || token.is_empty() || self.unresolved.load(Ordering::Acquire) {
            return Err(STALE.into());
        }
        let plan = ticket
            .selected
            .get_mut(id)
            .and_then(Option::take)
            .ok_or(STALE)?;
        let verify = || -> Result<(), String> {
            job.current()?;
            if ticket.issued.elapsed() >= AGE
                || inventory(manager, ticket.revision)? != ticket.groups
            {
                return Err(STALE.into());
            }
            manager.with_layout(ticket.revision, |m| m.verify_current())?;
            let again = self.plan(id, &ticket.groups[id])?;
            if plan.approval != again.approval
                || plan.key != again.key
                || plan.group != again.group
                || plan.destination != again.destination
                || ticket.issued.elapsed() >= AGE
            {
                return Err(STALE.into());
            }
            job.current()
        };
        verify()?;
        if self.check || !ask(plan.text()?, job.cancel.clone()) {
            return Ok(Reply::Cancelled);
        }
        verify()?;
        let login = if plan.needs_login() {
            if self.login_used.swap(true, Ordering::AcqRel) {
                return Err(LOGIN.into());
            }
            let login = example_credential()?;
            verify()?;
            Some(login)
        } else {
            None
        };
        let attempt = Uuid::new_v4().to_string();
        // Never hold the UI or profile lock while asking for consent.
        // Once dispatched, a close request cannot abort the transaction.
        let receipt = manager.with_layout(ticket.revision, |model| {
            model.verify_current()?;
            self.fixture.verify()?;
            job.current()?;
            if ticket.issued.elapsed() >= AGE || self.unresolved.swap(true, Ordering::AcqRel) {
                return Err(STALE.into());
            }
            self.persist(&attempt, &plan.key, "intent", &Receipt::empty("unknown"))?;
            let mut result = if job.current().is_err()
                || ticket.issued.elapsed() >= AGE
                || self.fixture.verify().is_err()
                || model.verify_current().is_err()
                || job.dispatch(ticket.issued).is_err()
            {
                Receipt::empty("failed")
            } else {
                plan.execute(login)
            };
            if self.fixture.verify().is_err()
                || model.verify_current().is_err()
                || self
                    .persist(&attempt, &plan.key, "result", &result)
                    .is_err()
            {
                result = Receipt::empty("unknown");
            }
            self.last
                .lock()
                .map_err(|_| UNCERTAIN)?
                .insert(plan.key.clone(), result.clone());
            if result.state != "unknown" {
                self.unresolved.store(false, Ordering::Release);
            }
            Ok(result)
        })?;
        job.current()?;
        Ok(Reply::Result { group: id, receipt })
    }

    fn persist(&self, id: &str, key: &str, phase: &str, receipt: &Receipt) -> Result<(), String> {
        // Only the source-bound scope digest, observation and opaque attempt
        // ID survive a failure. Never store URLs, patches, plans or logins.
        let state = self.fixture.root().parent().ok_or(UNCERTAIN)?.join("state");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(state.join(format!("{id}.{phase}.json")))
            .map_err(|_| UNCERTAIN)?;
        let data = serde_json::to_vec(&("fetch.v1", id, key, receipt)).map_err(|_| UNCERTAIN)?;
        file.write_all(&data)
            .and_then(|_| file.sync_all())
            .and_then(|_| File::open(&state)?.sync_all())
            .map_err(|_| UNCERTAIN.into())
    }
}

impl Plan {
    fn needs_login(&self) -> bool {
        self.group.transport.as_deref() == Some("https") && self.name == "atlas"
    }

    fn text(&self) -> Result<String, String> {
        let transport = if self.group.transport.as_deref() == Some("https") {
            "Loopback HTTPS"
        } else {
            "Local bare repository"
        };
        let login = if self.needs_login() {
            "Generated one-use login for this Atlas example only."
        } else {
            "No login."
        };
        let mut text = format!(
            "{transport}\n\nExact origin\n{}\n{login}\n\nOnly the listed tracking refs may advance or be created. No tags, pruning, checkout or pull.\n",
            self.destination
        );
        for target in &self.targets {
            let source = target
                .upstream
                .strip_prefix("refs/remotes/origin/")
                .ok_or(STALE)?;
            text.push_str(&format!(
                "\n{}\n{} at {}\nrefs/heads/{source} → {}\nPrevious tip  {}\n",
                target.path.to_str().ok_or(STALE)?,
                target.branch,
                target.head,
                target.upstream,
                target.upstream_tip.as_deref().unwrap_or("not yet present")
            ));
        }
        if self.group.incremental {
            text.push_str("\nOnly previously verified tips for these upstreams may be sent.");
        }
        if text.chars().any(|c| {
            (c.is_control() && c!='\n') || matches!(c,
                '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}')
        }) {
            return Err(BLOCKED.into());
        }
        Ok(text)
    }

    fn execute(&self, login: Option<space_fetch::Credential>) -> Receipt {
        let outcome = space_fetch::execute(&self.targets, &self.approval, true, login);
        match outcome {
            Ok(report) => self
                .result(&report)
                .unwrap_or_else(|| Receipt::empty("unknown")),
            Err(e) if e.outcome == "failed" => Receipt::empty("failed"),
            Err(_) => Receipt::empty("unknown"),
        }
    }
    fn result(&self, report: &Report) -> Option<Receipt> {
        if report.plan_id() != self.approval
            || report.origin_id() != self.origin
            || report.source() != Some(self.destination.as_str())
            || report.remote() != "origin"
            || report.is_demo() != (self.group.transport.as_deref() == Some("https"))
            || Some(report.transport()) != self.group.transport.as_deref()
            || report.incremental() != self.group.incremental
        {
            return None;
        }
        let mut expected = self
            .targets
            .iter()
            .map(|t| (t.upstream.as_str(), t.upstream_tip.as_ref()))
            .collect::<BTreeMap<_, _>>();
        let mut updates = vec![];
        for r in report.updates() {
            if expected.remove(r.upstream.as_str())? != r.before.as_ref()
                || !valid_sha(&r.after)
                || (r.before.as_ref() == Some(&r.after)) != (r.count == 0)
            {
                return None;
            }
            updates.push(Change {
                upstream: r.upstream.clone(),
                before: r.before.clone(),
                after: r.after.clone(),
                count: r.count,
            });
        }
        let changed = updates.iter().any(|it| it.count > 0);
        if !expected.is_empty()
            || updates.is_empty()
            || report.state() != if changed { "updated" } else { "unchanged" }
        {
            return None;
        }
        let transfer = report.transfer();
        if transfer.is_some() != report.is_demo() {
            return None;
        }
        Some(Receipt {
            time: now(),
            state: report.state().into(),
            updates,
            bytes: transfer.map(|v| v.pack_bytes),
            objects: transfer.map(|v| v.objects),
        })
    }
}

impl Receipt {
    fn empty(state: &str) -> Self {
        Self {
            time: now(),
            state: state.into(),
            updates: vec![],
            bytes: None,
            objects: None,
        }
    }
}
fn valid_sha(sha: &str) -> bool {
    sha.len() == 40
        && sha
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && sha.bytes().any(|b| b != b'0')
}

fn example_credential() -> Result<space_fetch::Credential, String> {
    // The synthetic broker can issue exactly one disposable login. It
    // never receives the URL and cannot select an arbitrary destination.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .spawn(move || {
            let read = || -> Result<space_fetch::Credential, String> {
                let mut output = io::stdout().lock();
                writeln!(output, "SG_FETCH_LOGIN")
                    .and_then(|_| output.flush())
                    .map_err(|_| LOGIN)?;
                drop(output);
                let mut bytes = Vec::new();
                io::stdin()
                    .lock()
                    .take(2049)
                    .read_to_end(&mut bytes)
                    .map_err(|_| LOGIN)?;
                let parsed = if bytes.len() <= 2048 && bytes.last() == Some(&b'\n') {
                    serde_json::from_slice(&bytes).ok()
                } else {
                    None
                };
                bytes.fill(0);
                parsed.ok_or_else(|| LOGIN.into())
            };
            let _ = tx.send(read());
        })
        .map_err(|_| LOGIN)?;
    rx.recv_timeout(Duration::from_secs(10))
        .map_err(|_| LOGIN)?
}
