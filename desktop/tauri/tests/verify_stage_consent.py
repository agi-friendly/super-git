"""Audit Stage Practice on freshly generated macOS fixtures only.

Run python3 -IB tests/verify_stage_consent.py with SUPER_GIT_DOGFOOD_ROOT set
to a private external directory. Build the standard and Writer Lab apps first.
Only the exact Rust test can answer Yes. Every package runs with --check.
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
import verify_paired_writer as paired
import verify_stage_recovery as recovery
import verify_writer_launch as launch
from verify_work_history import TAURI, fingerprint, practice, test_binary, writer_lab
import paired_fixture
import stage_practice


ENTRY = TAURI / "StagePractice.command"
CASE = "writer::tests::stage_consent::owner_stage_path"
PARENT = Path("stage-practice/writer-lab/organizer/v1")
LOCAL = "local-writer-stage-"
CHECK = "workspace-check-writer-stage-"


def generate(binary, run):
    env = dict(PATH="/usr/bin", HOME=str(run), TMPDIR=str(run), SG_KEEP_WRITER_TESTS="1")
    result = subprocess.run([binary, "--exact", CASE, "--nocapture", "--test-threads=1"],
                            cwd=run, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                            check=True, timeout=180)
    output = result.stdout.decode()
    totals = [line for line in output.splitlines() if line.startswith("test result:")]
    assert CASE in output and totals[-1].startswith("test result: ok. 1 passed; 0 failed; 0 ignored;")
    # Final Git state alone cannot establish that a declined replacement
    # left no attempt, or that an earlier affirmative answer was not reused.
    lines = result.stderr.decode().splitlines()
    assert [line for line in lines if line.startswith("Stage Practice:")] == [
        "Stage Practice: first decision canceled, no attempt.",
        "Stage Practice: replacement decision canceled, no attempt.",
        "Stage Practice: both reviewed installations verified, no replay.",
    ]
    marker = "Synthetic evidence: "
    evidence, = [line[len(marker):] for line in lines if line.startswith(marker)]
    sandbox, = run.glob("writer-gate-*")
    assert str(sandbox) == evidence and sandbox.resolve(strict=True) == sandbox
    base, = (sandbox / PARENT).iterdir()
    assert re.fullmatch(LOCAL + r"[a-z0-9_]{8}", base.name)
    assert practice.external_path(base) == base
    return base


def enrollment(base, opened):
    assert writer_lab.private_bytes(base / "writer-v1", 2) == b"S\n"
    for name in ("profile", "peer"):
        text = f"{(base / name).lstat().st_ino}\n".encode()
        if opened:
            text += b"opened\n"
        assert writer_lab.private_bytes(base / (name + "-v1"), len(text)) == text
    # The Stage role is bound to the two original directories and markers,
    # even though the staged data lives in the same kind of fixture as P.
    device = base.lstat().st_dev
    proof = b"writer-stage.v1\0" + os.fsencode(base) + b"\0"
    for name in (".", "home", "xdg", "profile", "peer", "repos", "repos/Atlas", "repos/Atlas/.git",
                 "repos/Garden", "repos/Garden/.git", "writer-v1", "profile-v1", "peer-v1", "pair-v1"):
        info = (base / name).lstat()
        assert info.st_uid == os.getuid() and info.st_dev == device
        if not name.endswith("-v1"):
            assert stat.S_ISDIR(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o700
        proof += f"{info.st_dev}:{info.st_ino}:{int(info.st_birthtime)}\n".encode("ascii")
    seal = base / "pair-v1"
    info = seal.lstat()
    assert stat.S_ISREG(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o400
    assert info.st_size == 32 and info.st_nlink == 1
    assert seal.read_bytes().hex() == recovery.sha(proof)


def workspace(base):
    enrollment(base, opened=True)
    members = []
    for profile in ("profile", "peer"):
        state = json.loads(recovery.private_read(base / profile / "workspace.json", 1024 * 1024))
        assert state["tabs"] == [0, 1] and state["target"] == 0 and state["viewing"] == 1
        assert state["roots"] == [] and "drafts" not in state
        members.append([row["checkout"] for row in state["members"]])
    assert members[0] == members[1] and len(members[0]) == 2
    for key in ("family", "instance", "member_id"):
        assert members[0][0][key] != members[0][1][key]
    for checkout, name in zip(members[0], writer_lab.NAMES):
        tree = base / "repos" / name
        assert checkout["main"] and checkout["scope"] is None and checkout["branch"] == "main"
        assert checkout["path"] == str(tree) and checkout["git_dir"] == str(tree / ".git")
    return members[0][0]


def reservations(base, checkout, owner, peer):
    folder = base / "shared"
    assert {p.name for p in folder.iterdir()} == {recovery.LOG, recovery.SEALS}
    rows, seals = recovery.journal(folder, 5)
    assert len({owner[0], peer[0], seals[0]}) == 3
    member = recovery.digest(["stage-pair.v1", checkout["path"], checkout["git_dir"], checkout["member_id"]])
    expected = [{"Bound": {"member": list(bytes.fromhex(member))}}]
    for offset, chain in ((1, owner), (3, peer)):
        slot = rows[offset]["Reserved"]
        for key in ("owner", "policy"):
            value = slot[key]
            assert type(value) is list and len(value) == 32 and any(value)
            assert all(type(n) is int and 0 <= n <= 255 for n in value)
        expected.extend([
            {"Reserved": {"owner": slot["owner"], "begin": list(chain[1]), "policy": slot["policy"]}},
            {"Settled": {"finish": list(chain[2])}},
        ])
    for key in ("owner", "policy"):
        assert rows[1]["Reserved"][key] != rows[3]["Reserved"][key]
    assert rows == expected
    assert (folder / recovery.LOG).read_bytes() == b'{"version":1}\n' + b"".join(
        json.dumps(row, separators=(",", ":")).encode() + b"\n" for row in expected)


def verify_native(base):
    before = fingerprint(base)
    assert all(not stat.S_ISLNK(item[0]) for item in before.values())
    checkout = workspace(base)
    owner, owner_seals = recovery.journal(base / "profile", 2)
    peer, peer_seals = recovery.journal(base / "peer", 2)
    reservations(base, checkout, owner_seals, peer_seals)
    first, second = owner[0]["begin"], peer[0]["begin"]
    assert first["head"] == second["head"] and first["id"] != second["id"]
    for intent, path in ((first, "extra.txt"), (second, "map.txt")):
        assert set(intent) == {"id", "action", "checkout", "head", "plan", "paths", "index"}
        assert intent["checkout"] == checkout and intent["action"] == "stage" and intent["paths"] == [path]
        assert str(uuid.UUID(intent["id"])) == intent["id"] and uuid.UUID(intent["id"]).version == 4
        assert re.fullmatch("[0-9a-f]{64}", intent["plan"])
    # B's backup is the last independent copy of A's installed bytes.
    # Only B's final live index still has its original inode and ctime.
    admin = base / "repos/Atlas/.git"
    folder = admin / "super-git-stage"
    middle = paired.installation(folder, second, peer[1]["finish"], admin / "index", live=True)
    original = paired.installation(folder, first, owner[1]["finish"], middle, live=False)
    claims = {f"attempt-{i['id']}.{ext}" for i in (first, second) for ext in ("json", "issued")}
    assert {p.name for p in folder.iterdir()} == claims | {original.name, middle.name}
    paired.git_oracle(base, first["head"], original, middle)
    assert fingerprint(base) == before
    return dict(attempts=2, staged=2, declined=2, recovered_without_replay=True,
                backups_checked=2, live_binding_checked=True,
                items=len(before), unchanged_sha256=recovery.digest(before))


def denials(run):
    # Never damage a positive fixture. Use a separate, valid Stage role for
    # the application guards and change one part of each enrollment in turn.
    root = Path(tempfile.mkdtemp(prefix="negative-", dir=run)) / "stage-practice"
    profile = stage_practice.prepare(root, check=True)
    base = profile.parent
    enrollment(base, opened=False)
    for name in ("profile", "peer"):
        paired.refused(base, practice.APP, "--workspace-writer", base / name,
                       b"This request is unavailable.\n")
        paired.refused(base, practice.APP, "--organizer", base / name,
                       b"Cannot open the local workspace profile.\n")
    error = b"Unverified Writer Lab profile or folder.\n"
    cases = [(stage_practice, "copied-seal"), (stage_practice, "missing-peer"),
             (stage_practice, b"P\n"), (stage_practice, b"1\n"),
             (paired_fixture, b"S\n"), (writer_lab, b"S\n")]
    for issuer, defect in cases:
        profile = issuer.prepare(root, check=True)
        base = profile.parent
        if issuer is stage_practice:
            enrollment(base, opened=False)
        elif issuer is paired_fixture:
            paired.markers(base, ())
        else:
            assert writer_lab.private_bytes(base / "writer-v1", 2) == b"1\n"
        if defect == "copied-seal":
            item = base / "pair-v1"
            saved = item.rename(base / "original")
            shutil.copy2(saved, item)
            assert not saved.samefile(item) and saved.read_bytes() == item.read_bytes()
        elif defect == "missing-peer":
            (base / "peer-v1").rename(base / "original")
        else:
            (base / "writer-v1").write_bytes(defect)
        paired.refused(base, writer_lab.APP, "--workspace-writer", profile, error)
    return 4 + len(cases)


def verify_packaged(run):
    scratch = run / "scratch"
    scratch.mkdir(mode=0o700)
    env = dict(practice.isolated(scratch), PATH="/usr/bin", SUPER_GIT_DOGFOOD_ROOT=str(run))
    assert not writer_lab.APP.samefile(practice.APP)
    for app in (writer_lab.APP, practice.APP):
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", app.parents[2]],
                       cwd=scratch, env=env, check=True, timeout=30)
    denied = denials(run)

    def invoke(*flags):
        assert flags[0] in ("--setup-only", "--check")
        return subprocess.run([ENTRY, *flags], cwd=scratch, env=env, stdin=subprocess.DEVNULL,
                              capture_output=True, timeout=180)

    root = run / "stage-practice"
    overrides = [("--folder", "Atlas"), ("--profile", "peer"), ("--peer",), ("--setup-only",)]
    for flags in overrides:
        result = invoke("--check", *flags)
        assert result.returncode == 2 and not result.stdout and not root.exists()
        assert result.stderr == b"Usage: StagePractice.command [--peer | --check | --setup-only]\n"

    # The one-click launcher must never reuse the check-mode checkout, and
    # running --check must leave the user's pending practice session intact.
    setup = invoke("--setup-only")
    current = root / "current"
    token = writer_lab.private_bytes(current, 9)
    assert re.fullmatch(rb"[a-z0-9_]{8}\n", token)
    manual = run / PARENT / (LOCAL + token[:8].decode("ascii"))
    assert setup.returncode == 0 and setup.stdout == os.fsencode(manual / "profile") + b"\n"
    enrollment(manual, opened=False)
    assert all(not list((manual / name).iterdir()) for name in ("profile", "peer"))
    assert not (manual / "shared").exists()
    heads = launch.oracle(manual, env)
    saved = launch.digest(manual), launch.digest(current)
    again = invoke("--setup-only")
    assert again.returncode == 0 and again.stdout == setup.stdout
    assert (launch.digest(manual), launch.digest(current)) == saved
    existing = set(manual.parent.iterdir())
    result = invoke("--check")
    assert result.returncode == 0
    assert json.loads(result.stdout) == dict(ok=True, unchanged=True, runs=[
        dict(ok=True, writer=True, stageTrial=label, cancelled=2, retained=True, emptyHistory=True)
        for label in ("A", "B")
    ])
    sample, = set(manual.parent.iterdir()) - existing
    assert re.fullmatch(CHECK + r"[a-z0-9_]{8}", sample.name) and practice.external_path(sample) == sample
    before = fingerprint(sample)
    checkout = workspace(sample)
    _, owner = recovery.journal(sample / "profile", 0)
    _, peer = recovery.journal(sample / "peer", 0)
    paired.shared(sample, checkout, owner, peer, cancelled=True)
    assert launch.oracle(sample, env) == heads
    for name, head in zip(writer_lab.NAMES, heads):
        assert recovery.git_oracle(sample, name) == head
    assert fingerprint(sample) == before
    assert (launch.digest(manual), launch.digest(current)) == saved
    return dict(profiles=2, cancelled=4, role_denials=denied, launcher_denials=len(overrides),
                untouched_setup=True, repository_sha256=launch.digest(sample / "repos"),
                writer_sha256=recovery.sha(writer_lab.APP.read_bytes()),
                standard_sha256=recovery.sha(practice.APP.read_bytes()))


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__ or len(sys.argv) != 1 or not os.getenv("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use macOS with an explicit private external root, no arguments and assertions enabled.")
    os.umask(0o077)
    root = practice.dogfood_root()
    writer_lab.prepare_root(root)
    run = Path(tempfile.mkdtemp(prefix="stage-consent-", dir=root))
    print("Synthetic evidence:", run, flush=True)
    binary = test_binary()
    os.environ["PATH"] = "/usr/bin"
    result = dict(test_binary_sha256=recovery.sha(binary.read_bytes()), native=verify_native(generate(binary, run)))
    result["packaged"] = verify_packaged(run)
    with (run / "stage-consent-proof.json").open("x", encoding="ascii") as stream:
        json.dump(result, stream, indent=2)
    print(json.dumps(result, sort_keys=True))
