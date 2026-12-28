"""Check a fresh real journal, without providing a GUI write decision.

The test binary builds a new pair under a private temporary directory.
The packaged Writer Lab checks only that pair's recorded evidence.
"""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

TAURI = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TAURI), str(TAURI / "tests")]
import practice
from verify_reader import fingerprint
import writer_lab


def test_binary():
    command = ["cargo", "test", "--release", "--offline", "--locked", "--no-run",
               "--features", "workspace-write-lab", "--target-dir", "../../target/workspace-writer-build",
               "--message-format=json"]
    env = dict(os.environ, TAURI_CONFIG=(TAURI / "writer-config.json").read_text())
    output = subprocess.check_output(command, cwd=TAURI, env=env)
    binary, = [row["executable"] for row in map(json.loads, output.splitlines())
               if row.get("executable") and row["profile"]["test"] and row["target"]["name"] == "super-git-log"]
    return Path(binary)


def generate(binary, root, manual=False):
    case = "manual_sample" if manual else "generate"
    args = [binary, "--ignored", "--exact", "writer::tests::history_seed::" + case,
            "--nocapture", "--test-threads=1"]
    env = dict(PATH="/usr/bin", HOME=str(root), TMPDIR=str(root), SG_BUILD_HISTORY_SAMPLE="synthetic-only")
    output = subprocess.check_output(args, env=env, cwd=root, timeout=150).decode()
    line, = [line for line in output.splitlines() if line.startswith("History sample: ")]
    base = Path(line.removeprefix("History sample: "))
    sandbox = base.parents[3]
    assert sandbox.parent == root and sandbox.name.startswith("history-sample-")
    assert base.parent == sandbox / "writer-lab/organizer/v1" and base.resolve(strict=True) == base
    assert base.name == "local-writer" if manual else base.name.startswith("workspace-check-writer-")
    return base


def records(base):
    paths = [base / "profile" / name for name in ("writer-v1.jsonl", "writer-v1.sha256")]
    return [(path.stat().st_ino, path.stat().st_mtime_ns, path.read_bytes()) for path in paths]


def oracle(base):
    raw, seals = records(base)
    rows = [json.loads(line) for line in raw[2].splitlines()]
    assert len(rows) == 8 and rows[0] == {"version": 1} and len(seals[2]) == 8 * 32
    attempts = [record["begin"] for record in rows[1::2]]
    results = [record["finish"] for record in rows[2::2]]
    assert [item["id"] for item in attempts[:3]] == [result["id"] for result in results]
    assert len({item["id"] for item in attempts}) == 4
    assert results[-1]["proof"] == "NotApplied"
    stage, commit, stopped, pending = attempts
    assert stage["paths"] == ["extra.txt"] and commit["paths"] == ["map.txt"]
    assert stopped["paths"] == pending["paths"] == ["guide.md"]
    tree = base / "repos/Atlas"
    assert all(a["checkout"] == stage["checkout"] for a in attempts)
    assert stage["checkout"]["path"] == str(tree)
    proof = results[1]["proof"]["Committed"]
    receipt = json.loads((tree / ".git/super-git-commits" / (commit["plan"] + ".json")).read_bytes())
    assert receipt["plan_id"] == commit["plan"]
    env = practice.isolated(base / "home")

    def git(*args):
        return subprocess.check_output(["/usr/bin/git", *args], env=env, cwd=tree,
                                       stdin=subprocess.DEVNULL, timeout=20).decode().strip()

    assert receipt["commit"] == proof["commit"] == git("rev-parse", "HEAD")
    assert receipt["tree"] == proof["tree"] == git("rev-parse", "HEAD^{tree}")
    assert receipt["parent"] == commit["head"] == git("rev-parse", "HEAD^")
    assert git("diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD") == "map.txt"
    assert git("show", "HEAD:map.txt") == "staged" and (tree / "map.txt").read_bytes() == b"working\n"
    assert git("show", "HEAD:extra.txt") == "old" and git("show", ":extra.txt") == "new"
    assert git("show", ":guide.md") == "guide" and git("rev-list", "--count", "HEAD") == "2"
    assert git("show", "-s", "--format=%B", "HEAD") == "Record selected version\n\n별도 검증"
    return proof


def verify(base, app):
    # The ordinary GUI check registers its two generated checkouts and
    # prepares a draft. It must never mutate either Git or the sealed records.
    profile = base / "profile"
    assert not (profile / "workspace.json").exists()
    before = fingerprint(base / "repos")
    prior = records(base)
    proof = oracle(base)
    assert app == writer_lab.APP
    with tempfile.TemporaryDirectory(dir=base, prefix="run-") as scratch:
        report = writer_lab.launch(profile, scratch, True)
    assert before == fingerprint(base / "repos") and prior == records(base)
    assert oracle(base) == proof
    assert report["ok"] and report["secondary"] is None
    assert all(report["primary"][key] is True for key in (
        "history", "committed", "pending", "notApplied", "superseded", "retained", "cancelledRead"))
    saved = json.loads((profile / "workspace.json").read_bytes())
    assert [saved["target"], saved["viewing"], saved["tabs"]] == [0, 1, [0, 1]]
    draft, = saved["drafts"]["records"]
    assert draft["message"] == "Review map changes\n\n경로 확인"
    evidence = dict(binary=hashlib.sha256(app.read_bytes()).hexdigest(), gitItems=len(before),
                    receipt=proof, journalAndSealsUnchanged=True, report=report)
    (base / "history-proof.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print(json.dumps(evidence))


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__ or len(sys.argv) != 1 or not os.getenv("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use macOS with an explicit external root, no arguments and assertions enabled.")
    os.umask(0o077)
    folder = practice.dogfood_root()
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    target = generate(test_binary(), folder)
    print("Private history check", target, flush=True)
    verify(target, writer_lab.APP)
