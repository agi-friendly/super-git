// The test double replaces only the native picker and the process boundary.
// Everything from Details through ticket spending and final publication uses
// production code with an external disposable checkout.
use super::*;
use crate::{navigation::Action, patch_export, reader::Library, revision, workspace};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

struct Case {
    _temp: tempfile::TempDir,
    root: PathBuf,
    checkout: PathBuf,
    manager: Organizer,
    view: View,
    session: String,
    ticket: String,
}

fn git(root: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Example",
            "-c",
            "user.email=example@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}");
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

impl Case {
    fn new() -> Self {
        Self::profile(true)
    }

    fn profile(practice: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let folder = root.join("organizer/v1").join(if practice {
            "practice-v1-patch"
        } else {
            "local-patch"
        });
        let repos = folder.join("repos");
        let checkout = repos.join("Example");
        fs::create_dir_all(&checkout).unwrap();
        git(&checkout, &["init", "-q", "--template=", "-b", "main"]);
        fs::write(checkout.join("note"), "original\n").unwrap();
        git(&checkout, &["add", "note"]);
        git(&checkout, &["commit", "-qm", "Create a note"]);
        fs::write(checkout.join("note"), "staged\n").unwrap();
        git(&checkout, &["add", "note"]);
        fs::write(checkout.join("note"), "working\n").unwrap();

        let manager = Organizer::open(&folder.join("profile"), practice, false).unwrap();
        let boundary = practice.then_some(repos.as_path());
        let family = Library::preview_family(&checkout, boundary).unwrap();
        let library = Library::checkout_bound(&family[0], 0, boundary).unwrap();
        manager
            .with_layout(0, |model| {
                model.register(0, family)?;
                model.apply(1, workspace::Action::Open { repo: 0 })
            })
            .unwrap();

        let view = View::default();
        let session = view.begin().unwrap();
        let ticket = {
            let mut window = view.window.lock().unwrap();
            let nav = &mut window.navigation;
            let catalog = library.catalog();
            let query = nav
                .plan(
                    &Action::Open {
                        repo: 0,
                        scope: "HEAD".into(),
                    },
                    &catalog,
                )
                .unwrap();
            let page = library.read(query.clone()).unwrap();
            let posted = nav.publish(&query, page, &catalog[0], "public").unwrap();
            let page_ticket = serde_json::to_value(posted).unwrap()["ticket"]
                .as_str()
                .unwrap()
                .to_owned();
            let anchor = nav.anchor(&page_ticket, 0).unwrap();
            let request = revision::Request::Open {
                ticket: page_ticket,
                row: 0,
                mode: revision::Mode::Details,
            };
            let details = window.viewer.plan(&request, Some(anchor)).unwrap();
            let output = revision::inspect(
                &library,
                &catalog[0].identity,
                details.anchor.clone(),
                details.action.clone(),
            )
            .unwrap();
            let answer = window.viewer.publish(details, output).unwrap();
            serde_json::to_value(answer).unwrap()["ticket"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        Self {
            _temp: temp,
            root,
            checkout,
            manager,
            view,
            session,
            ticket,
        }
    }

    fn call(
        &self,
        generation: u64,
        request: Request,
        pick: impl FnOnce(&str) -> Option<PathBuf>,
    ) -> Result<Value, String> {
        run(
            &self.view,
            &self.manager,
            &self.session,
            generation,
            request,
            |prompt, _| Ok(pick(prompt)),
            |source, plan, _| {
                let worker::Source::Member {
                    id,
                    checkout,
                    boundary,
                } = source
                else {
                    panic!()
                };
                let library = Library::checkout_bound(checkout, *id, boundary.as_deref())?;
                patch_export::inspect(&library, plan.clone())
            },
        )
        .map(|reply| serde_json::to_value(reply).unwrap())
    }

    fn preview(&self, generation: u64) -> Value {
        self.call(
            generation,
            Request::Preview {
                ticket: self.ticket.clone(),
                parent: None,
                format: Format::Raw,
            },
            |_| panic!("preview opened picker"),
        )
        .unwrap()["value"]
            .clone()
    }
}

fn save(preview: &Value) -> Request {
    Request::Save {
        ticket: preview["ticket"].as_str().unwrap().to_owned(),
    }
}

#[test]
fn ordinary_details_never_authorize_the_patch_reader_or_picker() {
    let c = Case::profile(false);
    for request in [
        Request::Preview {
            ticket: c.ticket.clone(),
            parent: None,
            format: Format::Raw,
        },
        Request::Save {
            ticket: c.ticket.clone(),
        },
    ] {
        let rejected = run(
            &c.view,
            &c.manager,
            &c.session,
            1,
            request,
            |_, _| panic!("ordinary profile opened the picker"),
            |_, _, _| panic!("ordinary profile read a patch"),
        );
        assert_eq!(rejected.err().as_deref(), Some(DENIED));
    }
    let state = c.view.window.lock().unwrap();
    assert!(state.viewer.details_row(&c.ticket).is_ok());
}

#[test]
fn only_opaque_tickets_ordinals_and_formats_may_cross_ipc() {
    for key in [
        "path",
        "filename",
        "sha",
        "bytes",
        "args",
        "approved",
        "extension",
        "overwrite",
    ] {
        for mut object in [
            json!({"kind":"save", "ticket":"q"}),
            json!({"kind":"preview","ticket":"q","parent":null,"format":"email"}),
        ] {
            object[key] = "extra".into();
            assert!(serde_json::from_value::<Request>(object).is_err());
        }
    }
}

#[test]
fn save_spends_one_details_grant_and_preserves_local_edits() {
    let c = Case::new();
    let head = git(&c.checkout, &["rev-parse", "HEAD"]);
    let index = fs::read(c.checkout.join(".git/index")).unwrap();
    let dest = c.root.join("한글 example.patch");
    let file = c.preview(1);
    assert_eq!(file["commit"], head);
    let result = c
        .call(2, save(&file), |message| {
            assert!(message.contains(&head));
            assert!(message.contains(file["sha256"].as_str().unwrap()));
            Some(dest.clone())
        })
        .unwrap();
    assert_eq!(result["kind"], "saved");
    assert_eq!(result["value"]["sha256"], file["sha256"]);
    assert!(!result.to_string().contains(dest.to_str().unwrap()));
    let bytes = fs::read_to_string(dest).unwrap();
    assert!(
        bytes.contains("+original") && !bytes.contains("+working") && !bytes.contains("+staged")
    );
    assert!(c.call(3, save(&file), |_| panic!()).is_err());
    assert_eq!(fs::read(c.checkout.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(c.checkout.join("note")).unwrap(), b"working\n");
    assert_eq!(git(&c.checkout, &["rev-parse", "HEAD"]), head);
}

#[test]
fn picker_cancel_retry_close_and_profile_destination_deny_replay() {
    let c = Case::new();
    let file = c.preview(1);
    assert_eq!(
        c.call(2, save(&file), |_| None).unwrap()["kind"],
        "cancelled"
    );
    assert!(c.call(3, save(&file), |_| panic!()).is_err());
    let file = c.preview(4);
    let profile = c
        .root
        .join("organizer/v1/practice-v1-patch/profile/output.patch");
    assert!(c.call(5, save(&file), |_| Some(profile.clone())).is_err());
    assert!(!profile.exists());
    assert!(c.call(6, save(&file), |_| panic!()).is_err());
    let file = c.preview(7);
    let output = c.root.join("close.patch");
    assert!(c
        .call(8, save(&file), |_| {
            c.view.cancel_panel(&c.session, 9, false).unwrap();
            Some(output.clone())
        })
        .is_err());
    assert!(!output.exists());
}

#[test]
fn real_head_move_while_picking_refuses_stale_bytes_even_if_the_view_did_not_reload() {
    let c = Case::new();
    let file = c.preview(1);
    let output = c.root.join("drift.patch");
    assert!(c
        .call(2, save(&file), |_| {
            git(&c.checkout, &["commit", "-qm", "A new head"]);
            Some(output.clone())
        })
        .is_err());
    assert!(!output.exists());
    assert!(c.call(3, save(&file), |_| panic!()).is_err());
    assert_eq!(
        git(&c.checkout, &["log", "-1", "--format=%s"]),
        "A new head"
    );
}

#[test]
fn cancellation_is_not_a_read_and_cannot_revoke_a_newer_preview() {
    let c = Case::new();
    let first = c.preview(1);
    c.view.pending.store(8, Ordering::Release);
    assert_eq!(
        c.call(2, Request::Cancel {}, |_| panic!()).unwrap()["kind"],
        "cancelled"
    );
    assert_eq!(c.view.pending.swap(0, Ordering::AcqRel), 8);
    assert!(c.call(3, save(&first), |_| panic!()).is_err());

    let current = c.preview(5);
    for stale in [4, 5, u64::MAX] {
        assert!(c.call(stale, Request::Cancel {}, |_| panic!()).is_err());
    }
    let mut opened = false;
    c.call(6, save(&current), |_| {
        opened = true;
        None
    })
    .unwrap();
    assert!(opened);
}

#[test]
fn cancel_before_worker_return_and_new_inspection_revoke_current_details() {
    let c = Case::new();
    let output = c.root.join("cancel.patch");
    let preview = c.preview(1);
    assert!(run(
        &c.view,
        &c.manager,
        &c.session,
        2,
        save(&preview),
        |_, _| Ok(Some(output.clone())),
        |source, plan, _| {
            let worker::Source::Member {
                id,
                checkout,
                boundary,
            } = source
            else {
                panic!()
            };
            let library = Library::checkout_bound(checkout, *id, boundary.as_deref())?;
            let read = patch_export::inspect(&library, plan.clone())?;
            // Saturate the other slots while this approved save rechecks Git.
            // Closing the panel must revoke publication even under backpressure.
            assert_eq!(c.view.pending.swap(8, Ordering::AcqRel), 1);
            let result = c.call(3, Request::Cancel {}, |_| panic!());
            assert_eq!(c.view.pending.swap(1, Ordering::AcqRel), 8);
            assert_eq!(result.unwrap()["kind"], "cancelled");
            Ok(read)
        }
    )
    .is_err());
    assert!(!output.exists());
    let (ticket, row) = c
        .view
        .window
        .lock()
        .unwrap()
        .viewer
        .details_row(&c.ticket)
        .unwrap();
    let _pending = c
        .view
        .inspect(
            &c.session,
            1,
            revision::Request::Open {
                ticket,
                row,
                mode: revision::Mode::Files,
            },
        )
        .unwrap();
    assert!(c
        .call(
            4,
            Request::Preview {
                ticket: c.ticket.clone(),
                format: Format::Raw,
                parent: None,
            },
            |_| panic!()
        )
        .is_err());
}

#[test]
fn changed_profile_cannot_publish_or_replay_a_save() {
    let c = Case::new();
    let file = c.preview(1);
    let output = c.root.join("moved.patch");
    let state = c
        .root
        .join("organizer/v1/practice-v1-patch/profile/workspace.json");
    assert!(c
        .call(2, save(&file), |_| {
            fs::write(&state, b"external change").unwrap();
            Some(output.clone())
        })
        .is_err());
    assert!(!output.exists());
    assert!(c.call(3, save(&file), |_| panic!()).is_err());
    assert_eq!(fs::read(state).unwrap(), b"external change");
}

#[test]
fn statistics_require_the_same_live_details_page_and_never_enable_an_ordinary_read() {
    use crate::revision::statistics;
    let request = |ticket: &str, parent: Option<usize>| {
        serde_json::from_value::<statistics::Request>(json!({"ticket":ticket, "parent":parent}))
            .unwrap()
    };
    let ordinary = Case::profile(false);
    assert!(ordinary
        .view
        .file_statistics(
            &ordinary.manager,
            &ordinary.session,
            1,
            request(&ordinary.ticket, None)
        )
        .is_err());

    let c = Case::new();
    let source = c.manager.grant(0).unwrap().source;
    let worker::Source::Member {
        id,
        checkout,
        boundary,
    } = source
    else {
        panic!()
    };
    let library = Library::checkout_bound(&checkout, id, boundary.as_deref()).unwrap();
    let mut state = c.view.window.lock().unwrap();
    let live = request(&c.ticket, None);
    assert!(state
        .viewer
        .statistics_plan(&state.navigation, &request(&c.ticket, Some(1)))
        .is_err());
    let plan = state
        .viewer
        .statistics_plan(&state.navigation, &live)
        .unwrap();
    let read = || statistics::inspect(&library, plan.clone()).unwrap();
    let valid = state
        .viewer
        .publish_statistics(&state.navigation, &live, read())
        .unwrap();
    let shown = serde_json::to_value(valid).unwrap();
    assert_eq!(shown["rows"][0]["added"], 1);
    assert_eq!(shown["rows"][0]["removed"], 0);
    assert_eq!(shown["rows"][0]["index"], 0);
    assert_eq!(shown["parent"], Value::Null);
    assert!(!shown.to_string().contains("identity"));
    let output = read();
    state.viewer.revoke_details();
    assert!(state
        .viewer
        .publish_statistics(&state.navigation, &live, output)
        .is_err());
}
