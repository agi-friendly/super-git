//! Private text owned by the pinned checkout. A saved message is not a
//! file selection, a working status observation, or an approval to run Git.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Checkout, INVALID};
use crate::reader::Repository;

const MAX_MESSAGE: usize = 65_536;
const MAX_RECORDS: usize = 1024;
const MAX_TEXT: usize = 1024 * 1024;
const FULL: &str =
    "This workspace can store up to 1,024 drafts and 1 MiB of messages and branch names.";
const STALE: &str = "The draft or Work Target changed. Reopen the draft to review it.";
const NO_MESSAGE: &str = "Save a nonblank draft for the Work Target before pinning a commit.";
const INVALID_REFERENCE: &str =
    "Cannot verify the saved draft reference. The message is still available.";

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
    pub(crate) fn revision_proof(&self) -> &str {
        &self.token
    }

    pub fn pin_token(&self) -> Result<&str, String> {
        if self
            .review_message()?
            .is_none_or(|text| text.trim().is_empty())
        {
            return Err(NO_MESSAGE.into());
        }
        Ok(&self.token)
    }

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
    // Older drafts have no reference identity until the first explicit pin.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_reference_id"
    )]
    reference_id: Option<String>,
}

// A malformed optional reference must neither lock away the message nor
// look like a legacy draft that can be assigned a new reference identity.
fn read_reference_id<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<String>, D::Error> {
    Ok(Some(match serde_json::Value::deserialize(input)? {
        serde_json::Value::String(id) => id,
        _ => String::new(),
    }))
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

    // Reject stale editor observations before starting a worker. The stored
    // basis alone cannot prove that HEAD is still current at publication.
    pub(super) fn check_reference_token(
        &self,
        target: usize,
        checkout: &Checkout,
        token: &str,
    ) -> Result<(), String> {
        let saved = self
            .records
            .iter()
            .find(|row| row.target == target)
            .ok_or(STALE)?;
        let view = self.view(target, checkout, Some(saved.basis.clone()))?;
        if view.pin_token()? != token {
            return Err(STALE.into());
        }
        if saved.reference_id.is_some() && self.reference_id(target).is_none() {
            return Err(INVALID_REFERENCE.into());
        }
        Ok(())
    }

    pub(super) fn reference_id(&self, target: usize) -> Option<&str> {
        let draft = self.records.iter().find(|row| row.target == target)?;
        let id = draft.reference_id.as_deref()?;
        let uuid = Uuid::try_parse(id).ok()?;
        if uuid.get_version_num() != 4
            || uuid.get_variant() != uuid::Variant::RFC4122
            || uuid.to_string() != id
            || self
                .records
                .iter()
                .any(|row| row.target != target && row.reference_id.as_deref() == Some(id))
        {
            return None;
        }
        Some(id)
    }

    // Only the verified attachment transaction assigns this ID, on the
    // profile copy that will also carry the new reference.
    pub(super) fn ensure_reference_id(&mut self, target: usize) -> Result<String, String> {
        let index = self
            .records
            .iter()
            .position(|draft| draft.target == target)
            .ok_or(NO_MESSAGE)?;
        if self.records[index].message.trim().is_empty() {
            return Err(NO_MESSAGE.into());
        }
        if self.records[index].reference_id.is_some() {
            return self
                .reference_id(target)
                .map(str::to_owned)
                .ok_or_else(|| INVALID_REFERENCE.into());
        }
        let id = Uuid::new_v4().to_string();
        if self
            .records
            .iter()
            .any(|row| row.reference_id.as_deref() == Some(id.as_str()))
        {
            return Err(INVALID_REFERENCE.into());
        }
        self.records[index].reference_id = Some(id.clone());
        Ok(id)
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
        // A pin does not edit text. Keep the v1 editor proof unchanged so
        // adding a reference cannot invalidate a pending save.
        let editor = saved.map(|draft| Draft {
            reference_id: None,
            ..draft.clone()
        });
        let data = serde_json::to_vec(&(
            "draft.v1",
            self.revision,
            target,
            checkout,
            &current,
            &editor,
        ))
        .map_err(|_| INVALID)?;
        Ok(DraftView {
            target,
            message: editor.map_or_else(String::new, |draft| draft.message),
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
            // Restoring text on a different HEAD or branch starts a new
            // draft. Only an ordinary edit keeps its existing references.
            let reference_id = if view.mode == Mode::Editable {
                self.records
                    .iter()
                    .find(|row| row.target == target)
                    .and_then(|row| row.reference_id.clone())
            } else {
                None
            };
            let draft = Draft {
                target,
                member_id: checkout.member_id.clone(),
                family: checkout.family.clone(),
                instance: checkout.instance.clone(),
                basis: view.current.clone().ok_or(STALE)?,
                message,
                reference_id,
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

    fn edit(
        drafts: &mut Drafts,
        checkout: &Checkout,
        repo: &Repository,
        message: &str,
    ) -> DraftView {
        let prior = open(drafts, checkout, repo);
        drafts
            .apply(repo.id, checkout, Some(repo), save(&prior.token, message))
            .unwrap()
    }

    #[test]
    fn pin_requires_a_saved_nonblank_editable_draft() {
        let (checkout, mut repo) = member(0);
        let mut drafts = Drafts::default();
        assert!(open(&mut drafts, &checkout, &repo).pin_token().is_err());
        assert!(drafts.ensure_reference_id(0).is_err());
        assert!(edit(&mut drafts, &checkout, &repo, "\t\u{3000}\n")
            .pin_token()
            .is_err());
        assert!(drafts.ensure_reference_id(0).is_err());
        let saved = edit(&mut drafts, &checkout, &repo, " kept ");
        assert_eq!(saved.pin_token().unwrap(), saved.token);
        assert!(drafts
            .apply(0, &checkout, None, Open {})
            .unwrap()
            .pin_token()
            .is_err());
        repo.head = Some("b".repeat(40));
        assert!(open(&mut drafts, &checkout, &repo).pin_token().is_err());
        assert!(drafts.reference_id(0).is_none());
    }

    #[test]
    fn pin_keeps_the_editor_token_and_identity_survives_edits_and_reload() {
        let (a, first) = member(0);
        let (b, second) = member(1);
        let mut drafts = Drafts::default();
        edit(&mut drafts, &b, &second, "unrelated");
        let shown = edit(&mut drafts, &a, &first, "  한글\r\n");
        let legacy = serde_json::to_value(&drafts).unwrap();
        for record in legacy["records"].as_array().unwrap() {
            assert!(record.get("reference_id").is_none());
        }
        let mut loaded: Drafts = serde_json::from_value(legacy.clone()).unwrap();
        loaded.check_reference_token(0, &a, &shown.token).unwrap();
        assert!(loaded.check_reference_token(0, &b, &shown.token).is_err());
        assert!(loaded.check_reference_token(1, &b, &shown.token).is_err());
        let id = loaded.ensure_reference_id(0).unwrap();
        assert_eq!(loaded.ensure_reference_id(0).unwrap(), id);
        let mut expected = legacy;
        expected["records"][1]["reference_id"] = json!(id);
        assert_eq!(serde_json::to_value(&loaded).unwrap(), expected);
        let bytes = serde_json::to_vec(&loaded).unwrap();
        let mut reopened: Drafts = serde_json::from_slice(&bytes).unwrap();
        reopened.validate(|i| [&a, &b].get(i).copied()).unwrap();
        let current = open(&mut reopened, &a, &first);
        reopened.check_reference_token(0, &a, &shown.token).unwrap();
        assert!(current.same_revision(&shown));
        assert_eq!(current.message, shown.message);
        assert!(!serde_json::to_string(&current).unwrap().contains(&id));
        let edited = reopened
            .apply(0, &a, Some(&first), save(&shown.token, "revised"))
            .unwrap();
        assert_ne!(edited.pin_token().unwrap(), shown.pin_token().unwrap());
        edit(&mut reopened, &b, &second, "other edit");
        assert!(reopened
            .check_reference_token(0, &a, &edited.token)
            .is_err());
        let refreshed = open(&mut reopened, &a, &first);
        assert_ne!(refreshed.pin_token().unwrap(), edited.pin_token().unwrap());
        assert_eq!(reopened.reference_id(0), Some(id.as_str()));
        assert_eq!(reopened.reference_id(1), None);
    }

    #[test]
    fn identical_recreation_and_explicit_restore_cannot_inherit_pins() {
        let (checkout, mut repo) = member(0);
        let mut drafts = Drafts::default();
        let saved = edit(&mut drafts, &checkout, &repo, "same text");
        let first = drafts.ensure_reference_id(0).unwrap();
        drafts
            .apply(
                0,
                &checkout,
                Some(&repo),
                Discard {
                    token: saved.token.clone(),
                },
            )
            .unwrap();
        assert_eq!(drafts.reference_id(0), None);
        assert!(drafts
            .check_reference_token(0, &checkout, &saved.token)
            .is_err());
        let recreated = edit(&mut drafts, &checkout, &repo, "same text");
        assert!(drafts
            .check_reference_token(0, &checkout, &saved.token)
            .is_err());
        assert_ne!(saved.pin_token().unwrap(), recreated.pin_token().unwrap());
        assert_eq!(drafts.reference_id(0), None);
        let second = drafts.ensure_reference_id(0).unwrap();
        assert_ne!(first, second);
        repo.head = Some("b".repeat(40));
        let review = open(&mut drafts, &checkout, &repo);
        assert!(review.pin_token().is_err());
        let restored = drafts
            .apply(
                0,
                &checkout,
                Some(&repo),
                Restore {
                    token: review.token,
                },
            )
            .unwrap();
        assert_eq!(restored.message, saved.message);
        assert_ne!(
            restored.pin_token().unwrap(),
            recreated.pin_token().unwrap()
        );
        assert_eq!(drafts.reference_id(0), None);
        assert_ne!(drafts.ensure_reference_id(0).unwrap(), second);
    }

    #[test]
    fn malformed_or_duplicate_ids_block_reference_use_but_not_message_recovery() {
        let (a, first) = member(0);
        let (b, second) = member(1);
        let mut drafts = Drafts::default();
        edit(&mut drafts, &a, &first, "recover");
        edit(&mut drafts, &b, &second, "other");
        let mut raw = serde_json::to_value(&drafts).unwrap();
        let duplicate = "abcdef12-3456-4789-abcd-ef1234567890";
        raw["records"][1]["reference_id"] = json!(duplicate);
        for damaged in [
            json!(null),
            json!({"unexpected": true}),
            json!("not an id"),
            json!("abcdef12-3456-1789-abcd-ef1234567890"),
            json!("abcdef12-3456-4789-1bcd-ef1234567890"),
            json!(duplicate.to_uppercase()),
            json!(duplicate),
        ] {
            raw["records"][0]["reference_id"] = damaged;
            let mut loaded: Drafts = serde_json::from_value(raw.clone()).unwrap();
            loaded.validate(|i| [&a, &b].get(i).copied()).unwrap();
            let recovered = open(&mut loaded, &a, &first);
            assert_eq!(recovered.message, "recover");
            assert!(loaded
                .check_reference_token(0, &a, &recovered.token)
                .is_err());
            assert_eq!(loaded.reference_id(0), None);
            assert!(loaded.ensure_reference_id(0).is_err());
            edit(&mut loaded, &a, &first, "edited");
            assert!(loaded.ensure_reference_id(0).is_err());
            if raw["records"][0]["reference_id"] == duplicate {
                assert_eq!(loaded.reference_id(1), None);
                assert!(loaded.ensure_reference_id(1).is_err());
            }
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
