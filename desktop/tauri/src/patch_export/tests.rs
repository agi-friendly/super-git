use super::*;
use crate::{navigation::Action, reader::Library};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(repo: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=patch@example.invalid",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .output()
        .unwrap();
    assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

struct Fixture {
    _temp: TempDir,
    repo: PathBuf,
    output: PathBuf,
    forbidden: Forbidden,
    parent: String,
    head: String,
    library: Library,
    nav: Navigation,
    ticket: String,
}

fn navigation(library: &Library) -> (Navigation, String) {
    let mut nav = Navigation::default();
    let catalog = library.catalog();
    let request = nav
        .plan(
            &Action::Open {
                repo: 0,
                scope: "HEAD".into(),
            },
            &catalog,
        )
        .unwrap();
    let page = library.read(request.clone()).unwrap();
    let reply = nav.publish(&request, page, &catalog[0], "public").unwrap();
    let ticket = serde_json::to_value(reply).unwrap()["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    (nav, ticket)
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let repo = root.join("repo");
    let output = root.join("output");
    fs::create_dir(&repo).unwrap();
    fs::create_dir(&output).unwrap();
    git(&repo, &["init", "-q", "-b", "main", "--template="]);
    fs::write(repo.join("file"), b"base\n").unwrap();
    fs::write(repo.join("binary"), [0, 1, 255]).unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Base"]);
    let parent = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("file"), b"selected\n").unwrap();
    fs::write(repo.join("binary"), [0, 2, 255]).unwrap();
    git(&repo, &["add", "--all"]);
    git(&repo, &["commit", "-qm", "Selected"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    fs::write(repo.join("file"), b"working\n").unwrap();
    let library = Library::folder(&repo).unwrap();
    let (nav, ticket) = navigation(&library);
    let forbidden = Forbidden::new(vec![repo.clone(), repo.join(".git")]).unwrap();
    Fixture {
        _temp: temp,
        repo,
        output,
        forbidden,
        parent,
        head,
        library,
        nav,
        ticket,
    }
}

fn begin(exporter: &mut Exporter, fixture: &Fixture, generation: u64, format: Format) -> Plan {
    exporter
        .begin(
            "primary",
            "session",
            generation,
            &fixture.nav,
            Prepare {
                ticket: fixture.ticket.clone(),
                row: 0,
                parent: None,
                format,
            },
        )
        .unwrap()
}

fn publish(exporter: &mut Exporter, fixture: &Fixture, generation: u64, format: Format) -> Value {
    let plan = begin(exporter, fixture, generation, format);
    let output = inspect(&fixture.library, plan).unwrap();
    serde_json::to_value(
        exporter
            .publish("primary", "session", generation, &fixture.nav, output)
            .unwrap(),
    )
    .unwrap()
}

fn ticket(reply: &Value) -> &str {
    reply["ticket"].as_str().unwrap()
}

#[test]
fn renderer_cannot_supply_paths_bytes_objects_or_commit_a_choice() {
    for extra in [
        "path",
        "bytes",
        "sha256",
        "selection",
        "git_dir",
        "args",
        "output",
    ] {
        let mut value = json!({"ticket":"opaque","row":0,"parent":null,"format":"raw"});
        value[extra] = json!("malicious");
        assert!(serde_json::from_value::<Prepare>(value).is_err());
    }
    assert!(serde_json::from_value::<Prepare>(
        json!({"ticket":"opaque","row":0,"parent":"HEAD","format":"raw"})
    )
    .is_err());
    assert!(serde_json::from_value::<Prepare>(
        json!({"ticket":"opaque","row":0,"parent":null,"format":"exec"})
    )
    .is_err());
}

#[test]
fn verified_raw_and_email_save_actual_bytes_and_synthetic_git_oracle() {
    let fixture = fixture();
    let before_index = fs::read(fixture.repo.join(".git/index")).unwrap();
    let before_work = fs::read(fixture.repo.join("file")).unwrap();
    let mut exporter = Exporter::default();
    for (generation, format, name) in [
        (1, Format::Raw, "raw.patch"),
        (2, Format::Email, "mail.patch"),
    ] {
        let reply = publish(&mut exporter, &fixture, generation, format);
        assert_eq!(reply["kind"], "ready");
        assert_eq!(reply["commit"], fixture.head);
        assert_eq!(reply["parent"], fixture.parent);
        assert!(reply.get("bytes").is_none());
        assert!(!reply.to_string().contains(fixture.repo.to_str().unwrap()));
        assert!(!reply.to_string().contains("working"));
        let path = fixture.output.join(name);
        let choice = exporter
            .native_choice(
                "primary",
                "session",
                generation,
                &fixture.nav,
                ticket(&reply),
                path.clone(),
                &fixture.forbidden,
            )
            .unwrap();
        assert!(!path.exists());
        let receipt = serde_json::to_value(
            exporter
                .save(
                    "primary",
                    "session",
                    generation,
                    &fixture.nav,
                    ticket(&reply),
                    choice,
                    &fixture.forbidden,
                )
                .unwrap(),
        )
        .unwrap();
        let actual = fs::read(&path).unwrap();
        assert_eq!(receipt["size"], actual.len());
        assert_eq!(receipt["sha256"], format!("{:x}", Sha256::digest(&actual)));
        assert_eq!(reply["sha256"], receipt["sha256"]);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        assert!(exporter
            .native_choice(
                "primary",
                "session",
                generation,
                &fixture.nav,
                ticket(&reply),
                fixture.output.join("second.patch"),
                &fixture.forbidden
            )
            .is_err());
        let clone = fixture.output.join(format!("oracle-{generation}"));
        fs::create_dir(&clone).unwrap();
        git(
            &clone,
            &[
                "clone",
                "-q",
                "--no-hardlinks",
                "--no-checkout",
                fixture.repo.to_str().unwrap(),
                ".",
            ],
        );
        git(&clone, &["checkout", "-q", "--detach", &fixture.parent]);
        git(
            &clone,
            &["apply", "--check", "--index", path.to_str().unwrap()],
        );
        if format == Format::Email {
            // Actual mail application only in the disposable clone.
            git(&clone, &["am", path.to_str().unwrap()]);
            assert_eq!(
                git(&clone, &["show", "-s", "--format=%s", "HEAD"]),
                "Selected"
            );
            assert_eq!(
                git(&clone, &["show", "-s", "--format=%an", "HEAD"]),
                "Synthetic"
            );
        } else {
            git(&clone, &["apply", "--index", path.to_str().unwrap()]);
        }
        assert_eq!(
            git(&clone, &["write-tree"]),
            git(&fixture.repo, &["show", "-s", "--format=%T", &fixture.head])
        );
    }
    assert_eq!(
        fs::read(fixture.repo.join(".git/index")).unwrap(),
        before_index
    );
    assert_eq!(fs::read(fixture.repo.join("file")).unwrap(), before_work);
    assert_eq!(git(&fixture.repo, &["rev-parse", "HEAD"]), fixture.head);
    assert!(!fs::read_dir(&fixture.output).unwrap().any(|entry| entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".super-git-patch-")));
}

#[test]
fn save_denies_repository_aliases_existing_files_and_racing_creator() {
    let fixture = fixture();
    let mut exporter = Exporter::default();
    let reply = publish(&mut exporter, &fixture, 1, Format::Raw);
    let select = |path: PathBuf| {
        exporter.native_choice(
            "primary",
            "session",
            1,
            &fixture.nav,
            ticket(&reply),
            path,
            &fixture.forbidden,
        )
    };
    let bare = fixture.output.join("bare");
    fs::create_dir(&bare).unwrap();
    fs::write(bare.join("HEAD"), b"not a real ref").unwrap();
    fs::create_dir(bare.join("objects")).unwrap();
    let marker = fixture.output.join("marker");
    fs::create_dir(&marker).unwrap();
    fs::write(marker.join(".git"), b"fake marker").unwrap();
    let symlink = fixture.output.join("alias");
    std::os::unix::fs::symlink(&fixture.repo, &symlink).unwrap();
    let shared = fixture.output.join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
    let existing = fixture.output.join("existing.patch");
    fs::write(&existing, b"untouched").unwrap();
    for path in [
        fixture.repo.join("deny.patch"),
        fixture.repo.join(".git").join("deny.patch"),
        bare.join("deny.patch"),
        marker.join("deny.patch"),
        symlink.join("deny.patch"),
        existing.clone(),
        shared.join("deny.patch"),
        fixture.output.join("wrong.extension"),
    ] {
        assert!(select(path).is_err());
    }
    assert_eq!(fs::read(existing).unwrap(), b"untouched");
    let racing = fixture.output.join("racing.patch");
    let choice = select(racing.clone()).unwrap();
    fs::write(&racing, b"other creator").unwrap();
    assert!(exporter
        .save(
            "primary",
            "session",
            1,
            &fixture.nav,
            ticket(&reply),
            choice,
            &fixture.forbidden
        )
        .is_err());
    assert_eq!(fs::read(racing).unwrap(), b"other creator");
    assert!(exporter
        .native_choice(
            "primary",
            "session",
            1,
            &fixture.nav,
            ticket(&reply),
            fixture.output.join("new.patch"),
            &fixture.forbidden
        )
        .is_err());
}

#[test]
fn moved_folder_changed_registry_and_expired_or_cross_session_tokens_fail_closed() {
    let fixture = fixture();
    let mut exporter = Exporter::default();
    let reply = publish(&mut exporter, &fixture, 1, Format::Raw);
    let moved = fixture.output.join("moving");
    let old = fixture.output.join("moved");
    fs::create_dir(&moved).unwrap();
    let path = moved.join("file.patch");
    let choice = exporter
        .native_choice(
            "primary",
            "session",
            1,
            &fixture.nav,
            ticket(&reply),
            path.clone(),
            &fixture.forbidden,
        )
        .unwrap();
    fs::rename(&moved, &old).unwrap();
    fs::create_dir(&moved).unwrap();
    assert!(exporter
        .save(
            "primary",
            "session",
            1,
            &fixture.nav,
            ticket(&reply),
            choice,
            &fixture.forbidden
        )
        .is_err());
    assert!(!path.exists() && !old.join("file.patch").exists());

    let reply = publish(&mut exporter, &fixture, 2, Format::Raw);
    let path = fixture.output.join("registered.patch");
    let choice = exporter
        .native_choice(
            "primary",
            "session",
            2,
            &fixture.nav,
            ticket(&reply),
            path.clone(),
            &fixture.forbidden,
        )
        .unwrap();
    let forbidden = Forbidden::new(vec![fixture.output.clone(), fixture.repo.clone()]).unwrap();
    assert!(exporter
        .save(
            "primary",
            "session",
            2,
            &fixture.nav,
            ticket(&reply),
            choice,
            &forbidden
        )
        .is_err());
    assert!(!path.exists());

    let reply = publish(&mut exporter, &fixture, 3, Format::Raw);
    for (window, session, generation) in [
        ("secondary", "session", 3),
        ("primary", "wrong", 3),
        ("primary", "session", 2),
    ] {
        assert!(exporter
            .native_choice(
                window,
                session,
                generation,
                &fixture.nav,
                ticket(&reply),
                path.clone(),
                &fixture.forbidden
            )
            .is_err());
    }
    assert!(exporter
        .native_choice(
            "primary",
            "session",
            3,
            &Navigation::default(),
            ticket(&reply),
            path.clone(),
            &fixture.forbidden
        )
        .is_err());
    exporter.ready.as_mut().unwrap().expiry = Instant::now();
    assert!(exporter
        .native_choice(
            "primary",
            "session",
            3,
            &fixture.nav,
            ticket(&reply),
            path.clone(),
            &fixture.forbidden
        )
        .is_err());
    exporter.reset();
    assert!(exporter
        .native_choice(
            "primary",
            "session",
            3,
            &fixture.nav,
            ticket(&reply),
            path,
            &fixture.forbidden
        )
        .is_err());
}

#[test]
fn delayed_or_tampered_worker_cannot_publish_and_preview_is_not_artifact() {
    let fixture = fixture();
    let mut exporter = Exporter::default();
    let slow = begin(&mut exporter, &fixture, 1, Format::Raw);
    let active = begin(&mut exporter, &fixture, 2, Format::Raw);
    let delayed = inspect(&fixture.library, slow).unwrap();
    assert!(exporter
        .publish("primary", "session", 1, &fixture.nav, delayed)
        .is_err());
    let mut malformed = inspect(&fixture.library, active).unwrap();
    malformed.artifact.as_mut().unwrap().bytes.push(1);
    assert!(exporter
        .publish("primary", "session", 2, &fixture.nav, malformed)
        .is_err());

    let plan = begin(&mut exporter, &fixture, 3, Format::Raw);
    let mut result = inspect(&fixture.library, plan).unwrap();
    let artifact = result.artifact.as_mut().unwrap();
    // Only this synthetic internal fake worker response, never UI input.
    artifact.bytes = vec![b'a'; MAX_PREVIEW + 32];
    artifact.sha256 = format!("{:x}", Sha256::digest(&artifact.bytes));
    let display = serde_json::to_value(
        exporter
            .publish("primary", "session", 3, &fixture.nav, result)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(display["preview"].as_str().unwrap().len(), MAX_PREVIEW);
    assert_eq!(display["truncated"], true);
    assert!(display.get("bytes").is_none());
    exporter.cancel("primary", "session", 4).unwrap();
    assert!(exporter
        .native_choice(
            "primary",
            "session",
            3,
            &fixture.nav,
            ticket(&display),
            fixture.output.join("no.patch"),
            &fixture.forbidden
        )
        .is_err());
}

#[test]
fn linked_merge_parent_choices_are_derived_from_native_row() {
    let fixture = fixture();
    let linked = fixture.repo.parent().unwrap().join("linked");
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-qb",
            "side",
            linked.to_str().unwrap(),
            &fixture.parent,
        ],
    );
    fs::write(linked.join("side"), b"side\n").unwrap();
    git(&linked, &["add", "side"]);
    git(&linked, &["commit", "-qm", "Side"]);
    let first = git(&linked, &["rev-parse", "HEAD"]);
    git(
        &linked,
        &["merge", "-q", "--no-ff", "-m", "Merge main", "main"],
    );
    let merge = git(&linked, &["rev-parse", "HEAD"]);
    let checkout = Library::preview_family(&linked, None)
        .unwrap()
        .into_iter()
        .find(|entry| entry.path == linked)
        .unwrap();
    let index = fs::read(checkout.git_dir.join("index")).unwrap();
    let library = Library::checkout_bound(&checkout, 0, None).unwrap();
    let (nav, row_ticket) = navigation(&library);
    let mut exporter = Exporter::default();
    let request = |parent, format| Prepare {
        ticket: row_ticket.clone(),
        row: 0,
        parent,
        format,
    };
    let plan = exporter
        .begin("primary", "session", 1, &nav, request(None, Format::Raw))
        .unwrap();
    let choices = serde_json::to_value(
        exporter
            .publish(
                "primary",
                "session",
                1,
                &nav,
                inspect(&library, plan).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(choices["kind"], "parents");
    assert_eq!(choices["commit"], merge);
    assert_eq!(choices["parents"][0]["commit"], first);
    assert_eq!(choices["parents"][1]["commit"], fixture.head);
    assert_eq!(choices["parents"][1]["ordinal"], 2);
    assert_eq!(choices["raw_only"], true);
    assert!(choices.get("ticket").is_none());

    let plan = exporter
        .begin("primary", "session", 2, &nav, request(Some(2), Format::Raw))
        .unwrap();
    let reply = serde_json::to_value(
        exporter
            .publish(
                "primary",
                "session",
                2,
                &nav,
                inspect(&library, plan).unwrap(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(reply["commit"], merge);
    assert_eq!(reply["parent"], fixture.head);
    let path = fixture.output.join("merge.patch");
    let forbidden = Forbidden::new(vec![
        fixture.repo.clone(),
        fixture.repo.join(".git"),
        linked.clone(),
        checkout.git_dir.clone(),
    ])
    .unwrap();
    let choice = exporter
        .native_choice(
            "primary",
            "session",
            2,
            &nav,
            ticket(&reply),
            path.clone(),
            &forbidden,
        )
        .unwrap();
    exporter
        .save(
            "primary",
            "session",
            2,
            &nav,
            ticket(&reply),
            choice,
            &forbidden,
        )
        .unwrap();
    assert!(fs::read(&path)
        .unwrap()
        .windows(b"+side".len())
        .any(|part| part == b"+side"));

    let plan = exporter
        .begin("primary", "session", 3, &nav, request(Some(3), Format::Raw))
        .unwrap();
    assert!(inspect(&library, plan).is_err());
    let plan = exporter
        .begin(
            "primary",
            "session",
            4,
            &nav,
            request(Some(1), Format::Email),
        )
        .unwrap();
    assert!(inspect(&library, plan).is_err());
    assert_eq!(git(&linked, &["rev-parse", "HEAD"]), merge);
    assert_eq!(fs::read(checkout.git_dir.join("index")).unwrap(), index);
}

#[test]
fn redirected_registered_parent_cannot_be_followed_during_save_checks() {
    let fixture = fixture();
    let root = fixture.repo.parent().unwrap();
    let alias = root.join("old parent");
    std::os::unix::fs::symlink(&fixture.repo, &alias).unwrap();
    let guarded = Forbidden::new(vec![alias.join(".git")]).unwrap();
    let target = fixture.output.join("unsafe.patch");
    assert!(destination::validate(&target, &guarded, true).is_err());
    assert!(!target.exists());
}
