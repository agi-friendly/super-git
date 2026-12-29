mod history;
mod history_seed;
mod observation;
mod paired;
mod profiles;
mod stage_consent;
mod stage_selection;

use super::*;

#[test]
fn never_accept_owner_proof_path_or_confirmation_from_ipc() {
    for name in [
        "path",
        "id",
        "approve",
        "confirmed",
        "plan_id",
        "message",
        "version",
        "index",
        "target",
        "replace",
        "action",
    ] {
        let mut request = serde_json::json!({"kind":"request","token":"invalid"});
        request[name] = true.into();
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
}

use crate::{
    changes,
    reader::Library,
    workspace::{Action, DraftRequest, Workspace},
};
use std::{cell::Cell, env, fs, path::Path, process::Command};

const MESSAGE: &str = "Record selected version\n\n별도 검증";
fn git(path: &Path, args: &[&str]) -> Vec<u8> {
    let process = Command::new("/usr/bin/git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(process.status.success(), "{args:?}");
    process.stdout
}

struct Lab {
    writer: Writer,
    manager: Organizer,
    view: View,
    key: String,
    sequence: Cell<u64>,
}

impl Lab {
    fn open(profile: &Path) -> Self {
        let (manager, writer) = Writer::session(profile, false).unwrap();
        let view = View::default();
        let key = view.begin().unwrap();
        if manager.snapshot().unwrap().entries.is_empty() {
            let root = profile.parent().unwrap().join("repos");
            let mut pair = Vec::new();
            for name in ["Atlas", "Garden"] {
                let mut rows = Library::preview_family(&root.join(name), Some(&root)).unwrap();
                assert_eq!(rows.len(), 1);
                pair.push(rows.remove(0));
            }
            manager
                .with_write_pin(|m| {
                    m.register(0, pair)?;
                    for repo in [0, 1] {
                        m.apply(m.snapshot().revision, Action::Open { repo })?;
                    }
                    let entry = m.entry(0).unwrap().clone();
                    let fresh = Library::checkout_bound(&entry, 0, None)?
                        .catalog()
                        .remove(0);
                    let token = serde_json::to_value(m.draft(Some(&fresh), DraftRequest::Open {})?)
                        .unwrap()["token"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    m.draft(
                        Some(&fresh),
                        DraftRequest::Save {
                            token,
                            message: MESSAGE.into(),
                        },
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        let state = manager.snapshot().unwrap();
        assert_eq!((state.target, state.viewing), (Some(0), Some(1)));
        Self {
            writer,
            manager,
            view,
            key,
            sequence: Cell::new(0),
        }
    }
    fn ask(
        &self,
        req: Request,
        decision: impl FnOnce(Kind, bool, String, Arc<AtomicBool>) -> bool,
    ) -> Result<Reply, String> {
        let id = self.sequence.get() + 1;
        self.sequence.set(id);
        self.writer
            .handle(&self.manager, &self.view, &self.key, id, req, |request| {
                decision(
                    request.action,
                    request.replace,
                    request.text,
                    request.cancelled,
                )
            })
    }
    fn read(&self, req: Request) -> Result<Reply, String> {
        self.ask(req, |_, _, _, _| panic!("unexpected consent"))
    }
    fn preview(&self, action: Kind, path: &str) -> Box<Preview> {
        self.preview_paths(action, &[path])
    }

    fn preview_paths(&self, action: Kind, paths: &[&str]) -> Box<Preview> {
        let c = self
            .manager
            .with_write_pin(|m| Ok(m.entry(0).unwrap().clone()))
            .unwrap();
        let changes::Reply::List { rows, snapshot, .. } =
            changes::workspace(&c, 0, changes::Request::List {}, c.path.parent()).unwrap()
        else {
            panic!()
        };
        let chosen = paths
            .iter()
            .map(|path| rows.iter().position(|r| r.path == *path).unwrap())
            .collect();
        let Reply::Preview(review) = self
            .read(Request::Preview {
                snapshot,
                rows: chosen,
                action,
            })
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(review.display.action, action);
        let mut expected = paths.to_vec();
        expected.sort_unstable();
        assert_eq!(review.display.paths, expected);
        review
    }
    fn verify(&self, recorded: &str) -> Reply {
        let Reply::Record {
            outcome,
            token: Some(token),
            ..
        } = self.read(Request::State {}).unwrap()
        else {
            panic!("missing record")
        };
        assert_eq!(recorded, outcome);
        let answer = self
            .read(Request::Verify {
                token: token.clone(),
            })
            .unwrap();
        assert!(self.read(Request::Verify { token }).is_err());
        answer
    }
}

fn request(r: &Preview) -> Request {
    Request::Confirm {
        token: r.token.clone(),
    }
}

fn fresh_profile(root: &Path) -> PathBuf {
    let output = Command::new("/usr/bin/python3")
        .args(["-I", "-B", "writer_lab.py", "--fresh", "--setup-only"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("HOME", root)
        .env("SUPER_GIT_DOGFOOD_ROOT", root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let profile = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(profile.starts_with(root));
    profile
}

#[test]
fn workspace_decisions() {
    if env::var_os("SG_WRITER_TEST_CHILD").is_none() {
        let sandbox = tempfile::Builder::new()
            .prefix("writer-gate-")
            .tempdir()
            .unwrap();
        let root = sandbox.path().canonicalize().unwrap();
        for case in [
            "recover",
            "stale",
            "replace",
            "tamper",
            "cancel",
            "boundary",
            "stage-selection",
        ] {
            let profile = fresh_profile(&root);
            let base = profile.parent().unwrap();
            let scratch = base.join("run-test");
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&scratch).unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "writer::tests::workspace_decisions",
                    "--nocapture",
                ])
                .current_dir(&scratch)
                .env_clear()
                .env("PATH", "/usr/bin")
                .env("HOME", base.join("home"))
                .env("SG_CHANGES_MODE", "native")
                .env("SG_CHANGES_HOME", base.join("home"))
                .env("SG_CHANGES_XDG", base.join("xdg"))
                .env("XDG_CONFIG_HOME", base.join("xdg"))
                .env("TMPDIR", &scratch)
                .env("CFFIXED_USER_HOME", &scratch)
                .env("SG_WRITER_TEST_CHILD", case)
                .status()
                .unwrap();
            assert!(result.success(), "{case}");
        }
        if env::var_os("SG_KEEP_WRITER_TESTS").as_deref() == Some("1".as_ref()) {
            eprintln!("Synthetic evidence: {}", sandbox.keep().display());
        }
        return;
    }
    let case = env::var("SG_WRITER_TEST_CHILD").unwrap();
    let base = env::current_dir().unwrap().parent().unwrap().to_owned();
    let profile = base.join("profile");
    let checkout = base.join("repos/Atlas");
    let other = base.join("repos/Garden");
    prepare(&profile, false).unwrap();
    let before = files(&other);
    let lab = Lab::open(&profile);
    match case.as_str() {
        "boundary" => {
            let approved = lab.preview(Kind::Commit, "map.txt");
            let outside = base.join("not-in-repos");
            git(
                &checkout,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "--detach",
                    outside.to_str().unwrap(),
                    "HEAD",
                ],
            );
            let before = files(&outside);
            let grant = lab.manager.grant(0).unwrap();
            let crate::worker::Source::Member {
                checkout: c,
                boundary: Some(root),
                ..
            } = grant.source
            else {
                panic!("lost lab boundary")
            };
            assert_eq!(root, base.join("repos"));
            assert!(Library::checkout_bound(&c, 0, Some(&root)).is_err());
            assert!(changes::workspace(&c, 0, changes::Request::List {}, Some(&root)).is_err());
            assert!(lab.read(request(&approved)).is_err());
            assert_eq!(files(&outside), before);
        }
        "cancel" => {
            let original = files(&checkout);
            let review = lab.preview(Kind::Stage, "extra.txt");
            lab.writer
                .cancel_after_intent
                .store(true, Ordering::Release);
            assert!(matches!(
                lab.ask(request(&review), |_, _, _, _| true),
                Ok(Reply::Record {
                    outcome: "notApplied",
                    token: None,
                    ..
                })
            ));
            drop(lab);
            let next = Lab::open(&profile);
            assert!(matches!(
                next.read(Request::State {}),
                Ok(Reply::Record {
                    outcome: "notApplied",
                    token: None,
                    ..
                })
            ));
            assert!(next.read(request(&review)).is_err());
            next.preview(Kind::Stage, "extra.txt");
            assert_eq!(files(&checkout), original);
        }
        "stage-selection" => stage_selection::exercise(lab, &profile, &checkout),
        "recover" => recover(lab, &profile, &checkout),
        "stale" => stale(&lab, &checkout),
        "replace" => replace(&lab, &checkout),
        "tamper" => tamper(lab, &profile, &checkout),
        _ => panic!(),
    }
    assert_eq!(files(&other), before);
    let data = fs::read(profile.join("workspace.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(saved["drafts"]["records"][0]["message"], MESSAGE);
    assert_eq!(saved["target"], 0);
    assert_eq!(saved["viewing"], 1);
    assert_eq!(saved["tabs"], serde_json::json!([0, 1]));
    eprintln!("Verified {case}, unchanged sibling and retained A pin, draft and B viewing.");
}

fn files(root: &Path) -> std::collections::BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut result = std::collections::BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let p = entry.unwrap().path();
        let meta = fs::symlink_metadata(&p).unwrap();
        if meta.is_dir() {
            result.extend(files(&p));
        } else {
            assert!(meta.is_file());
            result.insert(p.clone(), (fs::read(&p).unwrap(), meta.modified().unwrap()));
        }
    }
    result
}

fn recover(lab: Lab, profile: &Path, path: &Path) {
    let head = git(path, &["rev-parse", "HEAD"]);
    let stage = lab.preview(Kind::Stage, "extra.txt");
    assert!(stage.patch.contains("-old\n+new\n"));
    assert_eq!(stage.remaining_staged, ["guide.md", "map.txt"]);
    lab.writer
        .interrupt_after_git
        .store(true, Ordering::Release);
    assert!(matches!(
        lab.ask(request(&stage), |kind, overwrite, text, _| {
            assert!(kind == Kind::Stage && !overwrite && text.contains("-old\n+new"));
            true
        }),
        Ok(Reply::Unknown { .. })
    ));
    assert!(lab.read(request(&stage)).is_err());
    assert!(lab
        .read(Request::Preview {
            action: Kind::Stage,
            snapshot: "0".repeat(64),
            rows: vec![0]
        })
        .is_err());
    assert_eq!(git(path, &["show", ":extra.txt"]), b"new\n");
    assert_eq!(git(path, &["rev-parse", "HEAD"]), head);
    let installed = files(path);
    drop(lab);
    let lab = Lab::open(profile);
    assert!(matches!(
        lab.verify("unknown"),
        Reply::Record {
            outcome: "verified",
            index: Some(_),
            ..
        }
    ));
    assert_eq!(files(path), installed);
    let review = lab.preview(Kind::Commit, "map.txt");
    assert!(review.patch.contains("-base\n+staged\n"));
    assert!(review.excluded_patch.contains("-staged\n+working\n"));
    assert_eq!(review.remaining_staged, ["extra.txt", "guide.md"]);
    assert_eq!(review.message.as_deref(), Some(MESSAGE));
    let old_index = fs::read(path.join(".git/index")).unwrap();
    lab.writer
        .interrupt_after_git
        .store(true, Ordering::Release);
    assert!(matches!(
        lab.ask(request(&review), |kind, replace, text, _| {
            assert!(kind == Kind::Commit && !replace && text.contains(MESSAGE));
            true
        }),
        Ok(Reply::Unknown { .. })
    ));
    assert!(lab.read(request(&review)).is_err());
    let committed = git(path, &["rev-parse", "HEAD"]);
    assert_eq!(git(path, &["rev-parse", "HEAD^"]), head);
    assert_eq!(git(path, &["rev-list", "--count", "HEAD"]), b"2\n");
    assert_eq!(git(path, &["show", "HEAD:map.txt"]), b"staged\n");
    assert_eq!(git(path, &["show", "HEAD:extra.txt"]), b"old\n");
    assert_eq!(git(path, &["show", ":guide.md"]), b"guide\n");
    assert_eq!(fs::read(path.join("map.txt")).unwrap(), b"working\n");
    assert_eq!(fs::read(path.join(".git/index")).unwrap(), old_index);
    drop(lab);
    let saved = files(path);
    let next = Lab::open(profile);
    let Reply::Record {
        outcome: "verified",
        commit: Some(sha),
        ..
    } = next.verify("unknown")
    else {
        panic!("missing recovered commit")
    };
    assert_eq!(committed, format!("{sha}\n").as_bytes());
    assert_eq!(files(path), saved);
    assert!(matches!(
        next.verify("recorded"),
        Reply::Record {
            outcome: "verified",
            ..
        }
    ));
    assert_eq!(files(path), saved);
    eprintln!("Recovered staged subset and exact commit {sha}");
}

fn stale(lab: &Lab, path: &Path) {
    let original = files(path);
    let initial = lab.preview(Kind::Stage, "map.txt");
    assert!(matches!(
        lab.ask(request(&initial), |_, overwrite, _, _| {
            assert!(overwrite);
            false
        }),
        Ok(Reply::Cancelled)
    ));
    assert!(lab.read(request(&initial)).is_err());
    let before = lab.preview(Kind::Commit, "map.txt");
    assert!(matches!(lab.read(Request::Cancel {}), Ok(Reply::Cancelled)));
    assert!(lab.read(request(&before)).is_err());
    let review = lab.preview(Kind::Commit, "map.txt");
    let pin = |repo| {
        lab.manager
            .with_write_pin(|m| m.apply(m.snapshot().revision, Action::Pin { repo }))
            .unwrap()
    };
    pin(1);
    pin(0);
    assert!(lab.read(request(&review)).is_err());
    let expired = lab.preview(Kind::Commit, "map.txt");
    lab.writer
        .owner
        .lock()
        .unwrap()
        .review
        .as_mut()
        .unwrap()
        .expire();
    assert!(lab.read(request(&expired)).is_err());
    let cancelled = lab.preview(Kind::Commit, "map.txt");
    assert!(lab
        .ask(request(&cancelled), |_, _, _, stop| {
            lab.read(Request::Cancel {}).unwrap();
            assert!(stop.load(Ordering::Acquire));
            true
        })
        .is_err());
    assert_eq!(files(path), original);

    let mut second =
        Workspace::open(&lab.writer.profile.parent().unwrap().join("second-profile")).unwrap();
    let entry = lab
        .manager
        .with_write_pin(|m| Ok(m.entry(0).unwrap().clone()))
        .unwrap();
    second.register(0, vec![entry]).unwrap();
    second.apply(1, Action::Open { repo: 0 }).unwrap();
    let before = lab.preview(Kind::Commit, "map.txt");
    let parent = git(path, &["rev-parse", "HEAD"]);
    let shared = &second.entry(0).unwrap().path;
    git(shared, &["add", "--", "extra.txt"]);
    let changed = files(path);
    assert!(lab.read(request(&before)).is_err());
    assert_eq!(files(path), changed);

    let during = lab.preview(Kind::Commit, "map.txt");
    assert!(lab
        .ask(request(&during), |_, _, _, _| {
            git(shared, &["add", "--", "map.txt"]);
            true
        })
        .is_err());
    assert_eq!(git(path, &["show", ":map.txt"]), b"working\n");
    assert_eq!(git(path, &["rev-parse", "HEAD"]), parent);
    assert!(lab
        .writer
        .journal
        .lock()
        .unwrap()
        .latest()
        .unwrap()
        .is_none());
}

fn replace(lab: &Lab, path: &Path) {
    let preview = lab.preview(Kind::Stage, "map.txt");
    assert_eq!(preview.overwrites, ["map.txt"]);
    assert!(preview.patch.contains("-staged\n+working\n"));
    let original = git(path, &["show-ref"]);
    let map = path.join("map.txt");
    fs::write(&map, b"changed\n").unwrap();
    assert!(lab.read(request(&preview)).is_err());
    assert_eq!(git(path, &["show", ":map.txt"]), b"staged\n");
    fs::write(&map, b"working\n").unwrap();
    let preview = lab.preview(Kind::Stage, "map.txt");
    assert!(matches!(
        lab.ask(request(&preview), |kind, replace, text, _| {
            assert!(
                kind == Kind::Stage
                    && replace
                    && text.contains("Replaces existing staged versions\nmap.txt")
            );
            true
        }),
        Ok(Reply::Record {
            outcome: "verified",
            index: Some(_),
            ..
        })
    ));
    assert_eq!(git(path, &["show", ":map.txt"]), b"working\n");
    assert_eq!(git(path, &["show", ":guide.md"]), b"guide\n");
    assert_eq!(git(path, &["show", ":extra.txt"]), b"old\n");
    assert_eq!(git(path, &["show-ref"]), original);
    let receipt = files(path);
    assert!(lab.read(request(&preview)).is_err());
    assert_eq!(files(path), receipt);
    let profile = lab.writer.profile.join("workspace.json");
    let commit = lab.preview(Kind::Commit, "map.txt");
    let copy = fs::read(&profile).unwrap();
    fs::rename(&profile, profile.with_extension("parked")).unwrap();
    fs::write(profile, copy).unwrap();
    assert!(lab.read(request(&commit)).is_err());
    assert_eq!(files(path), receipt);
}

fn tamper(lab: Lab, profile: &Path, path: &Path) {
    let preview = lab.preview(Kind::Commit, "map.txt");
    let answer = lab.ask(request(&preview), |_, _, _, _| true).unwrap();
    assert!(matches!(
        answer,
        Reply::Record {
            outcome: "verified",
            commit: Some(_),
            ..
        }
    ));
    let locks = [
        "refs/heads/main.lock",
        "packed-refs.lock",
        "HEAD.lock",
        "index.lock",
    ];
    for name in locks {
        let lock = path.join(".git").join(name);
        fs::File::create_new(&lock).unwrap();
        assert!(matches!(
            lab.verify("recorded"),
            Reply::Record {
                outcome: "unknown",
                ..
            }
        ));
        fs::rename(
            lock,
            path.parent().unwrap().join(Uuid::new_v4().to_string()),
        )
        .unwrap();
    }
    let object = |name: &str| {
        let oid = String::from_utf8(git(path, &["rev-parse", name])).unwrap();
        let oid = oid.trim();
        path.join(".git/objects").join(&oid[..2]).join(&oid[2..])
    };
    let alternate = object("HEAD:extra.txt");
    for name in ["HEAD:map.txt", "HEAD^{tree}", "HEAD^", "HEAD"] {
        let file = object(name);
        let held = path.parent().unwrap().join("held-object");
        fs::rename(&file, &held).unwrap();
        fs::copy(&alternate, &file).unwrap();
        let before = files(path);
        assert!(matches!(
            lab.verify("recorded"),
            Reply::Record {
                outcome: "unknown",
                commit: None,
                ..
            }
        ));
        assert_eq!(files(path), before);
        fs::rename(
            &file,
            path.parent().unwrap().join(Uuid::new_v4().to_string()),
        )
        .unwrap();
        fs::rename(held, file).unwrap();
    }
    assert!(matches!(
        lab.verify("recorded"),
        Reply::Record {
            outcome: "verified",
            ..
        }
    ));
    drop(lab);
    let log = profile.join("writer-v1.jsonl");
    fs::rename(log, profile.join("held-journal")).unwrap();
    let reopened = Organizer::open(profile, false, false).unwrap();
    assert!(Writer::open(&reopened, false).is_err());
    drop(reopened);
    let old = profile.with_file_name("profile-retired");
    fs::rename(profile, &old).unwrap();
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(profile).unwrap();
    assert!(environment::fresh(profile).is_err());
    fs::rename(profile, profile.with_file_name("empty-copy")).unwrap();
    fs::rename(&old, profile).unwrap();
}
