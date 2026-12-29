"""Independently check one new synthetic cross-profile Stage recovery on macOS.

Run python3 -IB tests/verify_stage_recovery.py with SUPER_GIT_DOGFOOD_ROOT
set to a private external test directory. No existing checkout, profile or
write decision is accepted as input. Only the native test produces data.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_work_history import fingerprint, practice, test_binary, writer_lab


CASE = "writer::tests::profiles::paired_stage_recovery"
LOG = "writer-v1.jsonl"
SEALS = "writer-v1.sha256"
OWNER = "Preserved newer draft"
PEER = "Peer keeps its own draft"


def generate(binary, root):
    run = Path(tempfile.mkdtemp(prefix="stage-recovery-", dir=root))
    env = dict(PATH="/usr/bin", HOME=str(run), TMPDIR=str(run), SG_KEEP_WRITER_TESTS="1")
    result = subprocess.run([binary, "--exact", CASE, "--nocapture", "--test-threads=1"],
                            env=env, cwd=run, stdin=subprocess.DEVNULL,
                            capture_output=True, timeout=180, check=True)
    # Nested child tests can print their own totals. Require the outer
    # test to have run, not just a successful exit with zero matches.
    output = result.stdout.decode()
    totals = [line for line in output.splitlines() if line.startswith("test result:")]
    assert CASE in output and totals[-1].startswith("test result: ok. 1 passed; 0 failed; 0 ignored;")
    prefix = "Synthetic evidence: "
    evidence, = [line[len(prefix):] for line in result.stderr.decode().splitlines() if line.startswith(prefix)]
    sandbox, = run.glob("writer-gate-*")
    assert str(sandbox) == evidence and sandbox.resolve(strict=True) == sandbox
    base, = (sandbox / "writer-lab/organizer/v1").glob("local-writer-*")
    assert practice.external_path(base) == base
    return base


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(value):
    return sha(json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode())


def object_id(kind, content):
    return hashlib.sha1(f"{kind} {len(content)}\0".encode() + content).hexdigest()


def private_read(path, limit):
    size = path.lstat().st_size
    assert 0 < size <= limit
    return writer_lab.private_bytes(path, size)


def journal(folder, events):
    data = private_read(folder / LOG, 2 * 1024 * 1024)
    lines = data.splitlines(keepends=True)
    assert len(lines) == events + 1 and lines[0] == b'{"version":1}\n'
    proof = writer_lab.private_bytes(folder / SEALS, 32 * len(lines))
    seals = [proof[i:i + 32] for i in range(0, len(proof), 32)]
    # The native reader checks the header seed against the open handles.
    # Verify each subsequent seal from the exact bytes, including LF.
    assert any(seals[0])
    for previous, line, actual in zip(seals, lines[1:], seals[1:]):
        assert line.endswith(b"\n") and hashlib.sha256(previous + line).digest() == actual
    return [json.loads(line) for line in lines[1:]], seals


def workspace(base, name, message, head):
    saved = json.loads(private_read(base / name / "workspace.json", 1024 * 1024))
    assert saved["tabs"] == [0, 1] and saved["target"] == 0 and saved["viewing"] == 1
    members = [item["checkout"] for item in saved["members"]]
    assert len(members) == 2 and members[0]["member_id"] != members[1]["member_id"]
    for checkout, repo in zip(members, writer_lab.NAMES):
        tree = base / "repos" / repo
        assert checkout["path"] == str(tree) and checkout["git_dir"] == str(tree / ".git")
        assert checkout["main"] and checkout["branch"] == "main" and checkout["scope"] is None
    draft, = saved["drafts"]["records"]
    assert draft["target"] == 0 and draft["message"] == message
    assert draft["basis"] == {"branch": "main", "head": head}
    assert all(draft[k] == members[0][k] for k in ("family", "instance", "member_id"))
    return members


def shared_record(base, intent, owner_seals, peer_seals):
    shared = base / "shared"
    assert {entry.name for entry in shared.iterdir()} == {LOG, SEALS}
    records, seals = journal(shared, 3)
    assert len({owner_seals[0], peer_seals[0], seals[0]}) == 3
    checkout = intent["checkout"]
    member = digest(["stage-slot.v1", checkout["path"], checkout["git_dir"],
                     checkout["family"], checkout["instance"], checkout["member_id"]])
    reserved = records[1]["Reserved"]
    # The shared directory carries only digest arrays, never a pathname,
    # draft, email, attempt UUID, plan ID, rollback command or extra field.
    assert set(reserved) == {"owner", "begin", "policy"}
    for key in (*reserved.values(), records[0]["Bound"]["member"], records[2]["Settled"]["finish"]):
        assert type(key) is list and len(key) == 32 and any(key)
        assert all(type(n) is int and 0 <= n <= 255 for n in key)
    assert records == [
        {"Bound": {"member": list(bytes.fromhex(member))}},
        {"Reserved": {"owner": reserved["owner"], "begin": list(owner_seals[1]), "policy": reserved["policy"]}},
        {"Settled": {"finish": list(owner_seals[2])}},
    ]
    data = (shared / LOG).read_bytes()
    # Exact bytes also rule out duplicate keys hiding a second value.
    assert data == b'{"version":1}\n' + b"".join(
        json.dumps(row, separators=(",", ":")).encode() + b"\n" for row in records)
    for secret in (str(base), "Atlas", "Garden", "extra.txt", "map.txt", "guide.md", "@",
                   OWNER, PEER, intent["id"], intent["plan"], intent["head"]):
        assert secret.encode() not in data


def installation(admin, intent, finish):
    directory = admin / "super-git-stage"
    attempt = intent["id"]
    assert str(uuid.UUID(attempt)) == attempt and uuid.UUID(attempt).version == 4
    assert intent["action"] == "stage" and intent["paths"] == ["extra.txt"]
    assert re.fullmatch("[0-9a-f]{64}", intent["plan"])
    stem = f"attempt-{attempt}"
    record = json.loads(private_read(directory / (stem + ".json"), 1024 * 1024))
    backup = record["backup"]
    assert re.fullmatch(r"before-[A-Za-z0-9]{1,32}\.index", backup)
    assert {entry.name for entry in directory.iterdir()} == {stem + ".json", stem + ".issued", backup}
    original = private_read(directory / backup, 8 * 1024 * 1024)
    index = admin / "index"
    installed = index.read_bytes()
    assert original != installed and sha(original) == intent["index"]
    assert finish == {"id": attempt, "proof": {"Staged": {"index": sha(installed)}}}
    receipt = dict(plan_id=intent["plan"], paths=["extra.txt"],
                   previous_index=sha(original), staged_index=sha(installed))

    # Recreate the ordered Rust structs rather than trusting the order in
    # the completion file. A byte-identical newer index is a different attempt.
    target = intent["checkout"]
    stage_input = {k: target[k] for k in ("path", "git_dir", "family", "instance", "member_id")}
    stage_input.update(head=intent["head"], branch="main", selected=["extra.txt"])
    issued = digest(["super-git.stage-attempt.v1", attempt, intent["plan"], stage_input])
    assert writer_lab.private_bytes(directory / (stem + ".issued"), 64) == issued.encode()
    info = index.lstat()
    stamp = [info.st_dev, info.st_ino, *divmod(info.st_ctime_ns, 1_000_000_000)]
    binding = digest(["super-git.stage-complete.v1", issued, backup, receipt, stamp])
    assert record == dict(receipt=receipt, backup=backup, binding=binding)
    return directory / backup


def git_oracle(base, name, backup=None):
    tree = base / "repos" / name
    env = practice.isolated(base / "home")

    def git(*args, index=None):
        settings = env if index is None else dict(env, GIT_INDEX_FILE=str(index))
        return subprocess.check_output(
            ["/usr/bin/git", "--no-lazy-fetch", "--no-replace-objects", "-c", "core.fsmonitor=false",
             "-c", "core.untrackedCache=false", *args], cwd=tree, env=settings,
            stdin=subprocess.DEVNULL, timeout=20)

    def check_index(extra, index=None):
        # Ask Git to decode both original and installed indexes in place.
        # All modes, paths, stages, object IDs and blob bytes must agree.
        expected = {"extra.txt": extra, "guide.md": b"guide\n", "map.txt": b"staged\n"}
        entries = git("ls-files", "--stage", "-z", index=index).split(b"\0")
        assert len(entries) == 4 and entries[-1] == b""
        for row, (path, content) in zip(entries, expected.items()):
            oid = object_id("blob", content)
            assert row == f"100644 {oid} 0\t{path}".encode()
            assert git("cat-file", "blob", oid) == content

    head = git("rev-parse", "HEAD").decode().strip()
    assert git("symbolic-ref", "HEAD") == b"refs/heads/main\n"
    assert git("show-ref") == f"{head} refs/heads/main\n".encode()
    assert git("rev-list", "--count", "HEAD") == b"1\n"
    # Reconstruct the deterministic starting commit independently. A new
    # commit with just the same subject and file list is not the same HEAD.
    initial = b"".join(b"100644 " + path + b"\0" + bytes.fromhex(object_id("blob", data))
                       for path, data in [(b"extra.txt", b"old\n"), (b"map.txt", b"base\n")])
    identity = "Builder <build@example.invalid> 1700100000 +0000"
    commit = (f"tree {object_id('tree', initial)}\nauthor {identity}\ncommitter {identity}\n\n"
              f"Start {name}\n").encode()
    assert git("cat-file", "commit", "HEAD") == commit and head == object_id("commit", commit)
    assert git("ls-tree", "--name-only", "HEAD") == b"extra.txt\nmap.txt\n"
    assert git("show", "HEAD:map.txt") == b"base\n" and git("show", "HEAD:extra.txt") == b"old\n"
    assert not list((tree / ".git").rglob("*.lock"))
    if backup is not None:
        check_index(b"old\n", backup)
        check_index(b"new\n")
        assert not (tree / ".git/super-git-commits").exists()
    else:
        check_index(b"old\n")
        assert not list((tree / ".git").glob("super-git-*"))
    for path, content in (("map.txt", b"working\n"), ("guide.md", b"guide\n"),
                          ("extra.txt", b"new\n"), ("메모.txt", b"note\n")):
        assert (tree / path).read_bytes() == content
    return head


def verify(base):
    for part in ("profile", "peer", "shared", "repos", "repos/Atlas", "repos/Garden", "home"):
        writer_lab.private(base / part, base.lstat().st_dev)
    before = fingerprint(base)
    assert all(not stat.S_ISLNK(entry[0]) for entry in before.values())
    owner, owner_seals = journal(base / "profile", 2)
    peer, peer_seals = journal(base / "peer", 0)
    assert not peer and set(owner[0]) == {"begin"} and set(owner[1]) == {"finish"}
    intent, finish = owner[0]["begin"], owner[1]["finish"]
    assert set(intent) == {"id", "action", "checkout", "head", "plan", "paths", "index"}
    bindings = workspace(base, "profile", OWNER, intent["head"])
    assert workspace(base, "peer", PEER, intent["head"]) == bindings
    assert bindings[0] == intent["checkout"]
    shared_record(base, intent, owner_seals, peer_seals)
    backup = installation(base / "repos/Atlas/.git", intent, finish)
    atlas = git_oracle(base, "Atlas", backup)
    garden = git_oracle(base, "Garden")
    assert atlas == intent["head"] and atlas != garden
    assert fingerprint(base) == before
    return dict(owner_attempts=1, peer_attempts=0, settled=True, selected_files=1,
                receipt_binding=True, backup_checked=True, drafts_preserved=True,
                items=len(before), unchanged_sha256=digest(before))


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__ or len(sys.argv) != 1 or not os.getenv("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use macOS with an explicit private external root, no arguments and assertions enabled.")
    os.umask(0o077)
    root = practice.dogfood_root()
    writer_lab.prepare_root(root)
    binary = test_binary()
    base = generate(binary, root)
    result = verify(base)
    result["test_binary_sha256"] = sha(binary.read_bytes())
    with (base.parents[3] / "stage-recovery-proof.json").open("x", encoding="ascii") as stream:
        json.dump(result, stream, indent=2)
    print("Synthetic evidence:", base.parents[3])
    print(json.dumps(result, sort_keys=True))
