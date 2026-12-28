use super::{
    digest, Action, Anchor, Comparison, Evidence, Match, Output, Request, Stamp, Task, INVALID,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use super_git_core::git::log::checkpoint::Root;

const STORE: &str = "Cannot verify local checkpoints. The original profile was preserved.";

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct State {
    entries: Vec<Saved>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Saved {
    slot: String,
    stamp: Stamp,
    seconds: u64,
    checksum: String,
}

impl State {
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for entry in &self.entries {
            if !seen.insert(&entry.slot)
                || entry.stamp.roots.is_empty()
                || entry.checksum != digest((&entry.slot, &entry.stamp, entry.seconds))?
            {
                return Err(STORE.into());
            }
            entry.stamp.check_size()?;
        }
        Ok(())
    }

    fn find(&self, slot: &str) -> Option<&Saved> {
        self.entries.iter().find(|saved| saved.slot == slot)
    }

    fn replace(&self, slot: String, stamp: Option<Stamp>) -> Result<Self, String> {
        let mut next = self.clone();
        next.entries.retain(|entry| entry.slot != slot);
        if let Some(stamp) = stamp {
            let seconds = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| STORE)?
                .as_secs();
            let checksum = digest((&slot, &stamp, seconds))?;
            next.entries.push(Saved {
                slot,
                stamp,
                seconds,
                checksum,
            });
        }
        next.validate()?;
        Ok(next)
    }
}

#[derive(Default)]
pub struct Viewer {
    review: Option<Review>,
}

struct Review {
    token: String,
    issued: Instant,
    ticket: String,
    expected: String,
    previous: Option<String>,
    comparison: String,
}

enum Intent {
    Read,
    Save(Review),
    Forget(Review),
}

pub struct Plan {
    pub anchor: Anchor,
    pub action: Action,
    ticket: String,
    slot: String,
    previous: Option<String>,
    intent: Intent,
}

#[derive(Serialize)]
pub struct Reply {
    #[serde(flatten)]
    view: View,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum View {
    Paths {
        rows: Vec<Match>,
    },
    Review {
        state: String,
        reason: Option<String>,
        roots: Vec<Root>,
        previous: Vec<Root>,
        saved: Option<u64>,
        new_ids: Vec<String>,
        review: Option<String>,
    },
}

impl Viewer {
    pub fn plan(
        &mut self,
        request: &Request,
        anchor: Anchor,
        state: &State,
    ) -> Result<Plan, String> {
        let ticket = request.ticket();
        if ticket.is_empty()
            || anchor.row.identity.is_empty()
            || anchor.rows.len() > 100
            || anchor.rows.first() != Some(&anchor.row.selection)
        {
            return Err(INVALID.into());
        }
        if !request.is_paths() {
            state.validate()?;
        }
        // A stable checkout/branch/scope slot can find the old tips after a
        // normal advance. Only the core can validate their reachability.
        let row = &anchor.row;
        let slot = digest(("review.v1", &row.identity, &row.branch, &row.scope))?;
        let saved = state.find(&slot);
        let compare = || Task::Compare(saved.map(|record| record.stamp.clone()));
        let (task, intent) = match request {
            Request::Paths { prefixes, .. } => {
                if !(1..=16).contains(&prefixes.len())
                    || prefixes.iter().any(|p| p.is_empty() || p.len() > 256)
                {
                    return Err("Choose up to 16 literal paths of 256 UTF-8 bytes each.".into());
                }
                (Task::Paths(prefixes.clone()), Intent::Read)
            }
            Request::Compare { .. } => {
                self.review = None;
                (compare(), Intent::Read)
            }
            Request::Mark { review, .. } | Request::Forget { review, .. } => {
                // Consume before dispatch: timeouts and failed rechecks never
                // leave a usable confirmation for a later, different result.
                let prior = self.review.take().ok_or(INVALID)?;
                let action = compare();
                if prior.token != *review
                    || prior.ticket != ticket
                    || prior.issued.elapsed().as_secs() >= 300
                    || prior.expected != digest((&anchor, &action))?
                    || prior.previous.as_ref() != saved.map(|old| &old.checksum)
                {
                    return Err(INVALID.into());
                }
                let intent = if matches!(request, Request::Mark { .. }) {
                    Intent::Save(prior)
                } else if saved.is_some() {
                    Intent::Forget(prior)
                } else {
                    return Err(INVALID.into());
                };
                (action, intent)
            }
        };
        Ok(Plan {
            anchor,
            action: Action {
                nonce: uuid::Uuid::new_v4().to_string(),
                task,
            },
            ticket: ticket.to_owned(),
            slot,
            previous: saved.map(|old| old.checksum.clone()),
            intent,
        })
    }

    pub fn publish(
        &mut self,
        plan: Plan,
        output: Output,
        state: &State,
    ) -> Result<(Reply, Option<State>), String> {
        if output.query != digest((&plan.anchor, &plan.action))? {
            return Err(INVALID.into());
        }
        let comparison = match (&plan.action.task, output.evidence) {
            (Task::Paths(_), Evidence::Paths(rows)) => {
                if !rows.iter().map(|m| &m.sha).eq(&plan.anchor.rows) {
                    return Err(INVALID.into());
                }
                return Ok((
                    Reply {
                        view: View::Paths { rows },
                    },
                    None,
                ));
            }
            (Task::Compare(_), Evidence::Compare(result)) => result,
            _ => return Err(INVALID.into()),
        };
        let saved = state.find(&plan.slot);
        if saved.map(|old| &old.checksum) != plan.previous.as_ref() {
            return Err(INVALID.into());
        }
        verify(&comparison, saved)?;
        let mut result = comparison;
        let mut token = None;
        let mut next = None;
        match plan.intent {
            Intent::Read if result.current.is_some() || saved.is_some() => {
                let review = Review {
                    token: uuid::Uuid::new_v4().to_string(),
                    issued: Instant::now(),
                    ticket: plan.ticket,
                    expected: digest((&plan.anchor, &plan.action.task))?,
                    previous: plan.previous,
                    comparison: digest(&result)?,
                };
                token = Some(review.token.clone());
                self.review = Some(review);
            }
            Intent::Read => {}
            Intent::Save(ref prior) | Intent::Forget(ref prior) => {
                // Revalidate more than the final tip. A changed branch, union,
                // alias or previously damaged comparison needs a new decision.
                if prior.issued.elapsed().as_secs() >= 300 || prior.comparison != digest(&result)? {
                    return Err(INVALID.into());
                }
                let replacement = if matches!(plan.intent, Intent::Save(_)) {
                    result.state = "current".into();
                    Some(result.current.clone().ok_or(INVALID)?)
                } else {
                    result.state = "unset".into();
                    None
                };
                result.reason = None;
                result.new_ids.clear();
                next = Some(state.replace(plan.slot.clone(), replacement)?);
            }
        }
        let record = next.as_ref().unwrap_or(state).find(&plan.slot);
        let view = View::Review {
            state: result.state,
            reason: result.reason,
            roots: result
                .current
                .map_or_else(Vec::new, |current| current.roots),
            previous: record.map_or_else(Vec::new, |s| s.stamp.roots.clone()),
            saved: record.map(|s| s.seconds),
            new_ids: result.new_ids,
            review: token,
        };
        // The host must commit next to its locked profile before returning
        // this reply. A failed save never advances the live checkpoint.
        Ok((Reply { view }, next))
    }
}

fn verify(result: &Comparison, saved: Option<&Saved>) -> Result<(), String> {
    let valid = match result.state.as_str() {
        "unset" => saved.is_none() && result.current.is_some(),
        "new" | "current" => saved.is_some() && result.current.is_some(),
        "empty" => saved.is_none() && result.current.is_none(),
        "unverified" => result.reason.is_some(),
        _ => false,
    };
    if !valid
        || (result.state == "new") == result.new_ids.is_empty()
        || (result.state == "unverified") != result.reason.is_some()
        || result.new_ids.len() > 50_000
        || result.new_ids.iter().collect::<HashSet<_>>().len() != result.new_ids.len()
        || result
            .current
            .as_ref()
            .is_some_and(|stamp| stamp.roots.is_empty())
    {
        return Err(INVALID.into());
    }
    Ok(())
}
