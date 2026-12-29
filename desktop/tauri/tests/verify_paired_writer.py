"""Audit one fresh native Stage pair and two cancellation-only Writer Lab launches.

Run python3 -IB tests/verify_paired_writer.py on macOS with a private external
SUPER_GIT_DOGFOOD_ROOT and the standard and Writer Lab packages already built.
Only the fixed native test can approve an operation in its own generated pair.
Before either hidden launch, expect eight role/profile denials and four
enrollment denials on disposable pairs, all in --check mode.
"""

import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
import verify_stage_recovery as recovery
import verify_writer_launch as launch
from verify_work_history import fingerprint, practice, test_binary, writer_lab
import paired_fixture


CASE = "writer::tests::paired::paired_approval_path"
MESSAGE = "Record selected version\n\n별도 검증"
CHECK_MESSAGE = "Review map changes\n\n경로 확인"


def generate(binary, run):
    env = dict(PATH="/usr/bin", HOME=str(run), TMPDIR=str(run), SG_KEEP_WRITER_TESTS="1")
    result = subprocess.run([binary, "--exact", CASE, "--nocapture", "--test-threads=1"],
                            cwd=run, env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, check=True, timeout=180)
    output = result.stdout.decode()
    totals = [line for line in output.splitlines() if line.startswith("test result:")]
    assert CASE in output and totals[-1].startswith("test result: ok. 1 passed; 0 failed; 0 ignored;")
    # A terminal receipt alone cannot distinguish recovery from uninterrupted
    # success. Require the native checks on each side of the process restart.
    diagnostics = result.stderr.decode().splitlines()
    assert [line for line in diagnostics if line.startswith("Paired approval:")] == [
        "Paired approval: stale epoch refused after non-dispatch.",
        "Paired approval: owner interrupted after Git, peer blocked.",
        "Paired approval: recovered without replay, peer staged map.txt.",
    ]
    marker = "Synthetic evidence: "
    evidence, = [line[len(marker):] for line in diagnostics if line.startswith(marker)]
    sandbox, = run.glob("writer-gate-*")
    assert str(sandbox) == evidence and sandbox.resolve(strict=True) == sandbox
    base, = (sandbox / "writer-lab/organizer/v1").glob("local-writer-*")
    assert base.name.startswith("local-writer-paired-") and practice.external_path(base) == base
    return base


def markers(base, opened):
    # Bootstrapping one side must never consume or replace the other side's
    # first-launch proof, even when both profiles point at the same tree.
    assert writer_lab.private_bytes(base / "writer-v1", 2) == b"P\n"
    for name in ("profile", "peer"):
        content = f"{(base / name).lstat().st_ino}\n".encode()
        if name in opened:
            content += b"opened\n"
        assert writer_lab.private_bytes(base / (name + "-v1"), len(content)) == content
    pair = base / "pair-v1"
    info = pair.lstat()
    assert stat.S_ISREG(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o400
    assert info.st_size == 32 and info.st_nlink == 1 and info.st_uid == os.getuid()
    enrolled = b"writer-pair.v1\0" + os.fsencode(base) + b"\0"
    for item in (".", "home", "xdg", "profile", "peer", "repos", "repos/Atlas", "repos/Atlas/.git",
                 "repos/Garden", "repos/Garden/.git", "writer-v1", "profile-v1", "peer-v1", "pair-v1"):
        stamp = (base / item).lstat()
        enrolled += f"{stamp.st_dev}:{stamp.st_ino}:{int(stamp.st_birthtime)}\n".encode("ascii")
    data = pair.read_bytes()
    assert data.hex() == recovery.sha(enrolled)
    return info.st_ino, info.st_mtime_ns, data


def shared(base, checkout, owner, peer, *, cancelled=False):
    folder = base / "shared"
    assert {p.name for p in folder.iterdir()} == {recovery.LOG, recovery.SEALS}
    rows, seals = recovery.journal(folder, 1 if cancelled else 7)
    assert len({owner[0], peer[0], seals[0]}) == 3
    member = recovery.digest(["stage-pair.v1", checkout["path"], checkout["git_dir"], checkout["member_id"]])
    expected = [{"Bound": {"member": list(bytes.fromhex(member))}}]
    if not cancelled:
        # Match every reservation to the specific profile's local Begin
        # and Finish. Two attempts at the same file must not share a seal.
        for pos, chain, offset, end in [(1, owner, 1, "Released"), (3, owner, 3, "Settled"),
                                        (5, peer, 1, "Settled")]:
            slot = rows[pos]["Reserved"]
            expected.extend([
                {"Reserved": {"owner": slot["owner"], "begin": list(chain[offset]), "policy": slot["policy"]}},
                {end: {"finish": list(chain[offset + 1])}},
            ])
        assert rows[1]["Reserved"]["owner"] == rows[3]["Reserved"]["owner"] != rows[5]["Reserved"]["owner"]
    # The exact on-disk grammar permits only digest bytes, excluding extra
    # fields, duplicate keys and plaintext profile, path or draft details.
    for row in expected:
        for value in next(iter(row.values())).values():
            assert type(value) is list and len(value) == 32 and any(value)
            assert all(type(n) is int and 0 <= n <= 255 for n in value)
    assert rows == expected
    assert (folder / recovery.LOG).read_bytes() == b'{"version":1}\n' + b"".join(
        json.dumps(row, separators=(",", ":")).encode() + b"\n" for row in expected)


def installation(folder, intent, finish, installed, *, live):
    stem = "attempt-" + intent["id"]
    record = json.loads(recovery.private_read(folder / (stem + ".json"), 1024 * 1024))
    backup = record["backup"]
    assert re.fullmatch(r"before-[A-Za-z0-9]{1,32}\.index", backup)
    original = recovery.private_read(folder / backup, 8 * 1024 * 1024)
    after = installed.read_bytes()
    assert original != after and recovery.sha(original) == intent["index"]
    assert finish == {"id": intent["id"], "proof": {"Staged": {"index": recovery.sha(after)}}}
    receipt = dict(plan_id=intent["plan"], paths=intent["paths"],
                   previous_index=intent["index"], staged_index=recovery.sha(after))
    target = intent["checkout"]
    request = {k: target[k] for k in ("path", "git_dir", "family", "instance", "member_id")}
    request.update(head=intent["head"], branch="main", selected=intent["paths"])
    issued = recovery.digest(["super-git.stage-attempt.v1", intent["id"], intent["plan"], request])
    assert writer_lab.private_bytes(folder / (stem + ".issued"), 64) == issued.encode()
    # The peer backup preserves the first installed bytes, but not the
    # original inode. Only the final live index still has a provable stamp.
    binding = record["binding"]
    assert re.fullmatch("[0-9a-f]{64}", binding)
    if live:
        info = installed.lstat()
        stamp = [info.st_dev, info.st_ino, *divmod(info.st_ctime_ns, 1_000_000_000)]
        assert binding == recovery.digest(["super-git.stage-complete.v1", issued, backup, receipt, stamp])
    assert record == dict(receipt=receipt, backup=backup, binding=binding)
    return folder / backup


def git_oracle(base, head, original, intermediate):
    tree = base / "repos/Atlas"
    env = practice.isolated(base / "home")

    def git(*args, index=None):
        settings = env if index is None else dict(env, GIT_INDEX_FILE=str(index))
        return subprocess.check_output(
            ["/usr/bin/git", "--no-lazy-fetch", "--no-replace-objects", "-c", "core.fsmonitor=false",
             "-c", "core.untrackedCache=false", *args], cwd=tree, env=settings,
            stdin=subprocess.DEVNULL, timeout=20)

    garden = recovery.git_oracle(base, "Garden")
    assert garden != head and git("symbolic-ref", "HEAD") == b"refs/heads/main\n"
    assert git("show-ref") == f"{head} refs/heads/main\n".encode()
    assert git("rev-list", "--count", "HEAD") == b"1\n" and git("remote") == b""
    initial = b"".join(b"100644 " + path + b"\0" + bytes.fromhex(recovery.object_id("blob", data))
                       for path, data in [(b"extra.txt", b"old\n"), (b"map.txt", b"base\n")])
    identity = "Builder <build@example.invalid> 1700100000 +0000"
    commit = (f"tree {recovery.object_id('tree', initial)}\nauthor {identity}\ncommitter {identity}\n\n"
              "Start Atlas\n").encode()
    assert git("cat-file", "commit", "HEAD") == commit and head == recovery.object_id("commit", commit)
    assert git("cat-file", "tree", "HEAD^{tree}") == initial
    assert git("show", "HEAD:map.txt") == b"base\n" and git("show", "HEAD:extra.txt") == b"old\n"
    for index, extra, map_text in [(original, b"old\n", b"staged\n"),
                                    (intermediate, b"new\n", b"staged\n"),
                                    (None, b"new\n", b"working\n")]:
        expected = b""
        for path, content in (("extra.txt", extra), ("guide.md", b"guide\n"), ("map.txt", map_text)):
            oid = recovery.object_id("blob", content)
            expected += f"100644 {oid} 0\t{path}\0".encode()
            assert git("cat-file", "blob", oid) == content
        assert git("ls-files", "--stage", "-z", index=index) == expected
    for path, content in (("map.txt", b"working\n"), ("guide.md", b"guide\n"),
                          ("extra.txt", b"new\n"), ("메모.txt", b"note\n")):
        assert (tree / path).read_bytes() == content
    assert not list((tree / ".git").rglob("*.lock"))
    assert not (tree / ".git/super-git-commits").exists()


def verify_native(base):
    for part in ("profile", "peer", "shared", "repos", "repos/Atlas", "repos/Garden", "home"):
        writer_lab.private(base / part, base.lstat().st_dev)
    before = fingerprint(base)
    assert all(not stat.S_ISLNK(item[0]) for item in before.values())
    markers(base, ("profile", "peer"))
    owner, owner_seals = recovery.journal(base / "profile", 4)
    peer, peer_seals = recovery.journal(base / "peer", 2)
    records = owner + peer
    intents = [r["begin"] for r in records[::2]]
    finishes = [r["finish"] for r in records[1::2]]
    head = intents[0]["head"]
    members = recovery.workspace(base, "profile", MESSAGE, head)
    assert recovery.workspace(base, "peer", MESSAGE, head) == members
    for intent, path in zip(intents, ("extra.txt", "extra.txt", "map.txt")):
        assert set(intent) == {"id", "action", "checkout", "head", "plan", "paths", "index"}
        assert intent["checkout"] == members[0] and intent["head"] == head
        assert intent["action"] == "stage" and intent["paths"] == [path]
        assert str(uuid.UUID(intent["id"])) == intent["id"] and uuid.UUID(intent["id"]).version == 4
        assert re.fullmatch("[0-9a-f]{64}", intent["plan"])
    assert len({i["id"] for i in intents}) == 3
    assert finishes[0] == {"id": intents[0]["id"], "proof": "NotApplied"}
    assert intents[0]["index"] == intents[1]["index"]
    shared(base, members[0], owner_seals, peer_seals)
    admin = base / "repos/Atlas/.git"
    folder = admin / "super-git-stage"
    intermediate = installation(folder, intents[2], finishes[2], admin / "index", live=True)
    original = installation(folder, intents[1], finishes[1], intermediate, live=False)
    expected = {f"attempt-{intent['id']}.{ext}" for intent in intents[1:] for ext in ("json", "issued")}
    assert {p.name for p in folder.iterdir()} == expected | {original.name, intermediate.name}
    git_oracle(base, head, original, intermediate)
    assert fingerprint(base) == before
    return dict(attempts=3, not_applied=1, staged=2, recovered_without_replay=True,
                peer_blocked_while_pending=True, backups_checked=2, issued_checked=2,
                live_binding_checked=True, items=len(before), unchanged_sha256=recovery.digest(before))


def refused(base, app, mode, path, expected):
    with tempfile.TemporaryDirectory(dir=base, prefix="run-") as scratch:
        env = writer_lab.environment(base / "profile", scratch, True)
        before = launch.digest(base)
        result = subprocess.run([app, "--check", mode, path], cwd=scratch, env=env,
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
        assert result.returncode == 1 and not result.stdout and result.stderr == expected
        assert launch.digest(base) == before


def denials(run):
    # Keep the native receipts and the positive app profiles out of every
    # refusal. The local-mode example is only ever offered to --check.
    root = Path(tempfile.mkdtemp(prefix="denials-", dir=run))
    profile = paired_fixture.prepare(root, check=True)
    base = profile.parent
    peer = base / "peer"
    local = paired_fixture.prepare(root, check=False)
    markers(base, ())
    markers(local.parent, ())
    wrong_role = b"This request is unavailable.\n"
    wrong_workspace = b"Cannot open the local workspace profile.\n"
    wrong_pair = b"Unverified Writer Lab profile or folder.\n"
    cases = [
        (practice.APP, "--workspace-writer", profile, wrong_role),
        (practice.APP, "--workspace-writer", peer, wrong_role),
        (practice.APP, "--organizer", profile, wrong_workspace),
        (practice.APP, "--organizer", peer, wrong_workspace),
        (writer_lab.APP, "--organizer", profile, wrong_role),
        (writer_lab.APP, "--manager-practice", peer, wrong_role),
        (writer_lab.APP, "--workspace-writer", base / "shared", wrong_pair),
        (writer_lab.APP, "--workspace-writer", local, wrong_pair),
    ]
    prior = launch.digest(local.parent)
    for app, mode, path, error in cases:
        refused(base, app, mode, path, error)
        assert launch.digest(local.parent) == prior

    # Each fresh case changes just one prerequisite of the primary profile.
    # Keeping the original also prevents the filesystem from recycling its
    # inode and lets the no-follow case point at the exact original peer.
    defects = ("copied-seal", "missing-peer-marker", "copied-peer", "linked-peer")
    for defect in defects:
        profile = paired_fixture.prepare(root, check=True)
        base = profile.parent
        markers(base, ())
        name = {"copied-seal": "pair-v1", "missing-peer-marker": "peer-v1"}.get(defect, "peer")
        item = base / name
        original = item.rename(base / "original")
        if defect == "copied-seal":
            shutil.copy2(original, item)
            assert item.read_bytes() == original.read_bytes() and not item.samefile(original)
        elif defect == "copied-peer":
            shutil.copytree(original, item)
            assert not item.samefile(original)
        elif defect == "linked-peer":
            item.symlink_to(original.name, target_is_directory=True)
            assert item.is_symlink() and os.readlink(item) == original.name
        else:
            assert defect == "missing-peer-marker" and not item.exists()
        refused(base, writer_lab.APP, "--workspace-writer", profile, wrong_pair)
    return len(cases) + len(defects)


def verify_packaged(run):
    assert not writer_lab.APP.samefile(practice.APP)
    env = practice.isolated(run)
    for app in (writer_lab.APP, practice.APP):
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", app.parents[2]],
                       cwd=run, env=env, check=True, timeout=30)
    denied = denials(run)
    profile = paired_fixture.prepare(run, check=True)
    base = profile.parent
    assert profile.name == "profile" and base.parent == run / "writer-lab/organizer/v1"
    assert practice.external_path(base) == base and base.name.startswith("workspace-check-writer-paired-")
    enrollment = markers(base, ())
    assert not (base / "shared").exists()
    heads = launch.oracle(base, env)
    repos = launch.digest(base / "repos")
    reports = []
    opened = []
    for name in ("profile", "peer"):
        other = base / ("peer" if name == "profile" else "profile")
        prior = launch.digest(other)
        with tempfile.TemporaryDirectory(dir=base, prefix="run-") as scratch:
            report = writer_lab.launch(base / name, scratch, True)
        assert report["ok"] is True and report["secondary"] is None
        primary = report["primary"]
        assert all(primary[k] is True for k in ("ok", "writer", "stage", "commit", "retained", "emptyHistory"))
        assert primary["cancelled"] == 2
        assert launch.digest(other) == prior and launch.digest(base / "repos") == repos
        assert launch.oracle(base, env) == heads
        opened.append(name)
        assert markers(base, opened) == enrollment
        recovery.journal(base / name, 0)
        if name == "profile":
            recovery.journal(base / "shared", 1)
            shared_before_peer = launch.digest(base / "shared")
        else:
            assert launch.digest(base / "shared") == shared_before_peer
        reports.append(report)
    launch.saved_state(base, heads)
    members = recovery.workspace(base, "profile", CHECK_MESSAGE, heads[0])
    assert recovery.workspace(base, "peer", CHECK_MESSAGE, heads[0]) == members
    _, owner = recovery.journal(profile, 0)
    _, peer = recovery.journal(base / "peer", 0)
    shared(base, members[0], owner, peer, cancelled=True)
    return dict(reports=reports, cancellations=4, denied=denied, repository_sha256=repos,
                writer_sha256=recovery.sha(writer_lab.APP.read_bytes()),
                standard_sha256=recovery.sha(practice.APP.read_bytes()))


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__ or len(sys.argv) != 1 or not os.getenv("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use macOS with an explicit private external root, no arguments and assertions enabled.")
    os.umask(0o077)
    root = practice.dogfood_root()
    writer_lab.prepare_root(root)
    run = Path(tempfile.mkdtemp(prefix="paired-writer-", dir=root))
    print("Synthetic evidence:", run, flush=True)
    binary = test_binary()
    os.environ["PATH"] = "/usr/bin"
    base = generate(binary, run)
    result = dict(test_binary_sha256=recovery.sha(binary.read_bytes()), native=verify_native(base))
    result["packaged"] = verify_packaged(run)
    with (run / "paired-writer-proof.json").open("x", encoding="ascii") as stream:
        json.dump(result, stream, indent=2)
    print(json.dumps(result, sort_keys=True))
