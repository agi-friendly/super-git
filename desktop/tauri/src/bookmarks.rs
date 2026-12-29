//! Explicit references to a displayed row, separate from reading hints,
//! link membership, review checkpoints and the pinned editor.
mod clock;
mod pins;
pub(crate) use pins::publish_pin;
use pins::{Pin, PinItem};
#[cfg(test)]
mod tests;
pub(crate) use clock::{Clock, Sample};

use crate::{links, reader::Checkout, revision::Anchor, workspace::Workspace};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use uuid::Uuid;

const LIMIT: usize = 128;

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| {
        id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
            && id.to_string() == value
    })
}

const INVALID: &str = "Cannot verify saved bookmarks. The original profile was preserved.";
const STALE: &str = "Bookmarks or the active checkout changed. Reopen Bookmarks.";
const CLOCK: &str = "Clock changed. Check the system time before saving a bookmark.";
const FULL: &str = "Remove a bookmark before saving another (128 maximum).";

// Durations are fixed intervals from the original host timestamp. Only
// these choices cross IPC; the renderer never supplies a deadline.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Period {
    #[default]
    #[serde(rename = "24h")]
    Day,
    #[serde(rename = "3d")]
    ThreeDays,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    ThirtyDays,
    #[serde(rename = "forever")]
    Forever,
}

impl Period {
    // Serde also accepts externally tagged enum objects by default.
    // IPC and the profile use a single string from this fixed vocabulary.
    fn parse<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = String::deserialize(d)?;
        Self::deserialize(serde::de::value::StringDeserializer::new(value))
    }

    fn is_day(&self) -> bool {
        *self == Self::Day
    }

    fn deadline(self, created: u64) -> Result<Option<u64>, String> {
        let days = match self {
            Self::Day => 1,
            Self::ThreeDays => 3,
            Self::Week => 7,
            Self::ThirtyDays => 30,
            Self::Forever => return Ok(None),
        };
        let end = created
            .checked_add(days * clock::TTL_MS)
            .filter(|ms| *ms <= clock::LAST_UTC_MS)
            .ok_or(CLOCK)?;
        Ok(Some(end))
    }
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub ticket: String,
    pub row: usize,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    List {},
    Pins {},
    Attach {
        revision: u64,
        row: Row,
        layout: u64,
        target: usize,
        token: String,
    },
    #[serde(rename = "visitPin")]
    VisitPin {
        revision: u64,
        id: String,
        row: Row,
        layout: u64,
        target: usize,
        token: String,
    },
    #[serde(rename = "removePin")]
    RemovePin {
        revision: u64,
        id: String,
    },
    Save {
        revision: u64,
        row: Row,
    },
    Visit {
        revision: u64,
        id: String,
        row: Row,
    },
    Remove {
        revision: u64,
        id: String,
    },
    Retention {
        revision: u64,
        id: String,
        row: Row,
        #[serde(deserialize_with = "Period::parse")]
        duration: Period,
        #[serde(rename = "setDefault")]
        set_default: bool,
    },
}

impl Request {
    pub fn row(&self) -> Option<&Row> {
        match self {
            Self::Save { row, .. }
            | Self::Visit { row, .. }
            | Self::Retention { row, .. }
            | Self::Attach { row, .. }
            | Self::VisitPin { row, .. } => Some(row),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    repo: usize,
    binding: String,
    scope: String,
    branch: Option<String>,
    sha: String,
    evidence: Option<String>,
}

impl Key {
    pub fn new(row: &Anchor, checkout: &Checkout) -> Result<Self, String> {
        if row.identity != checkout.identity || row.snapshot.is_empty() {
            return Err(STALE.into());
        }
        // HEAD can advance on the original branch. A detached HEAD or
        // named/aggregate scope has no such shortcut for a moved ref.
        let evidence = if row.scope == "HEAD" && row.branch.is_some() {
            None
        } else {
            Some(digest(&row.snapshot)?)
        };
        Ok(Self {
            repo: row.repo,
            binding: links::bookmark_binding(checkout)?,
            scope: row.scope.clone(),
            branch: row.branch.clone(),
            sha: row.selection.clone(),
            evidence,
        })
    }

    // A changed proof for the same visible key needs explicit removal.
    // It must not create an indistinguishable, freshly dated second record.
    fn label(&self) -> (usize, &str, Option<&str>, &str) {
        (self.repo, &self.scope, self.branch.as_deref(), &self.sha)
    }

    fn valid(&self) -> bool {
        let hex = |s: &str| {
            s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        self.repo < 8192
            && self.binding.len() == 64
            && hex(&self.binding)
            && matches!(self.sha.len(), 40 | 64)
            && hex(&self.sha)
            && !self.scope.is_empty()
            && self.scope.len() <= 1024
            && !self.scope.chars().any(char::is_control)
            && self.branch.as_ref().is_none_or(|b| {
                !b.is_empty() && b.len() <= 4096 && !b.chars().any(char::is_control)
            })
            && match &self.evidence {
                None => self.scope == "HEAD" && self.branch.is_some(),
                Some(id) => {
                    (self.scope != "HEAD" || self.branch.is_none()) && id.len() == 64 && hex(id)
                }
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Saved,
    Expired,
    Clock,
    Unavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    id: String,
    key: Key,
    created: u64,
    // Absent duration is the original 24h format. A missing timestamp
    // must not be interpreted as an explicit indefinite period.
    #[serde(default, skip_serializing_if = "Period::is_day")]
    duration: Period,
    #[serde(deserialize_with = "Option::deserialize")]
    expires: Option<u64>,
    status: Status,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmarks {
    revision: u64,
    high_water_ms: u64,
    marks: Vec<Mark>,
    // Preserve the exact v1 checksum until the first explicit edit.
    // v2 always stores an explicit default, even when it is 24 hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_duration: Option<Period>,
    // Share the clock across both lists, but never change bookmark defaults,
    // quota or revision when attaching to a draft (or vice versa).
    #[serde(default, skip_serializing_if = "is_zero")]
    pin_revision: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pins: Vec<Pin>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u8,
    data: Bookmarks,
    checksum: String,
}

fn digest(value: impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(&value).map_err(|_| INVALID)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[derive(Serialize)]
pub struct Reply {
    revision: u64,
    observed: u64,
    result: &'static str,
    marks: Vec<Item>,
    pins: Vec<PinItem>,
    #[serde(rename = "defaultDuration")]
    default_duration: Period,
}

#[derive(Serialize)]
struct Item {
    id: String,
    repo: usize,
    scope: String,
    branch: Option<String>,
    sha: String,
    created: u64,
    expires: Option<u64>,
    duration: Period,
    status: Status,
}

impl Bookmarks {
    pub fn load(value: Option<&Value>) -> Result<Self, String> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let stored: Stored = serde_json::from_value(value.clone()).map_err(|_| INVALID)?;
        if stored.version != stored.data.version()
            || stored.checksum != digest(&stored.data)?
            || serde_json::to_value(&stored).map_err(|_| INVALID)? != *value
        {
            // In particular a missing expiry must not become a permanent
            // bookmark, or a malformed default silently become 24 hours.
            return Err(INVALID.into());
        }
        stored.data.validate()?;
        Ok(stored.data)
    }

    fn version(&self) -> u8 {
        if self.pin_revision > 0 {
            3
        } else if self.default_duration.is_some() {
            2
        } else {
            1
        }
    }

    pub fn encode(self) -> Result<Value, String> {
        self.validate()?;
        serde_json::to_value(Stored {
            version: self.version(),
            checksum: digest(&self)?,
            data: self,
        })
        .map_err(|_| INVALID.into())
    }

    fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        if self.revision > 9_007_199_254_740_991
            || self.marks.len() > LIMIT
            || self.high_water_ms > clock::LAST_UTC_MS
            || (self.revision == 0 && (!self.marks.is_empty() || self.default_duration.is_some()))
        {
            return Err(INVALID.into());
        }
        self.validate_pins()?;
        for m in self.records() {
            if !uuid(&m.id)
                || !ids.insert(&m.id)
                || !m.key.valid()
                || m.created == 0
                || m.created > self.high_water_ms
                || (self.default_duration.is_none() && !m.duration.is_day())
                || m.duration.deadline(m.created)? != m.expires
                || (m.expires.is_none() && m.status == Status::Expired)
                || m.status == Status::Unavailable
            {
                return Err(INVALID.into());
            }
        }
        for m in &self.marks {
            if !keys.insert(m.key.label()) {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }

    fn records(&self) -> impl Iterator<Item = &Mark> {
        self.marks.iter().chain(self.pins.iter().map(|p| &p.mark))
    }

    fn check(&self, request: &Request, key: Option<&Key>) -> Result<(), String> {
        let revision = match request {
            Request::List {} | Request::Pins {} => return Ok(()),
            Request::Attach { revision, .. }
            | Request::VisitPin { revision, .. }
            | Request::RemovePin { revision, .. } => {
                return self.check_pin(request, *revision, key);
            }
            Request::Save { revision, .. }
            | Request::Visit { revision, .. }
            | Request::Retention { revision, .. }
            | Request::Remove { revision, .. } => *revision,
        };
        if revision != self.revision {
            return Err(STALE.into());
        }
        match request {
            Request::Save { .. } => {
                let key = key.ok_or(STALE)?;
                if !key.valid()
                    || self
                        .marks
                        .iter()
                        .any(|m| m.key.label() == key.label() && m.key != *key)
                {
                    return Err(STALE.into());
                }
                Ok(())
            }
            Request::Visit { id, .. }
            | Request::Retention { id, .. }
            | Request::Remove { id, .. } => {
                let mark = self.marks.iter().find(|m| &m.id == id).ok_or(STALE)?;
                if !matches!(request, Request::Remove { .. }) && key != Some(&mark.key) {
                    return Err("The loaded row is outside the original bookmark scope.".into());
                }
                Ok(())
            }
            _ => Err(STALE.into()),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        self.records()
            .filter(|m| m.status != Status::Expired)
            .filter_map(|m| m.expires)
            .min()
    }

    fn observe(&mut self, sample: &clock::Sample) {
        self.high_water_ms = sample.high_water_ms;
        for mark in self
            .marks
            .iter_mut()
            .chain(self.pins.iter_mut().map(|p| &mut p.mark))
        {
            // Expiry and loss of clock evidence survive a later clock reset.
            if mark.expires.is_some_and(|end| sample.now_ms >= end) {
                mark.status = Status::Expired;
            } else if sample.rollback && mark.status == Status::Saved {
                mark.status = Status::Clock;
            }
        }
    }

    fn apply(
        &mut self,
        request: &Request,
        key: Option<Key>,
        sample: &clock::Sample,
    ) -> Result<&'static str, String> {
        self.check(request, key.as_ref())?;
        self.observe(sample);
        match request {
            Request::List {} => Ok("listed"),
            Request::Pins {}
            | Request::Attach { .. }
            | Request::VisitPin { .. }
            | Request::RemovePin { .. } => Err(STALE.into()),
            Request::Save { .. } => {
                let key = key.ok_or(STALE)?;
                if let Some(mark) = self.marks.iter().find(|m| m.key == key) {
                    return Ok(if mark.status == Status::Saved {
                        "exists"
                    } else {
                        "listed"
                    });
                }
                let created = sample.high_water_ms;
                let duration = self.default_duration.unwrap_or_default();
                let expires = duration.deadline(created)?;
                if sample.rollback || expires.is_some_and(|end| end <= sample.now_ms) {
                    return Err(CLOCK.into());
                }
                if self.marks.len() >= LIMIT {
                    return Err(FULL.into());
                }
                self.marks.insert(
                    0,
                    Mark {
                        id: Uuid::new_v4().to_string(),
                        key,
                        created,
                        duration,
                        expires,
                        status: Status::Saved,
                    },
                );
                self.revision += 1;
                Ok("saved")
            }
            Request::Retention {
                id,
                duration,
                set_default,
                ..
            } => {
                // observe() has already settled the OLD deadline. In
                // particular changing to Forever cannot revive a record.
                let mark = self.marks.iter_mut().find(|m| &m.id == id).ok_or(STALE)?;
                if mark.status != Status::Saved || sample.rollback {
                    return Ok("listed");
                }
                let expires = duration.deadline(mark.created)?;
                if expires.is_some_and(|end| end <= sample.now_ms) {
                    return Err(
                        "That period has already elapsed since this bookmark was saved.".into(),
                    );
                }
                let prior = self.default_duration.unwrap_or_default();
                let next = if *set_default { *duration } else { prior };
                if mark.duration == *duration && next == prior {
                    return Err("Choose a different period or default.".into());
                }
                // One profile replacement publishes both decisions. No
                // other record derives its period from the new default.
                mark.duration = *duration;
                mark.expires = expires;
                self.default_duration = Some(next);
                self.revision += 1;
                Ok("updated")
            }
            Request::Visit { id, .. } => {
                let mark = self.marks.iter().find(|m| &m.id == id).ok_or(STALE)?;
                Ok(if mark.status == Status::Saved {
                    "located"
                } else {
                    "listed"
                })
            }
            Request::Remove { id, .. } => {
                self.marks.retain(|m| &m.id != id);
                self.revision += 1;
                Ok("removed")
            }
        }
    }

    fn item(model: &Workspace, m: &Mark) -> Item {
        let key = &m.key;
        let bound = model
            .entry(key.repo)
            .and_then(|entry| links::bookmark_binding(entry).ok());
        let status = if m.status == Status::Saved && bound.as_ref() != Some(&key.binding) {
            Status::Unavailable
        } else {
            m.status
        };
        Item {
            id: m.id.clone(),
            repo: key.repo,
            scope: key.scope.clone(),
            branch: key.branch.clone(),
            sha: key.sha.clone(),
            created: m.created,
            expires: m.expires,
            duration: m.duration,
            status,
        }
    }

    fn reply(&self, model: &Workspace, result: &'static str, observed: u64) -> Reply {
        let marks = self.marks.iter().map(|m| Self::item(model, m)).collect();
        Reply {
            revision: self.revision,
            observed,
            result,
            default_duration: self.default_duration.unwrap_or_default(),
            marks,
            pins: Vec::new(),
        }
    }
}

// A click with an already expired bookmark cannot dispatch a worker.
// Recheck the same deadline again after any wait for Git or profile IO.
pub fn preflight(model: &mut Workspace, request: &Request, key: &Key) -> Result<(), String> {
    let mut state = model.bookmarks()?;
    state.check(request, Some(key))?;
    let pin = state.check_destination(model, request, key)?;
    let sample = model.bookmark_time(state.high_water_ms)?;
    state.observe(&sample);
    let terminal = if request.pin_target().is_some() {
        pin.is_some_and(|index| state.pins[index].mark.status != Status::Saved)
    } else {
        state
            .marks
            .iter()
            .any(|m| m.key == *key && m.status != Status::Saved)
    };
    // A different bookmark may have expired. Cancellation or a failed
    // verification can skip publish entirely. Commit both the observed
    // UTC floor and any elapsed-time-only transitions before dispatch.
    if !state.marks.is_empty() || !state.pins.is_empty() {
        let deadline = state.next_deadline();
        model.set_bookmarks(state)?;
        let after = model.bookmark_time(sample.high_water_ms)?;
        if crossed_deadline(model, deadline, &after)?.is_some() {
            return Err(if after.rollback { CLOCK } else { STALE }.into());
        }
    }
    if sample.rollback || (terminal && !matches!(request, Request::Save { .. })) {
        return Err(if sample.rollback { CLOCK } else { STALE }.into());
    }
    Ok(())
}

pub fn publish(
    model: &mut Workspace,
    request: &Request,
    key: Option<Key>,
) -> Result<Reply, String> {
    if request.is_pin() {
        return pins::local(model, request);
    }
    let mut state = model.bookmarks()?;
    state.check(request, key.as_ref())?;
    let sample = model.bookmark_time(state.high_water_ms)?;
    let result = state.apply(request, key, &sample);
    let deadline = state.next_deadline();
    let reply = state.reply(
        model,
        result.as_ref().copied().unwrap_or("listed"),
        sample.now_ms,
    );
    // A passive list must not upgrade a legacy or empty profile. Once a
    // bookmark exists the durable clock floor is part of the same save.
    if state.revision != 0 || state.pin_revision != 0 {
        model.set_bookmarks(state)?;
    }
    result?;
    if matches!(request, Request::Visit { .. } | Request::Retention { .. }) {
        let after = model.bookmark_time(sample.high_water_ms)?;
        if let Some(listed) = crossed_deadline(model, deadline, &after)? {
            return Ok(listed);
        }
    }
    Ok(reply)
}

// Any record can cross its deadline during fsync, even one displayed
// as unavailable. Recheck once and persist any new terminal state. A
// second disk wait cannot carry the old dispatch or navigation approval.
fn crossed_deadline(
    model: &mut Workspace,
    deadline: Option<u64>,
    after: &Sample,
) -> Result<Option<Reply>, String> {
    if !after.rollback && deadline.is_none_or(|expiry| after.now_ms < expiry) {
        return Ok(None);
    }
    let mut state = model.bookmarks()?;
    state.observe(after);
    let listed = state.reply(model, "listed", after.now_ms);
    model.set_bookmarks(state)?;
    Ok(Some(listed))
}
