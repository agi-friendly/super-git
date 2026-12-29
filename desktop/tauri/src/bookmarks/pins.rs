//! A source bookmark belongs to exactly one incarnation of a saved draft.
//! Neither member IDs nor SHA strings supplied by a renderer grant a read.
use super::*;
use crate::{reader::Repository, workspace::DraftRequest};

const LIMIT_PINS: usize = 64;
const CHANGED: &str = "The source or saved draft changed. Review the pin again.";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    pub(super) mark: Mark,
    target: usize,
    owner: String,
    binding: String,
}

#[derive(Serialize)]
pub(super) struct PinItem {
    #[serde(flatten)]
    item: Item,
    target: usize,
    attached: bool,
}

impl Pin {
    fn attached(&self, model: &Workspace) -> bool {
        model.draft_owner(self.target) == Some(&self.owner)
            && model
                .entry(self.target)
                .and_then(|c| links::bookmark_binding(c).ok())
                .as_ref()
                == Some(&self.binding)
    }
}

impl Request {
    pub(super) fn is_pin(&self) -> bool {
        matches!(
            self,
            Self::Pins {} | Self::VisitPin { .. } | Self::RemovePin { .. } | Self::Attach { .. }
        )
    }

    // Both coordinates are stale checks against the native layout.
    // A mismatch must never trigger a lookup of a renderer-selected checkout.
    pub(crate) fn pin_target(&self) -> Option<(u64, usize, &str)> {
        match self {
            Self::Attach {
                layout,
                target,
                token,
                ..
            }
            | Self::VisitPin {
                layout,
                target,
                token,
                ..
            } => Some((*layout, *target, token)),
            _ => None,
        }
    }
}

impl Bookmarks {
    pub(super) fn validate_pins(&self) -> Result<(), String> {
        let mut keys = HashSet::new();
        if self.pin_revision > 9_007_199_254_740_991
            || self.pins.len() > LIMIT_PINS
            || self.pins.len() as u64 > self.pin_revision
            || self.pins.iter().any(|pin| {
                pin.target >= 8192
                    || !uuid(&pin.owner)
                    || pin.binding.len() != 64
                    || !pin
                        .binding
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    || pin.mark.duration != Period::Day
                    || !keys.insert((&pin.owner, pin.mark.key.label()))
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    pub(super) fn check_pin(
        &self,
        request: &Request,
        revision: u64,
        key: Option<&Key>,
    ) -> Result<(), String> {
        if revision != self.pin_revision {
            return Err(CHANGED.into());
        }
        match request {
            Request::Attach { .. } if key.is_some_and(Key::valid) => Ok(()),
            Request::VisitPin { id, target, .. }
                if self.pins.iter().any(|p| {
                    p.mark.id == *id && p.target == *target && Some(&p.mark.key) == key
                }) =>
            {
                Ok(())
            }
            Request::RemovePin { id, .. } if self.pins.iter().any(|p| p.mark.id == *id) => Ok(()),
            _ => Err(CHANGED.into()),
        }
    }

    pub(super) fn check_destination(
        &self,
        model: &Workspace,
        request: &Request,
        key: &Key,
    ) -> Result<Option<usize>, String> {
        let Some((layout, target, token)) = request.pin_target() else {
            return Ok(None);
        };
        let snapshot = model.snapshot();
        if snapshot.revision != layout
            || snapshot.target != Some(target)
            || snapshot.viewing != Some(key.repo)
            || !snapshot.tabs.contains(&key.repo)
            || links::bookmark_binding(model.entry(key.repo).ok_or(CHANGED)?)? != key.binding
        {
            return Err(CHANGED.into());
        }
        model.check_pin_token(target, token)?;
        let owner = model.draft_owner(target);
        let existing = self
            .pins
            .iter()
            .position(|p| Some(p.owner.as_str()) == owner && p.mark.key.label() == key.label());
        if let Some(index) = existing {
            let p = &self.pins[index];
            if !p.attached(model) || p.target != target || p.mark.key != *key {
                return Err(CHANGED.into());
            }
        }
        if let Request::VisitPin { id, .. } = request {
            if existing.is_none_or(|index| self.pins[index].mark.id != *id) {
                return Err(CHANGED.into());
            }
        }
        Ok(existing)
    }

    fn pin_reply(&self, model: &Workspace, result: &'static str, observed: u64) -> Reply {
        let pins = self
            .pins
            .iter()
            .map(|pin| {
                let attached = pin.attached(model);
                let mut item = Self::item(model, &pin.mark);
                if !attached && item.status == Status::Saved {
                    item.status = Status::Unavailable;
                }
                PinItem {
                    item,
                    target: pin.target,
                    attached,
                }
            })
            .collect();
        Reply {
            revision: self.pin_revision,
            observed,
            result,
            pins,
            marks: Vec::new(),
            default_duration: Period::Day,
        }
    }
}

// Listing and removing never inspect any repository or edit draft text.
pub(super) fn local(model: &mut Workspace, request: &Request) -> Result<Reply, String> {
    let mut state = model.bookmarks()?;
    state.check(request, None)?;
    let time = model.bookmark_time(state.high_water_ms)?;
    state.observe(&time);
    let result = match request {
        Request::Pins {} => "listed",
        Request::RemovePin { id, .. } => {
            state.pins.retain(|p| p.mark.id != *id);
            state.pin_revision += 1;
            "removed"
        }
        _ => return Err(CHANGED.into()),
    };
    let reply = state.pin_reply(model, result, time.now_ms);
    if state.revision != 0 || state.pin_revision != 0 {
        model.set_bookmarks(state)?;
    }
    Ok(reply)
}

// Called under the same publication fence as the accepted source row,
// after an independent metadata read of the original pinned checkout.
pub(crate) fn publish_pin(
    model: &mut Workspace,
    request: &Request,
    key: Key,
    observed: &Repository,
) -> Result<Reply, String> {
    let mut state = model.bookmarks()?;
    state.check(request, Some(&key))?;
    let existing = state.check_destination(model, request, &key)?;
    let (_, target, token) = request.pin_target().ok_or(CHANGED)?;
    let view = model.draft(Some(observed), DraftRequest::Open {})?;
    if view.pin_token()? != token {
        return Err(CHANGED.into());
    }
    let time = model.bookmark_time(state.high_water_ms)?;
    state.observe(&time);
    let result = if time.rollback {
        "listed"
    } else if let Some(index) = existing {
        match (state.pins[index].mark.status, request) {
            (Status::Saved, Request::Attach { .. }) => "exists",
            (Status::Saved, Request::VisitPin { .. }) => "located",
            _ => "listed",
        }
    } else if matches!(request, Request::Attach { .. }) {
        "saved"
    } else {
        return Err(CHANGED.into());
    };
    if result == "saved" {
        let created = time.high_water_ms;
        let expires = Period::Day.deadline(created)?;
        if expires.is_none_or(|end| end <= time.now_ms) || state.pins.len() >= LIMIT_PINS {
            model.set_bookmarks(state)?;
            return Err("Cannot save this pin. Check the clock and the 64-pin limit.".into());
        }
        let binding = links::bookmark_binding(model.entry(target).ok_or(CHANGED)?)?;
        model.attach_reference(target, |owner| {
            let mark = Mark {
                id: Uuid::new_v4().to_string(),
                key,
                created,
                duration: Period::Day,
                expires,
                status: Status::Saved,
            };
            state.pins.insert(
                0,
                Pin {
                    mark,
                    owner,
                    target,
                    binding,
                },
            );
            state.pin_revision += 1;
            Ok(state)
        })?;
    } else {
        model.set_bookmarks(state)?;
    }
    let saved = model.bookmarks()?;
    let after = model.bookmark_time(time.high_water_ms)?;
    if crossed_deadline(model, saved.next_deadline(), &after)?.is_some() {
        return Ok(model.bookmarks()?.pin_reply(model, "listed", after.now_ms));
    }
    Ok(saved.pin_reply(model, result, after.now_ms))
}
