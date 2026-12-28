//! Private text owned by the pinned checkout. A saved message is not a
//! file selection, a working status observation, or an approval to run Git.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Checkout, INVALID};
use crate::reader::Repository;

const MAX_MESSAGE: usize = 65_536;
const MAX_RECORDS: usize = 1024;
const MAX_TEXT: usize = 1024 * 1024;
const FULL: &str =
    "This workspace can store up to 1,024 drafts and 1 MiB of messages and branch names.";
const STALE: &str = "The draft or Work Target changed. Reopen the draft to review it.";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum DraftRequest {
    Open {},
    Save { token: String, message: String },
    Restore { token: String },
    Discard { token: String },
}

#[derive(Serialize)]
pub struct DraftView {
    target: usize,
    message: String,
    saved: bool,
    basis: Option<Basis>,
    current: Option<Basis>,
    mode: Mode,
    pub(super) token: String,
}

impl DraftView {
    pub fn review_message(&self) -> Result<Option<&str>, String> {
        if self.mode != Mode::Editable {
            return Err(STALE.into());
        }
        Ok(self.saved.then_some(self.message.as_str()))
    }

    pub fn same_revision(&self, prior: &Self) -> bool {
        self.token == prior.token && self.target == prior.target
    }
}

#[derive(PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Mode {
    Editable,
    Review,
    Unavailable,
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Basis {
    // Null is meaningful (unborn or detached). Missing data is not.
    #[serde(deserialize_with = "Option::deserialize")]
    head: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    branch: Option<String>,
}

impl Basis {
    fn valid(&self) -> bool {
        (self.head.is_some() || self.branch.is_some())
            && self.head.as_deref().is_none_or(|sha| {
                matches!(sha.len(), 40 | 64)
                    && sha.bytes().any(|b| b != b'0')
                    && sha
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            && self.branch.as_deref().is_none_or(|name| {
                !name.is_empty() && name.len() <= 4096 && !name.chars().any(char::is_control)
            })
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    target: usize,
    member_id: String,
    family: String,
    instance: String,
    basis: Basis,
    message: String,
}

impl Draft {
    // The member generation binds both exact checkout and Git directory.
    // An explicit settings refresh may renew the grant for that same member.
    fn matches(&self, checkout: &Checkout) -> bool {
        self.member_id == checkout.member_id
            && self.family == checkout.family
            && self.instance == checkout.instance
    }

    fn text_bytes(&self) -> usize {
        self.message.len() + self.basis.branch.as_ref().map_or(0, String::len)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Drafts {
    // Keep the edit counter after the last discard. A delayed save from
    // the original empty editor must not recreate a discarded message.
    revision: u64,
    records: Vec<Draft>,
}

fn valid_message(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_MESSAGE && !text.contains('\0')
}

impl Drafts {
    pub(super) fn is_initial(&self) -> bool {
        self.revision == 0 && self.records.is_empty()
    }

    pub(super) fn contains(&self, target: usize) -> bool {
        self.records.iter().any(|draft| draft.target == target)
    }

    pub(super) fn validate<'a>(
        &self,
        entry: impl Fn(usize) -> Option<&'a Checkout>,
    ) -> Result<(), String> {
        let mut seen = HashSet::new();
        if self.records.len() > MAX_RECORDS
            || self.records.len() as u64 > self.revision
            || self.records.iter().any(|draft| {
                !seen.insert(draft.target)
                    || !entry(draft.target).is_some_and(|c| draft.matches(c))
                    || !draft.basis.valid()
                    || !valid_message(&draft.message)
            })
            || self.records.iter().map(Draft::text_bytes).sum::<usize>() > MAX_TEXT
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    fn view(
        &self,
        target: usize,
        checkout: &Checkout,
        current: Option<Basis>,
    ) -> Result<DraftView, String> {
        let saved = self.records.iter().find(|row| row.target == target);
        if saved.is_some_and(|draft| !draft.matches(checkout)) {
            return Err(STALE.into());
        }
        let basis = saved.map(|draft| draft.basis.clone());
        let mode = match &current {
            None => Mode::Unavailable,
            Some(now) if basis.as_ref().is_some_and(|old| old != now) => Mode::Review,
            Some(_) => Mode::Editable,
        };
        // Compare exactly the observation shown in the editor. The token is
        // only a stale-edit check, never a substitute for native verification.
        let data =
            serde_json::to_vec(&("draft.v1", self.revision, target, checkout, &current, saved))
                .map_err(|_| INVALID)?;
        Ok(DraftView {
            target,
            message: saved.map_or_else(String::new, |draft| draft.message.clone()),
            saved: saved.is_some(),
            basis,
            current,
            mode,
            token: format!("{:x}", Sha256::digest(data)),
        })
    }

    // The host must resolve the same pin again for every request. Use the
    // fresh offline metadata row, never the tab's display-only branch label.
    pub(super) fn apply(
        &mut self,
        target: usize,
        checkout: &Checkout,
        observed: Option<&Repository>,
        request: DraftRequest,
    ) -> Result<DraftView, String> {
        let current = if let Some(repo) = observed {
            let basis = Basis {
                head: repo.head.clone(),
                branch: repo.branch.clone(),
            };
            if !repo.available
                || repo.id != target
                || repo.identity != checkout.identity
                || !basis.valid()
            {
                return Err(STALE.into());
            }
            Some(basis)
        } else {
            None
        };
        let view = self.view(target, checkout, current)?;
        let message = match request {
            DraftRequest::Open {} => return Ok(view),
            DraftRequest::Save { token, message }
                if token == view.token && view.mode == Mode::Editable =>
            {
                if !valid_message(&message) {
                    return Err(
                        "Enter up to 64 KiB without NUL characters, or choose Discard Draft."
                            .into(),
                    );
                }
                Some(message)
            }
            DraftRequest::Restore { token } if token == view.token && view.mode == Mode::Review => {
                Some(view.message)
            }
            DraftRequest::Discard { token } if token == view.token && view.saved => None,
            _ => return Err(STALE.into()),
        };

        let revision = self.revision.checked_add(1).ok_or(INVALID)?;
        let replacement = if let Some(message) = message {
            let draft = Draft {
                target,
                member_id: checkout.member_id.clone(),
                family: checkout.family.clone(),
                instance: checkout.instance.clone(),
                basis: view.current.clone().ok_or(STALE)?,
                message,
            };
            let others = self.records.iter().filter(|row| row.target != target);
            if others.clone().count() >= MAX_RECORDS
                || others.map(Draft::text_bytes).sum::<usize>() + draft.text_bytes() > MAX_TEXT
            {
                return Err(FULL.into());
            }
            Some(draft)
        } else {
            None
        };
        self.records.retain(|row| row.target != target);
        self.records.extend(replacement);
        self.revision = revision;
        self.view(target, checkout, view.current)
    }
}

#[cfg(test)]
mod tests {
    use super::{DraftRequest::*, *};
    use serde_json::json;

    fn member(id: usize) -> (Checkout, Repository) {
        let checkout = Checkout {
            name: "동일 이름".into(),
            branch: "main".into(),
            path: format!("example-{id}").into(),
            git_dir: format!("admin-{id}").into(),
            family: format!("sha256:{:064x}", 1),
            instance: format!("sha256:{:064x}", 2),
            member_id: format!("sha256:{id:064x}"),
            identity: format!("{id:064x}"),
            main: id == 0,
            scope: None,
        };
        let repo = Repository {
            id,
            name: checkout.name.clone(),
            branch: Some(checkout.branch.clone()),
            head: Some("a".repeat(40)),
            identity: checkout.identity.clone(),
            available: true,
            reason: None,
        };
        (checkout, repo)
    }

    fn open(drafts: &mut Drafts, checkout: &Checkout, repo: &Repository) -> DraftView {
        drafts
            .apply(repo.id, checkout, Some(repo), Open {})
            .unwrap()
    }

    fn save(token: &str, message: &str) -> DraftRequest {
        Save {
            token: token.into(),
            message: message.into(),
        }
    }

    #[test]
    fn linked_siblings_keep_exact_text_and_cannot_exchange_edit_tokens() {
        let (a, first) = member(0);
        let (b, second) = member(1);
        let mut drafts = Drafts::default();
        assert!(drafts.is_initial());
        let initial = open(&mut drafts, &a, &first);
        let text = "  한글\n한글\r\n<script>\t";
        let saved = drafts
            .apply(0, &a, Some(&first), save(&initial.token, text))
            .unwrap();
        assert!(drafts
            .apply(1, &b, Some(&second), save(&saved.token, "wrong"))
            .is_err());
        let other = open(&mut drafts, &b, &second);
        assert!(!other.saved && other.basis.is_none() && other.message.is_empty());
        drafts
            .apply(1, &b, Some(&second), save(&other.token, "B"))
            .unwrap();
        let bytes = serde_json::to_vec(&drafts).unwrap();
        let mut loaded: Drafts = serde_json::from_slice(&bytes).unwrap();
        loaded.validate(|id| [&a, &b].get(id).copied()).unwrap();
        assert_eq!(open(&mut loaded, &a, &first).message, text);
        assert_eq!(open(&mut loaded, &b, &second).message, "B");
        assert!(loaded.contains(0) && loaded.contains(1));
        assert!(loaded.apply(0, &a, Some(&second), Open {}).is_err());
    }

    #[test]
    fn explicit_restore_checks_the_displayed_branch_and_full_head_again() {
        let (checkout, mut pin) = member(0);
        let mut drafts = Drafts::default();
        let initial = open(&mut drafts, &checkout, &pin);
        let saved = drafts
            .apply(0, &checkout, Some(&pin), save(&initial.token, "original"))
            .unwrap();
        pin.branch = Some("다른-브랜치".into());
        let changed = open(&mut drafts, &checkout, &pin);
        assert!(changed.mode == Mode::Review && changed.message == "original");
        for token in [&saved.token, &changed.token] {
            assert!(drafts
                .apply(0, &checkout, Some(&pin), save(token, "replace"))
                .is_err());
        }
        pin.head = Some(format!("{}b", "a".repeat(39)));
        assert!(drafts
            .apply(
                0,
                &checkout,
                Some(&pin),
                Restore {
                    token: changed.token
                }
            )
            .is_err());
        let review = open(&mut drafts, &checkout, &pin);
        assert_eq!(review.basis.unwrap().branch.as_deref(), Some("main"));
        let kept = drafts
            .apply(
                0,
                &checkout,
                Some(&pin),
                Restore {
                    token: review.token,
                },
            )
            .unwrap();
        assert!(kept.mode == Mode::Editable && kept.basis == kept.current);
        assert_eq!(kept.message, "original");
        assert!(drafts
            .apply(0, &checkout, Some(&pin), Restore { token: kept.token })
            .is_err());
    }

    #[test]
    fn missing_checkout_preserves_text_and_only_allows_local_discard() {
        let (checkout, pin) = member(0);
        let mut drafts = Drafts::default();
        let empty = open(&mut drafts, &checkout, &pin);
        let saved = drafts
            .apply(0, &checkout, Some(&pin), save(&empty.token, "kept"))
            .unwrap();
        let absent = drafts.apply(0, &checkout, None, Open {}).unwrap();
        assert!(absent.mode == Mode::Unavailable && absent.current.is_none());
        assert_eq!(absent.message, "kept");
        assert!(drafts
            .apply(0, &checkout, None, save(&absent.token, "change"))
            .is_err());
        assert!(drafts
            .apply(0, &checkout, None, Discard { token: saved.token })
            .is_err());
        drafts
            .apply(
                0,
                &checkout,
                None,
                Discard {
                    token: absent.token,
                },
            )
            .unwrap();
        assert!(!drafts.contains(0));
        assert!(drafts
            .apply(0, &checkout, Some(&pin), save(&empty.token, "late"))
            .is_err());
    }

    #[test]
    fn renewal_keeps_the_text_but_replacements_cannot_inherit_it() {
        let (mut checkout, mut pin) = member(0);
        let mut drafts = Drafts::default();
        let empty = open(&mut drafts, &checkout, &pin);
        let saved = drafts
            .apply(0, &checkout, Some(&pin), save(&empty.token, "private"))
            .unwrap();
        checkout.identity = "c".repeat(64);
        assert!(drafts.apply(0, &checkout, Some(&pin), Open {}).is_err());
        pin.identity.clone_from(&checkout.identity);
        assert_eq!(open(&mut drafts, &checkout, &pin).message, "private");
        assert!(drafts
            .apply(0, &checkout, Some(&pin), save(&saved.token, "late"))
            .is_err());
        for field in ["member_id", "family", "instance"] {
            let mut replaced = serde_json::to_value(&checkout).unwrap();
            replaced[field] = json!(format!("sha256:{}", "f".repeat(64)));
            let other: Checkout = serde_json::from_value(replaced).unwrap();
            assert!(drafts.validate(|_| Some(&other)).is_err());
            assert!(drafts.apply(0, &other, Some(&pin), Open {}).is_err());
        }
    }

    #[test]
    fn detached_and_unborn_are_distinct_from_an_unverified_target() {
        let (checkout, mut pin) = member(0);
        let mut drafts = Drafts::default();
        pin.head = None;
        assert!(open(&mut drafts, &checkout, &pin).mode == Mode::Editable);
        pin.branch = None;
        for invalid in [None, Some("a".repeat(12)), Some("0".repeat(40))] {
            pin.head = invalid;
            assert!(drafts.apply(0, &checkout, Some(&pin), Open {}).is_err());
        }
        pin.head = Some("e".repeat(64));
        let empty = open(&mut drafts, &checkout, &pin);
        let saved = drafts
            .apply(0, &checkout, Some(&pin), save(&empty.token, "message"))
            .unwrap();
        assert!(drafts
            .apply(0, &checkout, Some(&pin), save(&saved.token, ""))
            .is_err());
        assert_eq!(open(&mut drafts, &checkout, &pin).message, "message");
    }

    #[test]
    fn corrupt_or_ambiguous_saved_records_fail_closed() {
        let (checkout, pin) = member(0);
        let mut drafts = Drafts::default();
        let empty = open(&mut drafts, &checkout, &pin);
        drafts
            .apply(0, &checkout, Some(&pin), save(&empty.token, "message"))
            .unwrap();
        assert!(drafts.validate(|_| None).is_err());
        let mut raw = serde_json::to_value(&drafts).unwrap();
        for key in ["head", "branch"] {
            let mut damaged = raw.clone();
            damaged["records"][0]["basis"]
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(serde_json::from_value::<Drafts>(damaged).is_err());
        }
        raw["revision"] = json!(2);
        let duplicate = raw["records"][0].clone();
        raw["records"].as_array_mut().unwrap().push(duplicate);
        assert!(serde_json::from_value::<Drafts>(raw)
            .unwrap()
            .validate(|_| Some(&checkout))
            .is_err());
        for illegal in [
            json!({"kind":"open", "target":0}),
            json!({"kind":"save", "token":"x", "message":"ok", "path":"file"}),
            json!({"kind":"restore", "token":"x", "head":"new"}),
            json!({"kind":"discard", "token":"x", "approved":true}),
        ] {
            assert!(serde_json::from_value::<DraftRequest>(illegal).is_err());
        }
    }

    #[test]
    fn failed_edits_preserve_every_byte_and_do_not_consume_the_token() {
        let mut drafts = Drafts::default();
        let full = "한".repeat(MAX_MESSAGE / 3) + "a";
        assert_eq!(full.len(), MAX_MESSAGE);
        let (checkout, pin) = member(88);
        let empty = open(&mut drafts, &checkout, &pin);
        for message in ["", "nul\0", &format!("{full}x")] {
            assert!(drafts
                .apply(88, &checkout, Some(&pin), save(&empty.token, message))
                .is_err());
        }
        assert!(drafts.is_initial());
        for id in 0..MAX_TEXT / MAX_MESSAGE {
            let (checkout, mut pin) = member(id);
            pin.branch = None;
            let empty = open(&mut drafts, &checkout, &pin);
            drafts
                .apply(id, &checkout, Some(&pin), save(&empty.token, &full))
                .unwrap();
        }
        let empty = open(&mut drafts, &checkout, &pin);
        let before = serde_json::to_vec(&drafts).unwrap();
        assert!(drafts
            .apply(88, &checkout, Some(&pin), save(&empty.token, "over budget"))
            .is_err());
        assert_eq!(serde_json::to_vec(&drafts).unwrap(), before);
        assert_eq!(open(&mut drafts, &checkout, &pin).token, empty.token);
    }
}
