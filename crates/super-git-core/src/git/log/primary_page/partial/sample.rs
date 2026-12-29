//! Disposable macOS example only. No exported API accepts a path, slot,
//! revision, cursor, profile or existing repository.
use super::fixture::Fixture;
use super::*;
use crate::git::log::catalog::QuarantinedSlot;

// Pin both known synthetic tips as well as the runtime generations. The
// disposable example must never silently substitute a different graph.
const MAIN: &str = "7ae39116b3d2f2fc0f21e591f72f69b7cdc741d5";
const LINKED: &str = "3a16a3422b49f354765feeef50c2db501cf7ee27";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Main,
    Linked,
}

#[derive(Serialize)]
pub struct Row {
    pub sha: String,
    pub parents: Vec<String>,
    pub subject: String,
}

#[derive(Serialize)]
pub struct View {
    pub choice: Choice,
    pub head: String,
    pub branch: String,
    pub warnings: Vec<QuarantinedSlot>,
    pub offset: usize,
    pub total: usize,
    pub next: Option<usize>,
    pub commits: Vec<Row>,
}

enum State {
    Pending(Review),
    Reading(Cursor),
}

/// The enclosing host owns one non-serializable session per launch.
/// Initial setup seals only the two choices created by the native fixture.
/// No supplemental back-pointer is a candidate or supplies an open path.
pub struct Example {
    fixture: Fixture,
    main: Partial,
    linked: Partial,
    store: Witness,
    owner: Owner,
    state: Option<State>,
}

impl Example {
    pub fn fresh() -> Result<Self> {
        Self::seal(Fixture::create()?)
    }

    fn seal(fixture: Fixture) -> Result<Self> {
        let main = inspect_partial(&fixture.main, &fixture.main, None).map_err(invalid)?;
        let linked =
            inspect_partial(&fixture.main, &fixture.linked, Some("linked")).map_err(invalid)?;
        if main.primary != linked.primary
            || main.member == linked.member
            || main.branch != "main"
            || linked.branch != "topic"
            || main.head != fixture.main_history[0][0]
            || linked.head != fixture.linked_history[0][0]
            || main.head != MAIN
            || linked.head != LINKED
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        let store = observe(&main.primary)?;
        Ok(Self {
            fixture,
            main,
            linked,
            store,
            owner: Owner::default(),
            state: None,
        })
    }

    pub fn clear(&mut self) {
        self.owner.invalidate();
        self.state = None;
    }

    /// Return only the actual tip for the native review sheet. The UI
    /// cannot supply that tip or consume this pending choice as a page.
    pub fn prepare(&mut self, choice: Choice) -> Result<String> {
        self.clear();
        let (selected, slot, expected) = match choice {
            Choice::Main => (&self.fixture.main, None, &self.main),
            Choice::Linked => (&self.fixture.linked, Some("linked"), &self.linked),
        };
        let review = self.owner.review(&self.fixture, selected, slot)?;
        if review.grant != *expected || observe(&expected.primary)? != self.store {
            return Err(invalid(UNAVAILABLE).into());
        }
        review.verify(&self.owner)?;
        self.state = Some(State::Pending(review));
        Ok(expected.head.clone())
    }

    /// The native host consumes its own decision for the pending review.
    /// There is no corresponding confirmation command in the webview.
    pub fn open_reviewed(&mut self) -> Result<View> {
        let Some(State::Pending(review)) = self.state.take() else {
            return Err(invalid(UNAVAILABLE).into());
        };
        let cursor = review.decide(&self.owner, true)?;
        if cursor.store != self.store {
            return Err(invalid(UNAVAILABLE).into());
        }
        self.publish(cursor)
    }

    pub fn continue_at(&mut self, expected_offset: usize) -> Result<View> {
        let Some(State::Reading(cursor)) = self.state.take() else {
            return Err(invalid(UNAVAILABLE).into());
        };
        if cursor.offset != expected_offset || expected_offset == 0 {
            return Err(invalid(UNAVAILABLE).into());
        }
        self.publish(cursor)
    }

    fn publish(&mut self, cursor: Cursor) -> Result<View> {
        let (choice, source, oracle) = if cursor.review.grant.slot.is_some() {
            (Choice::Linked, &self.linked, &self.fixture.linked_history)
        } else {
            (Choice::Main, &self.main, &self.fixture.main_history)
        };
        if cursor.review.grant != *source {
            return Err(invalid(UNAVAILABLE).into());
        }
        let (rows, next) = cursor.read(&self.owner, || {})?;
        // Compare every page to the independent whole walk obtained at
        // setup, before any of the disposable siblings were disconnected.
        if rows.total != Some(oracle.len())
            || rows.commits.iter().enumerate().any(|(i, row)| {
                oracle
                    .get(rows.offset + i)
                    .and_then(|record| record.split_first())
                    != Some((&row.sha, row.parents.as_slice()))
            })
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        let view = View {
            choice,
            head: source.head.clone(),
            branch: source.branch.clone(),
            warnings: source.warnings.clone(),
            offset: rows.offset,
            total: oracle.len(),
            next: rows.next,
            commits: rows
                .commits
                .into_iter()
                .map(|row| Row {
                    sha: row.sha,
                    parents: row.parents,
                    subject: row.subject,
                })
                .collect(),
        };
        check_encoded(&view)?;
        self.state = next.map(State::Reading);
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_and_supplied_locations_are_never_choices() {
        for value in [
            "missing", "offline", "outside", "empty", "moved", "topic", "MAIN", "../main", MAIN,
        ] {
            assert!(serde_json::from_value::<Choice>(serde_json::json!(value)).is_err());
        }
    }

    #[test]
    fn selection_or_shared_metadata_drift_suppresses_the_next_page() {
        let mut sample = Example::fresh().unwrap();
        sample.prepare(Choice::Linked).unwrap();
        sample.open_reviewed().unwrap();
        let marker = sample.fixture.linked.join(".git");
        let saved = sample.fixture.root().join("saved");
        fs::rename(&marker, &saved).unwrap();
        assert!(sample.continue_at(100).is_err());
        fs::rename(saved, &marker).unwrap();
        assert!(sample.continue_at(100).is_err());
        sample.prepare(Choice::Main).unwrap();
        sample.open_reviewed().unwrap();
        let lock = sample.fixture.main.join(".git/HEAD.lock");
        fs::write(&lock, b"").unwrap();
        assert!(sample.continue_at(100).is_err());
        assert!(sample.prepare(Choice::Main).is_err());
        assert!(sample.prepare(Choice::Linked).is_err());
    }

    #[test]
    fn no_implicit_open_replay_skip_or_transfer() {
        let mut sample = Example::fresh().unwrap();
        let before = sample.fixture.fingerprint();
        assert!(sample.open_reviewed().is_err());
        sample.prepare(Choice::Main).unwrap();
        assert!(sample.continue_at(0).is_err());
        assert!(sample.open_reviewed().is_err());
        sample.prepare(Choice::Linked).unwrap();
        sample.clear();
        assert!(sample.open_reviewed().is_err());
        let head = sample.prepare(Choice::Linked).unwrap();
        let first = sample.open_reviewed().unwrap();
        assert_eq!(first.head, head);
        assert!(sample.open_reviewed().is_err());
        sample.prepare(Choice::Main).unwrap();
        sample.open_reviewed().unwrap();
        assert!(sample.continue_at(200).is_err());
        assert!(sample.continue_at(100).is_err());
        sample.prepare(Choice::Linked).unwrap();
        sample.open_reviewed().unwrap();
        sample.prepare(Choice::Main).unwrap();
        assert!(sample.continue_at(100).is_err());
        assert_eq!(before, sample.fixture.fingerprint());
    }

    #[test]
    fn returned_sibling_never_promotes_and_replaced_choice_requires_new_session() {
        let mut sample = Example::fresh().unwrap();
        sample.prepare(Choice::Main).unwrap();
        let f = &sample.fixture;
        fs::rename(&f.parked, &f.moved).unwrap();
        let main = sample.open_reviewed().unwrap();
        assert!(main.warnings.iter().any(|s| s.name == "moved"));
        sample.prepare(Choice::Linked).unwrap();
        let marker = sample.fixture.linked.join(".git");
        let saved = sample.fixture.root().join("saved");
        fs::rename(&marker, &saved).unwrap();
        fs::copy(&saved, &marker).unwrap();
        assert!(sample.open_reviewed().is_err());
        assert!(sample.prepare(Choice::Linked).is_err());
        // Only the selected linked marker changed. Main stays usable.
        sample.prepare(Choice::Main).unwrap();
        assert_eq!(sample.open_reviewed().unwrap().choice, Choice::Main);
    }
}
