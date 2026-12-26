use std::os::unix::fs::symlink;

use super::*;

fn fixture(repo: &Path, args: &[&str]) -> String {
    output(
        git(repo)
            .args([
                "-c",
                "user.name=Demo",
                "-c",
                "user.email=demo@example.invalid",
            ])
            .args(args),
    )
    .unwrap()
    .trim()
    .to_owned()
}

fn create() -> (TempDir, PathBuf, PathBuf) {
    // macOS may supply a temporary directory through the /var symlink.
    // Exercise the same canonical path contract as real checkout discovery.
    let root = tempfile::tempdir_in(fs::canonicalize(std::env::temp_dir()).unwrap()).unwrap();
    let source = root.path().join("local source.git");
    let client = root.path().join("client.git");
    bare(&source, "main").unwrap();
    bare(&client, "main").unwrap();
    let tree = fixture(&source, &["hash-object", "-w", "-t", "tree", "/dev/null"]);
    let base = fixture(&source, &["commit-tree", &tree, "-m", "base"]);
    for name in ["main", "feature/test", "other"] {
        let tip = fixture(&source, &["commit-tree", &tree, "-p", &base, "-m", name]);
        fixture(
            &source,
            &["update-ref", &format!("refs/heads/{name}"), &tip],
        );
    }
    fixture(&source, &["update-ref", "refs/tags/omit", &base]);
    (root, source, client)
}

#[test]
fn private_fetch_and_import_include_only_the_requested_histories() {
    let (_root, source, client) = create();
    let branches = ["feature/test".to_owned(), "main".to_owned()];
    let refs = fixture(&source, &["show-ref"]);
    let expected = branches
        .iter()
        .map(|name| fixture(&source, &["rev-parse", name]))
        .collect::<Vec<_>>();
    let unrelated = fixture(&source, &["rev-parse", "other"]);
    let fetched = download(&source, &branches).unwrap();
    assert_eq!(fetched.tips, expected);
    assert!(!fetched.repository().join("FETCH_HEAD").exists());
    assert_eq!(
        fixture(
            fetched.repository(),
            &["for-each-ref", "--format=%(refname)"]
        ),
        "refs/heads/feature/test\nrefs/heads/main"
    );
    assert!(pack_files(&client.join("objects/pack")).unwrap().is_empty());
    fetched.import(&client).unwrap();
    fetched.import(&client).unwrap();
    for oid in &expected {
        assert_eq!(fixture(&client, &["cat-file", "-t", oid]), "commit");
    }
    assert!(!git(&client)
        .args(["cat-file", "-e", &unrelated])
        .status()
        .unwrap()
        .success());
    assert_eq!(fixture(&client, &["for-each-ref"]), "");
    assert!(!client.join("FETCH_HEAD").exists());
    assert_eq!(fixture(&source, &["show-ref"]), refs);
    assert_eq!(pack_files(&client.join("objects/pack")).unwrap().len(), 2);
}

#[test]
fn packed_source_and_packed_heads_can_be_read_without_installing_their_indexes() {
    let (_root, source, client) = create();
    fixture(&source, &["repack", "-ad"]);
    fixture(&source, &["pack-refs", "--all"]);
    let fetch = download(&source, &["main".into()]).unwrap();
    fetch.import(&client).unwrap();
    assert_eq!(
        fixture(&client, &["rev-list", "--count", &fetch.tips[0]]),
        "2"
    );
    assert!(!client.join("packed-refs").exists());
}

#[test]
fn source_settings_hooks_and_alternate_objects_are_not_transport_authority() {
    let (_root, source, _) = create();
    let config = source.join("config");
    let plain = fs::read_to_string(&config).unwrap();
    for extra in [
        "[include]\npath=unsafe",
        "[core]\nhooksPath=custom",
        "[uploadpack]\npackObjectsHook=false",
        "[remote \"origin\"]\npromisor=true",
        "[extensions]\npartialClone=origin",
        "[url \"elsewhere\"]\ninsteadOf=/",
        "[credential]\nhelper=false",
        "[malformed",
    ] {
        fs::write(&config, format!("{plain}{extra}\n")).unwrap();
        assert!(download(&source, &["main".into()]).is_err(), "{extra}");
    }
    fs::write(&config, plain).unwrap();
    for name in [
        "hooks/uploadpack",
        "objects/info/alternates",
        "objects/info/http-alternates",
        "objects/pack/unsafe.promisor",
        "shallow",
        "info/grafts",
    ] {
        let path = source.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "disallowed").unwrap();
        assert!(download(&source, &["main".into()]).is_err(), "{name}");
        fs::remove_file(path).unwrap();
    }
    for name in [
        "missing",
        "refs/heads/main",
        "main:other",
        "--all",
        "*",
        "../out",
    ] {
        assert!(download(&source, &[name.into()]).is_err());
    }
    fs::write(source.join("refs/heads/main"), "ref: refs/heads/other\n").unwrap();
    assert!(download(&source, &["main".into()]).is_err());
}

#[test]
fn links_and_quarantine_tampering_never_publish_an_index() {
    let (root, source, client) = create();
    let fetch = download(&source, &["main".into()]).unwrap();
    let pack = client.join("objects/pack");
    let outside = root.path().join("outside");
    fs::rename(&pack, &outside).unwrap();
    symlink(&outside, &pack).unwrap();
    assert!(fetch.import(&client).is_err());
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
    fs::remove_file(&pack).unwrap();
    fs::rename(&outside, &pack).unwrap();
    let ref_file = source.join("refs/heads/main");
    fs::rename(&ref_file, &outside).unwrap();
    symlink(&outside, &ref_file).unwrap();
    assert!(download(&source, &["main".into()]).is_err());
    fs::rename(&fetch.index.source, root.path().join("original")).unwrap();
    fs::write(&fetch.index.source, "replaced").unwrap();
    assert!(fetch.import(&client).is_err());
    assert!(fs::read_dir(pack).unwrap().next().is_none());
}

#[test]
fn existing_or_incomplete_pack_files_are_never_overwritten() {
    let (_root, source, client) = create();
    let fetch = download(&source, &["main".into()]).unwrap();
    let store = client.join("objects/pack");
    let pack = store.join(filename(&fetch.pack.source).unwrap());
    let index = store.join(filename(&fetch.index.source).unwrap());
    fs::write(&pack, "interrupted").unwrap();
    assert!(fetch.import(&client).is_err());
    assert!(!index.exists());
    fs::write(&index, "existing").unwrap();
    assert!(fetch.import(&client).is_err());
    assert_eq!(fs::read(&pack).unwrap(), b"interrupted");
    assert_eq!(fs::read(&index).unwrap(), b"existing");
}

#[test]
fn corrupt_objects_fail_in_the_private_sender() {
    let (_root, source, _) = create();
    let tip = fixture(&source, &["rev-parse", "main"]);
    let object = source.join("objects").join(&tip[..2]).join(&tip[2..]);
    fs::set_permissions(&object, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(object, b"invalid").unwrap();
    assert!(download(&source, &["main".into()]).is_err());
}
