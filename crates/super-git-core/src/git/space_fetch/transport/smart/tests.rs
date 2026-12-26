use std::os::unix::fs::PermissionsExt;

use super::*;

const SERVICE: &[u8] = b"001e# service=git-upload-pack\n0000";

fn run(path: &Path, args: &[&str], request: &[u8]) -> Vec<u8> {
    // Use only the installed server's stateless plumbing, with pipes in
    // place of HTTP. No socket, credential or external endpoint is involved.
    let mut child = git(path)
        .args([
            "-c",
            "user.name=Demo",
            "-c",
            "user.email=demo@example.invalid",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(request).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "fixture {args:?}");
    out.stdout
}

fn command(path: &Path, args: &[&str]) -> String {
    String::from_utf8(run(path, args, &[]))
        .unwrap()
        .trim()
        .to_owned()
}

fn create() -> (tempfile::TempDir, std::path::PathBuf) {
    let root = private_directory(&fs::canonicalize(std::env::temp_dir()).unwrap()).unwrap();
    let source = root.path().join("source.git");
    bare(&source, "main").unwrap();
    let tree = command(&source, &["hash-object", "-w", "-t", "tree", "/dev/null"]);
    let base = command(&source, &["commit-tree", &tree, "-m", "Base"]);
    for name in ["main", "feature/walk", "other"] {
        let tip = command(&source, &["commit-tree", &tree, "-p", &base, "-m", name]);
        command(
            &source,
            &["update-ref", &format!("refs/heads/{name}"), &tip],
        );
    }
    command(&source, &["update-ref", "refs/heads/alias", "main"]);
    command(
        &source,
        &["tag", "-a", "arrival", "main", "-m", "Unrequested tag"],
    );
    (root, source)
}

fn advertise(source: &Path) -> Vec<u8> {
    let mut result = SERVICE.to_vec();
    result.extend(run(
        source,
        &["upload-pack", "--stateless-rpc", "--advertise-refs", "."],
        &[],
    ));
    result
}

fn receive(source: &Path, bytes: &[u8]) -> Vec<u8> {
    run(source, &["upload-pack", "--stateless-rpc", "."], bytes)
}

fn check_response(advert: &[u8], reply: &[u8]) -> Check<Download> {
    download(
        &["main".into()],
        || Ok(advert.to_vec()),
        |_, path| fs::write(path, reply).map_err(|_| TEMP),
    )
}

#[test]
fn stateless_rpc_deduplicates_wants_and_imports_only_approved_history() {
    let (root, source) = create();
    let main = command(&source, &["rev-parse", "main"]);
    let feature = command(&source, &["rev-parse", "feature/walk"]);
    let hidden = command(&source, &["rev-parse", "other"]);
    let tag = command(&source, &["rev-parse", "arrival"]);
    let branches = ["feature/walk".into(), "main".into(), "alias".into()];
    let fetched = download(
        &branches,
        || Ok(advertise(&source)),
        |request, path| {
            assert!(!path.exists());
            assert_eq!(
                fs::metadata(path.parent().unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                request,
                format!("003ewant {feature} no-progress\n0032want {main}\n00000009done\n")
                    .as_bytes()
            );
            fs::write(path, receive(&source, request)).map_err(|_| TEMP)
        },
    )
    .unwrap();
    assert_eq!(fetched.tips, [feature, main.clone(), main.clone()]);
    let client = root.path().join("client.git");
    bare(&client, "main").unwrap();
    fetched.import(&client).unwrap();
    assert_eq!(command(&client, &["rev-list", "--count", &main]), "2");
    assert!(command(&client, &["for-each-ref"]).is_empty());
    assert!(!client.join("FETCH_HEAD").exists());
    for oid in [hidden, tag] {
        assert!(!git(&client)
            .args(["cat-file", "-e", &oid])
            .status()
            .unwrap()
            .success());
    }
}

#[test]
fn valid_packs_cannot_smuggle_an_extra_branch_or_an_annotated_tag() {
    let (_root, source) = create();
    let adv = advertise(&source);
    let (_, unrelated) = negotiate(&adv, &["other".into()]).unwrap();
    let (_, both) = negotiate(&adv, &["main".into(), "other".into()]).unwrap();
    assert!(check_response(&adv, &receive(&source, &unrelated)).is_err());
    assert!(check_response(&adv, &receive(&source, &both)).is_err());
    let main = command(&source, &["rev-parse", "main"]);
    let tagged = format!("004awant {main} no-progress include-tag\n00000009done\n");
    let reply = receive(&source, tagged.as_bytes());
    assert!(check_response(&adv, &reply).is_err());
}

#[test]
fn malformed_framing_bad_checksum_and_trailing_bytes_are_refused() {
    let (_root, source) = create();
    let adv = advertise(&source);
    let (_, want) = negotiate(&adv, &["main".into()]).unwrap();
    let response = receive(&source, &want);
    let mut bad = response.clone();
    *bad.last_mut().unwrap() ^= 1;
    let mut excessive_count = response.clone();
    excessive_count[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    for reply in [
        &response[8..],
        &response[..response.len() - 1],
        &bad,
        &excessive_count,
        b"0010ERR private\n",
        &[response.as_slice(), b"0000"].concat(),
    ] {
        assert!(check_response(&adv, reply).is_err());
    }
    assert!(download(
        &["main".into()],
        || Ok(adv),
        |_, file| {
            let file = File::create_new(file).unwrap();
            file.set_len(MAX_RESPONSE + 1).unwrap();
            Ok(())
        }
    )
    .is_err());
}

fn frame(line: &str) -> Vec<u8> {
    format!("{:04x}{line}", line.len() + 4).into_bytes()
}

#[test]
fn only_exact_branch_records_in_a_complete_v0_advertisement_are_trusted() {
    let sha = "a".repeat(40);
    let wanted = ["main".into()];
    let record = |branch: &str, caps: &str| {
        [
            SERVICE,
            &frame(&format!("{sha} {branch}\0{caps}\n")),
            b"0000",
        ]
        .concat()
    };
    let good = record("refs/heads/main", "agent=fixture");
    assert_eq!(
        negotiate(&good, &wanted).unwrap().1,
        format!("0032want {sha}\n00000009done\n").as_bytes()
    );
    for corrupt in [
        b"0000".to_vec(),
        [SERVICE, b"ffff"].concat(),
        [SERVICE, b"0001"].concat(),
        [SERVICE, b"0008ERR\n0000"].concat(),
        good[4..].to_vec(),
        good[..good.len() - 1].to_vec(),
        [good.as_slice(), b"0000"].concat(),
        record("refs/heads/Main", "agent=fixture"),
        record("refs/tags/main", "agent=fixture"),
        record("refs/heads/main", "object-format=sha256"),
        record("refs/heads/main", "agent=x\0x"),
        record("refs/heads/main", "agent=x\nERR"),
        record("refs/heads/main", "object-format=sha1 object-format=sha1"),
        [
            &good[..good.len() - 4],
            &frame(&format!("{sha} refs/heads/main\n")),
            b"0000",
        ]
        .concat(),
    ] {
        let error = download(&wanted, || Ok(corrupt), |_, _| panic!("unverified POST"))
            .err()
            .unwrap();
        assert!([MISSING, ADVERTISEMENT].contains(&error));
    }
    for name in ["*", "refs/heads/main", "main:other", "--all", "../escape"] {
        assert!(download(&[name.into()], || panic!("unverified GET"), |_, _| panic!()).is_err());
    }
}
