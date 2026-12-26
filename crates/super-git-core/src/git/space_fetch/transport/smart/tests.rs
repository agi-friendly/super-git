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

fn full(
    branches: &[String],
    advertise: impl FnOnce() -> Check<Vec<u8>>,
    receive: impl FnOnce(&[u8], &Path) -> Check<()>,
) -> Check<Download> {
    let (downloaded, stats) = download(
        branches,
        Path::new("/"),
        None,
        None,
        || Ok(()),
        advertise,
        receive,
    )?;
    assert_eq!(stats.mode, "full");
    assert_eq!(stats.haves, 0);
    assert_eq!(stats.response_bytes, stats.pack_bytes + 8);
    assert!(stats.objects > 0);
    Ok(downloaded.unwrap())
}

fn full_request(advert: &[u8], branches: &[String]) -> Check<(Vec<String>, Vec<u8>)> {
    let (tips, progress) = negotiate(advert, branches)?;
    let bytes = request(&tips, progress, None, &[])?;
    Ok((tips, bytes))
}

fn check_response(advert: &[u8], reply: &[u8]) -> Check<Download> {
    full(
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
    let fetched = full(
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
    let (_, unrelated) = full_request(&adv, &["other".into()]).unwrap();
    let (_, both) = full_request(&adv, &["main".into(), "other".into()]).unwrap();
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
    let (_, want) = full_request(&adv, &["main".into()]).unwrap();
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
    assert!(full(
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
        full_request(&good, &wanted).unwrap().1,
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
        let error = full(&wanted, || Ok(corrupt), |_, _| panic!("unverified POST"))
            .err()
            .unwrap();
        assert!([MISSING, ADVERTISEMENT].contains(&error));
    }
    for name in ["*", "refs/heads/main", "main:other", "--all", "../escape"] {
        assert!(full(&[name.into()], || panic!("unverified GET"), |_, _| panic!()).is_err());
    }
}

fn seed_client(
    root: &Path,
    source: &Path,
    branches: &[String],
) -> (std::path::PathBuf, Vec<String>) {
    let client = root.join("client.git");
    bare(&client, "main").unwrap();
    let initial = full(
        branches,
        || Ok(advertise(source)),
        |request, file| fs::write(file, receive(source, request)).map_err(|_| TEMP),
    )
    .unwrap();
    initial.import(&client).unwrap();
    for (name, id) in branches.iter().zip(&initial.tips) {
        command(
            &client,
            &["update-ref", &format!("refs/remotes/origin/{name}"), id],
        );
    }
    (client, initial.tips.clone())
}

fn advance(source: &Path, name: &str) -> String {
    let prior = command(source, &["rev-parse", name]);
    let tip = command(
        source,
        &[
            "commit-tree",
            &format!("{prior}^{{tree}}"),
            "-p",
            &prior,
            "-m",
            "Next",
        ],
    );
    command(source, &["update-ref", &format!("refs/heads/{name}"), &tip]);
    tip
}

fn incremental(
    source: &Path,
    client: &Path,
    names: &[String],
    bases: &[String],
    exchange: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Check<(Option<Download>, Transfer)> {
    download(
        names,
        client,
        Some(bases),
        Some(bases),
        || Ok(()),
        || Ok(advertise(source)),
        |request, file| fs::write(file, exchange(request)).map_err(|_| TEMP),
    )
}

fn raw_pack(response: &[u8]) -> &[u8] {
    &response[response.windows(4).position(|w| w == b"PACK").unwrap()..]
}

#[test]
fn real_incremental_fetch_excludes_unchanged_wants_duplicate_haves_and_private_work() {
    let (root, source) = create();
    let branches = ["main".into(), "feature/walk".into(), "alias".into()];
    let (client, bases) = seed_client(root.path(), &source, &branches);
    assert_eq!(bases[0], bases[2]);
    let private = command(
        &client,
        &[
            "commit-tree",
            &format!("{}^{{tree}}", bases[0]),
            "-p",
            &bases[0],
            "-m",
            "Private local work",
        ],
    );
    command(&client, &["update-ref", "refs/heads/main", &private]);
    let tip = advance(&source, "main");
    let mut size = 0;
    let (result, stats) = incremental(&source, &client, &branches, &bases, |body| {
        let expected = format!(
            "003ewant {tip} no-progress\n00000032have {}\n0032have {}\n0009done\n",
            bases[0], bases[1]
        );
        assert_eq!(body, expected.as_bytes());
        let reply = receive(&source, body);
        size = reply.len() as u64;
        reply
    })
    .unwrap();
    let result = result.unwrap();
    assert_eq!(stats.mode, "incremental");
    assert_eq!(stats.haves, 2);
    assert_eq!(stats.advertisement_bytes, advertise(&source).len() as u64);
    assert_eq!(stats.response_bytes, size);
    assert_eq!(stats.objects, 1);
    assert_eq!(
        result.tips,
        [tip.clone(), bases[1].clone(), bases[2].clone()]
    );
    assert_eq!(
        command(result.repository(), &["rev-list", "--count", &tip]),
        "3"
    );
    assert!(!git(result.repository())
        .args(["cat-file", "-e", &private])
        .status()
        .unwrap()
        .success());
    let path = result.repository().join("objects/info/alternates");
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "../../baseline.git/objects\n"
    );
    let pack = result.repository().join("objects/pack");
    assert_eq!(super::super::pack_files(&pack).unwrap().len(), 2);
    result.import(&client).unwrap();
    drop(result);
    assert!(!client.join("objects/info/alternates").exists());
    assert_eq!(command(&client, &["rev-list", "--count", &tip]), "3");
    assert_eq!(command(&client, &["rev-parse", "HEAD"]), private);
    assert_eq!(
        command(&client, &["rev-parse", "refs/remotes/origin/main"]),
        bases[0]
    );
}

#[test]
fn unchanged_is_get_only_but_still_requires_live_baseline_and_revalidation() {
    let (root, source) = create();
    let names = ["main".into()];
    let (client, bases) = seed_client(root.path(), &source, &names);
    let mut checked = false;
    let (downloaded, stats) = download(
        &names,
        &client,
        Some(&bases),
        Some(&bases),
        || {
            checked = true;
            Ok(())
        },
        || Ok(advertise(&source)),
        |_, _| panic!("Unexpected POST"),
    )
    .unwrap();
    assert!(checked && downloaded.is_none());
    assert_eq!(stats.mode, "unchanged");
    assert_eq!(stats.advertisement_bytes, advertise(&source).len() as u64);
    assert_eq!(
        (
            stats.haves,
            stats.objects,
            stats.response_bytes,
            stats.pack_bytes
        ),
        (0, 0, 0, 0)
    );
    let (bootstrap, first) = download(
        &names,
        &client,
        None,
        Some(&bases),
        || Ok(()),
        || Ok(advertise(&source)),
        |_, _| panic!("A matching clone should need only the advertisement"),
    )
    .unwrap();
    assert!(bootstrap.is_none() && first.mode == "unchanged" && first.haves == 0);
    super::super::verify_local(&client, &bases).unwrap();
    assert!(download(
        &names,
        &client,
        Some(&bases),
        Some(&bases),
        || Err("stale"),
        || Ok(advertise(&source)),
        |_, _| panic!("Unconfirmed POST")
    )
    .is_err());
    fs::rename(client.join("objects/pack"), root.path().join("detached")).unwrap();
    fs::create_dir(client.join("objects/pack")).unwrap();
    assert!(super::super::verify_local(&client, &bases).is_err());
    assert!(incremental(&source, &client, &names, &bases, |_| panic!(
        "Unexpected fallback"
    ))
    .is_err());
}

#[test]
fn only_distinct_approved_acks_are_accepted_before_a_complete_pack() {
    let (root, source) = create();
    let names = ["main".into(), "feature/walk".into()];
    let (client, bases) = seed_client(root.path(), &source, &names);
    let main = advance(&source, "main");
    let feature = advance(&source, "feature/walk");
    let ads = advertise(&source);
    let (tips, progress) = negotiate(&ads, &names).unwrap();
    assert_eq!(tips, [main, feature]);
    let want = request(&tips, progress, Some(&bases), &bases).unwrap();
    let reply = receive(&source, &want);
    let raw = raw_pack(&reply);
    let first = frame(&format!("ACK {}\n", bases[0]));
    let second = frame(&format!("ACK {}\n", bases[1]));
    let unknown = frame(&format!("ACK {}\n", "e".repeat(40)));
    for response in [
        reply.clone(),
        [first.as_slice(), raw].concat(),
        [second.as_slice(), &first, raw].concat(),
    ] {
        let (downloaded, stats) =
            incremental(&source, &client, &names, &bases, |_| response.clone()).unwrap();
        assert_eq!(downloaded.unwrap().tips, tips);
        assert_eq!(stats.objects, 2);
        assert_eq!(stats.response_bytes, response.len() as u64);
        assert_eq!(stats.pack_bytes, raw.len() as u64);
    }
    let (_, full_want) = full_request(&ads, &names).unwrap();
    let full_reply = receive(&source, &full_want);
    let extra_tips = [
        tips[0].clone(),
        tips[1].clone(),
        command(&source, &["rev-parse", "other"]),
    ];
    let extra = receive(&source, &request(&extra_tips, true, None, &bases).unwrap());
    for invalid in [
        [NAK, raw].concat(),
        [unknown.as_slice(), raw].concat(),
        [first.as_slice(), &unknown, raw].concat(),
        [first.as_slice(), &first, raw].concat(),
        [first.as_slice(), &second, &first, raw].concat(),
        [first.as_slice(), b"0008side", raw].concat(),
        [first.as_slice(), raw, b"0000"].concat(),
        [first.as_slice(), raw_pack(&full_reply)].concat(),
        [frame(&format!("ACK {} common\n", bases[0])).as_slice(), raw].concat(),
        extra,
    ] {
        assert!(incremental(&source, &client, &names, &bases, |_| invalid).is_err());
    }
}

#[test]
fn validated_empty_pack_allows_a_known_fast_forward_but_not_a_rewind() {
    let (root, source) = create();
    let names = ["main".into(), "alias".into()];
    let (client, mut bases) = seed_client(root.path(), &source, &names);
    let ancestor = command(&source, &["rev-parse", "main^"]);
    bases[1] = ancestor.clone();
    let files = super::super::pack_files(&client.join("objects/pack")).unwrap();
    let (result, stats) = incremental(&source, &client, &names, &bases, |body| {
        receive(&source, body)
    })
    .unwrap();
    assert_eq!((stats.objects, stats.pack_bytes), (0, 32));
    let result = result.unwrap();
    result.import(&client).unwrap();
    assert_eq!(
        super::super::pack_files(&client.join("objects/pack")).unwrap(),
        files
    );
    let previous = result.tips.clone();
    command(&source, &["update-ref", "refs/heads/alias", &ancestor]);
    assert!(
        incremental(&source, &client, &names, &previous, |body| receive(
            &source, body
        ))
        .is_err()
    );
}

#[test]
fn a_reused_tree_does_not_authorize_substituting_an_old_commit_in_the_pack() {
    let (root, source) = create();
    let initial = command(&source, &["rev-parse", "main"]);
    let blob = command(&source, &["hash-object", "-w", "/dev/null"]);
    let tree = run(
        &source,
        &["mktree"],
        format!("100644 blob {blob}\tguide\n").as_bytes(),
    );
    let tree = std::str::from_utf8(&tree).unwrap().trim();
    let base = command(
        &source,
        &["commit-tree", tree, "-p", &initial, "-m", "Add guide"],
    );
    command(&source, &["update-ref", "refs/heads/main", &base]);
    let names = ["main".into()];
    let (client, bases) = seed_client(root.path(), &source, &names);
    let reverted = command(
        &source,
        &[
            "commit-tree",
            &format!("{initial}^{{tree}}"),
            "-p",
            &base,
            "-m",
            "Revert",
        ],
    );
    command(&source, &["update-ref", "refs/heads/main", &reverted]);
    incremental(&source, &client, &names, &bases, |body| {
        receive(&source, body)
    })
    .unwrap();

    // Two reachable IDs, but the second one is outside this delta.
    let mut forged = frame(&format!("ACK {base}\n"));
    forged.extend(run(
        &source,
        &["pack-objects", "--stdout", "--quiet"],
        format!("{reverted}\n{initial}\n").as_bytes(),
    ));
    assert!(incremental(&source, &client, &names, &bases, |_| forged).is_err());
}
