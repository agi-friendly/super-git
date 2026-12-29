//! Disposable macOS example only. The two sealed paths go to AppKit.
//! A returned path is only an equality witness and is never opened.
use super::fixture::Fixture;
use super::*;
use crate::git::log::catalog::QuarantinedSlot;

// Pin both known synthetic tips as well as the runtime generations. The
// disposable example must never silently substitute a different graph.
const MAIN: &str = "7ae39116b3d2f2fc0f21e591f72f69b7cdc741d5";
const LINKED: &str = "3a16a3422b49f354765feeef50c2db501cf7ee27";

#[cfg_attr(test, derive(Deserialize))]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Main,
    Linked,
}

// The renderer cannot receive this menu or nominate a checkout. Only
// the current owner can spend its one native decision, even if a second
// example has exactly the same tips and labels.
pub struct FolderMenu {
    main: PathBuf,
    linked: PathBuf,
    owner: Arc<()>,
    generation: u64,
    expires: Instant,
}

pub struct Selection {
    menu: FolderMenu,
    choice: Choice,
}

impl FolderMenu {
    pub fn path(&self, choice: Choice) -> &[u8] {
        let path = match choice {
            Choice::Main => &self.main,
            Choice::Linked => &self.linked,
        };
        path.as_os_str().as_encoded_bytes()
    }

    pub fn deadline(&self) -> Instant {
        self.expires
    }

    // Compare the original spelling. Do not resolve, normalize or even
    // stat an alternate URL returned by a native control.
    pub fn select(self, choice: Choice, path: &[u8]) -> Result<Selection> {
        check(self.expires)?;
        if self.path(choice) != path {
            return Err(invalid(UNAVAILABLE).into());
        }
        Ok(Selection { menu: self, choice })
    }
}

impl Choice {
    pub fn sealed_tip(self) -> &'static str {
        match self {
            Self::Main => MAIN,
            Self::Linked => LINKED,
        }
    }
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

    /// Use setup evidence for display. Do not inspect either endpoint
    /// until the owner selects and confirms a single folder.
    pub fn folders(&mut self) -> FolderMenu {
        self.clear();
        FolderMenu {
            main: self.main.selected.clone(),
            linked: self.linked.selected.clone(),
            owner: self.owner.identity.clone(),
            generation: self.owner.generation.get(),
            expires: Instant::now() + REVIEW_TTL,
        }
    }

    pub fn open_selected(&mut self, selection: Selection) -> Result<View> {
        self.accept(selection)?;
        self.open_reviewed()
    }

    fn accept(&mut self, selection: Selection) -> Result<()> {
        let Selection { menu, choice } = selection;
        check(menu.expires)?;
        if !Arc::ptr_eq(&menu.owner, &self.owner.identity)
            || menu.generation != self.owner.generation.get()
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        let (selected, slot, expected) = match choice {
            Choice::Main => (&self.fixture.main, None, &self.main),
            Choice::Linked => (&self.fixture.linked, Some("linked"), &self.linked),
        };
        let mut review = self.owner.review(&self.fixture, selected, slot)?;
        // Confirmation cannot reset the selection clock. This exact
        // deadline stays attached to every continuation.
        review.expires = review.expires.min(menu.expires);
        if review.grant != *expected
            || expected.head != choice.sealed_tip()
            || observe(&expected.primary)? != self.store
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        review.verify(&self.owner)?;
        self.state = Some(State::Pending(review));
        Ok(())
    }

    #[cfg(test)]
    fn prepare(&mut self, choice: Choice) -> Result<String> {
        let menu = self.folders();
        let bytes = menu.path(choice).to_vec();
        self.accept(menu.select(choice, &bytes)?)?;
        Ok(choice.sealed_tip().to_owned())
    }

    fn open_reviewed(&mut self) -> Result<View> {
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
        let deadline = cursor.review.expires;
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
        check(deadline)?;
        self.state = next.map(State::Reading);
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(menu: FolderMenu, choice: Choice) -> Selection {
        let bytes = menu.path(choice).to_owned();
        menu.select(choice, &bytes).unwrap()
    }

    #[test]
    fn only_the_selected_literal_url_can_use_the_original_owner_and_deadline() {
        let mut sample = Example::fresh().unwrap();
        let other = pick(sample.folders(), Choice::Linked);
        let mut second = Example::fresh().unwrap();
        let peer = second.folders();
        assert_eq!(other.menu.generation, peer.generation);
        assert!(second.open_selected(other).is_err());
        let menu = sample.folders();
        let linked = menu.path(Choice::Linked).to_vec();
        assert!(menu.select(Choice::Main, &linked).is_err());
        for bad in [
            b"/outside".as_slice(),
            &[linked.as_slice(), b"/."].concat(),
            b"",
        ] {
            assert!(sample.folders().select(Choice::Linked, bad).is_err());
        }
        let expired = FolderMenu {
            expires: Instant::now(),
            ..sample.folders()
        };
        assert!(expired.select(Choice::Linked, &linked).is_err());
        let mut late = pick(sample.folders(), Choice::Linked);
        late.menu.expires = Instant::now();
        assert!(sample.open_selected(late).is_err());
        let old = pick(sample.folders(), Choice::Main);
        let current = sample.folders();
        assert!(sample.open_selected(old).is_err());
        let expires = current.deadline();
        let first = sample.open_selected(pick(current, Choice::Linked)).unwrap();
        assert_eq!(first.head, LINKED);
        let Some(State::Reading(cursor)) = &mut sample.state else {
            panic!("missing cursor")
        };
        assert_eq!(cursor.review.expires, expires);
        cursor.review.expires = Instant::now();
        assert!(sample.continue_at(100).is_err());
    }

    #[test]
    fn menu_and_cancel_do_not_probe_folders_and_review_opens_only_the_choice() {
        use super::super::super::super::catalog::audit_paths;
        let mut sample = Example::fresh().unwrap();
        let before = sample.fixture.fingerprint();
        let (cancelled, paths) = audit_paths(|| pick(sample.folders(), Choice::Linked));
        assert!(paths.is_empty());
        sample.clear();
        assert!(sample.open_selected(cancelled).is_err());
        let main = pick(sample.folders(), Choice::Main);
        let (page, paths) = audit_paths(|| sample.open_selected(main).unwrap());
        assert_eq!(page.choice, Choice::Main);
        assert!(!paths
            .iter()
            .any(|path| path.starts_with(&sample.fixture.linked)));
        assert_eq!(before, sample.fixture.fingerprint());
    }

    #[test]
    fn returned_selected_folder_cannot_inherit_or_repair_the_approval() {
        let mut sample = Example::fresh().unwrap();
        let held = pick(sample.folders(), Choice::Linked);
        let away = sample.fixture.root().join("away");
        fs::rename(&sample.fixture.linked, &away).unwrap();
        assert!(sample.open_selected(held).is_err());
        fs::rename(&away, &sample.fixture.linked).unwrap();
        assert!(sample.prepare(Choice::Linked).is_err());
        let main = pick(sample.folders(), Choice::Main);
        assert_eq!(sample.open_selected(main).unwrap().choice, Choice::Main);
    }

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
