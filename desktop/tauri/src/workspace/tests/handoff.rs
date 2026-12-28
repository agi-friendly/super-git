//! Native half of the disposable AppKit copy rehearsal. Nothing here is
//! linked into the application or registered as a renderer command.
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

use serde::Deserialize;
use serde_json::json;

use super::super::{Action, Checkout, DraftRequest, Reading, State, Workspace};
use crate::organizer::Organizer;
use crate::reader::Repository;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    name: String,
    members: [usize; 2],
    last: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    entries: [Checkout; 2],
    readings: [Reading; 3],
    spaces: [Layout; 2],
    tabs: [usize; 2],
    viewing: usize,
    pin: Repository,
    message: String,
}

// Replay normal model operations in memory. The new profile owns its
// space IDs, edit tokens and draft basis. File choices never enter this DTO.
fn prepare(data: Fixture) -> Result<State, String> {
    let mut state = State::new();
    state.register(data.entries.into(), None)?;
    state.revision = 1;
    for repo in [0, 1] {
        state.apply(Action::Open { repo })?;
    }
    state.apply(Action::Pin { repo: data.pin.id })?;
    let [main, linked, named] = data.readings;
    for (repo, reading) in [(0, main), (1, linked), (1, named)] {
        state.apply(Action::Select { repo })?;
        state.remember(repo, reading)?;
    }
    for layout in data.spaces {
        state.apply(Action::MoveTab {
            repo: layout.members[0],
            index: 0,
        })?;
        state.apply(Action::SaveTabs { name: layout.name })?;
        // Selecting a shared tab updates the active space's last view.
        // Activate the new space first to preserve its predecessor.
        state.apply(Action::Select { repo: layout.last })?;
    }
    state.apply(Action::MoveTab {
        repo: data.tabs[0],
        index: 0,
    })?;
    state.apply(Action::Select { repo: data.viewing })?;
    let view = state.draft(Some(&data.pin), DraftRequest::Open {})?;
    let token = json!(view)["token"].as_str().unwrap().to_owned();
    state.draft(
        Some(&data.pin),
        DraftRequest::Save {
            token,
            message: data.message,
        },
    )?;
    state.validate()?;
    Ok(state)
}

#[test]
#[ignore = "run tests/verify_legacy_handoff.py with a packaged reader and AppKit test build"]
fn private_copy() {
    let root = std::env::current_dir().unwrap();
    assert!(root.ends_with("organizer/v1/practice-check-handoff"));
    let dir = root.join("profile");
    let mut input = Vec::new();
    io::stdin().take(65537).read_to_end(&mut input).unwrap();
    assert!(input.len() <= 65536);
    let data: Fixture = serde_json::from_slice(&input).unwrap();
    for (entry, name) in data.entries.iter().zip(["atlas", "Atlas Review"]) {
        assert_eq!(entry.path, root.join("repos/north").join(name));
    }
    match std::env::var("HANDOFF_PHASE").unwrap().as_str() {
        phase @ ("interrupt" | "save") => {
            // Only touch a directory created exclusively by this process.
            let dir = if phase == "interrupt" {
                root.join("interrupted")
            } else {
                dir
            };
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            let mut ws = Workspace::open(&dir).unwrap();
            ws.persist(State::new()).unwrap();
            let file = dir.join("workspace.json");
            let before = fs::read(&file).unwrap();
            let pending = prepare(data).unwrap();
            let expected = serde_json::to_vec(&pending).unwrap();
            if phase == "interrupt" {
                // Simulate an interruption before publication. A new
                // process will independently perform the real save.
                drop(pending);
                drop(ws);
                assert_eq!(fs::read(&file).unwrap(), before);
                assert!(Workspace::open(&dir).unwrap().snapshot().entries.is_empty());
                return;
            }

            // A real failed temporary-file creation must leave the last
            // good session and the in-memory model untouched. Retry only
            // the same prepared bytes without any worker or Git access.
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
            let result = ws.persist(pending.clone());
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            assert!(result.unwrap_err().starts_with("Could not save"));
            assert_eq!(fs::read(&file).unwrap(), before);
            assert_eq!(serde_json::to_vec(&ws.state).unwrap(), before);
            ws.persist(pending).unwrap();
            assert_eq!(fs::read(&file).unwrap(), expected);
        }
        phase @ ("restart" | "copy") => {
            let practice = phase == "restart";
            let dir = if practice {
                dir
            } else {
                let value = std::env::var("HANDOFF_ID").unwrap();
                let id = uuid::Uuid::parse_str(&value).unwrap();
                root.parent()
                    .unwrap()
                    .join(format!("local-copy-{id}/profile"))
            };
            let mut ws = Workspace::open(&dir).unwrap();
            let draft = ws.draft(Some(&data.pin), DraftRequest::Open {}).unwrap();
            assert_eq!(draft.review_message().unwrap(), Some(data.message.as_str()));
            drop(ws);
            let app = Organizer::open(&dir, practice, practice).unwrap();
            let snapshot = app.snapshot().unwrap();
            let grants = [0, 1].map(|id| app.grant(id).unwrap().source);
            println!(
                "HANDOFF {}",
                json!({"snapshot": snapshot, "grants": grants})
            );
        }
        _ => panic!("unsupported rehearsal phase"),
    }
}
