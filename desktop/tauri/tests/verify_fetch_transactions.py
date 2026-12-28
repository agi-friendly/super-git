"""Check native Fetch Practice decisions against disposable Git and HTTPS oracles.

Run with python3 -I -B and an explicit SUPER_GIT_DOGFOOD_ROOT on macOS.
The ignored Rust test supplies synthetic decisions. This is not a test of a
physical confirmation dialog and cannot approve a request in a packaged app.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import selectors
import subprocess
import sys
import tempfile
import time

TAURI = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TAURI), str(TAURI.parent / "tests")]
import fetch_practice
import practice
from fixture import git
from verify_fetch import ATLAS, BEACON, COMET, PAIR, check_updates, expected, snapshot
from verify_https import check_files, check_secrets, credential_markers


CASES = {
    "local": (ATLAS, ["updated"]),
    "missing": (BEACON, ["failed"]),
    "https": (ATLAS, ["updated"]),
    "denied": (ATLAS, ["failed"]),
    "redirect": (BEACON, ["failed"]),
    "anonymous": (COMET, ["updated", "unchanged"]),
}
LOGIN = re.compile(rb"^(?:test fetch::tests::approved_example \.\.\. )?SG_FETCH_LOGIN\n", re.MULTILINE)


def native_tests():
    command = ["cargo", "test", "--no-run", "--release", "--locked", "--offline",
               "--features", "fetch-practice", "--target-dir", "../../target/fetch-practice-build",
               "--message-format=json"]
    env = dict(os.environ, TAURI_CONFIG=(TAURI / "fetch-config.json").read_text())
    output = subprocess.check_output(command, env=env, cwd=TAURI)
    binary, = [row["executable"] for row in map(json.loads, output.splitlines())
               if row.get("executable") and row["profile"]["test"] and row["target"]["name"] == "super-git-log"]
    return Path(binary)


def exercise(binary, case, profile, server, markers):
    command = [str(binary), "--exact", "fetch::tests::approved_example", "--ignored",
               "--nocapture", "--test-threads=1"]
    env = dict(fetch_practice.environment(profile, server), SG_FETCH_CASE=case)
    check_secrets(markers, json.dumps([command, env]).encode())
    login = case in ("https", "denied")
    sent = False
    output, diagnostics = bytearray(), bytearray()
    deadline = time.monotonic() + 120
    # Keep even Rust failure output private. No login exists on stdin while
    # the test is declining, cancelling or rejecting an outdated review.
    with subprocess.Popen(command, cwd=profile.parent / "scratch", env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(child.stdout, selectors.EVENT_READ, output)
                selector.register(child.stderr, selectors.EVENT_READ, diagnostics)
                while selector.get_map():
                    ready = selector.select(max(0, deadline - time.monotonic()))
                    if not ready:
                        raise TimeoutError("Native Fetch Practice test did not finish")
                    for key, _ in ready:
                        data = os.read(key.fd, 65536)
                        if not data:
                            selector.unregister(key.fd)
                            continue
                        key.data.extend(data)
                        assert len(key.data) <= 128 * 1024, case
                    if not sent and LOGIN.search(output):
                        assert login and not server.events, case
                        reply = dict(username=server.username, token=server.token)
                        child.stdin.write(json.dumps(reply).encode("ascii") + b"\n")
                        child.stdin.close()
                        sent = True
            child.wait(timeout=max(0, deadline - time.monotonic()))
        except BaseException:
            child.kill()
            raise
        finally:
            check_secrets(markers, output)
            check_secrets(markers, diagnostics)
            check_files(markers, profile.parent)
    assert child.returncode == 0 and b"test result: ok. 1 passed;" in output, case
    assert sent == login and output.count(b"SG_FETCH_LOGIN") == int(login), case
    repo, states = CASES[case]
    starts = re.findall(rb"SG_FETCH_START ([^\n]+)\n", output)
    assert starts == [repo.encode()] * len(states), case
    for stream in (output, diagnostics):
        assert all(value not in stream for value in (os.fsencode(profile.parent), b"https://", b"fatal:")), case
    report, = re.findall(rb"SG_FETCH_REPORT ([^\n]+)\n", output)
    receipts = json.loads(report)
    assert [row["state"] for row in receipts] == states, case
    return receipts


def check_server(case, server, tips, receipts, objects):
    repo, _ = CASES[case]
    auth = "valid" if repo == ATLAS else "none"
    status = {"denied": 401, "redirect": 302}.get(case, 200)
    calls = [("GET", "info/refs", status)]
    if status == 200:
        calls.append(("POST", "git-upload-pack", 200))
    if case == "anonymous":
        calls.append(("GET", "info/refs", 200))
    # Check the complete sequence, including both listeners. A redirect,
    # helper retry or extra pre-approval request must never pass unnoticed.
    assert server.events == [
        dict(method=method, path=f"/{repo}.git/{endpoint}", auth=auth, status=code)
        for method, endpoint, code in calls
    ], case
    assert len(server.transfers) == len(calls)
    for row in server.transfers:
        # These profiles have no prior approved bases. The second approval
        # for Comet has identical tips and must skip POST entirely.
        assert row["haves"] == []
        if row["method"] == "GET":
            assert row["wants"] == []
        else:
            assert sorted(row["wants"]) == sorted(tips.values())
            assert 0 < row["pack_bytes"] < row["response_bytes"]
            assert row["objects"] == len(objects)
            assert receipts[0]["bytes"] == row["pack_bytes"]
            assert receipts[0]["objects"] == row["objects"]
    if case == "anonymous":
        assert receipts[1]["bytes"] == receipts[1]["objects"] == 0
    return [row["status"] for row in server.events]


def all_objects(folder):
    return set(git(folder, "cat-file", "--batch-all-objects", "--batch-check=%(objectname)").split())


def verify(binary, output, case):
    repo, states = CASES[case]
    with fetch_practice.fixture(output, case not in ("local", "missing")) as (profile, server):
        root = profile.parent / "repos"
        client = root / repo
        source = root / "remotes" / f"{repo}.git"
        markers = set()
        if server:
            assert server.root == root and not server.events
            assert re.fullmatch(r"https://127\.0\.0\.1:[1-9][0-9]{0,4}", server.base)
            markers = credential_markers(server.username, [server.token])
            if case == "denied":
                server.mode = "deny"

        # Preserve a preexisting FETCH_HEAD too. Checking only its absence
        # would miss a fetch that silently removed another tool's record.
        head = git(client, "rev-parse", "HEAD").strip()
        (client / ".git/FETCH_HEAD").write_bytes(head + b"\t\tprevious observation\n")
        before = snapshot(root)
        held = all_objects(client)
        tips = {}
        objects = set()
        changes = {}
        logs = {}
        if states[0] == "updated":
            tips = expected(root, PAIR if repo == ATLAS else (repo,))
            objects = set(git(source, "rev-list", "--objects", "--no-object-names", *tips.values(), "--").split())
            assert objects - held
            for (_, ref), new in tips.items():
                old = before["clients"][repo]["refs"][ref]
                count = int(git(source, "rev-list", "--count", f"{old}..{new}"))
                assert count > 0
                changes[ref] = dict(upstream=ref, before=old, after=new, count=count)
                path = client / ".git/logs" / ref
                logs[path] = (path.read_bytes() if path.exists() else b"", old, new)
        started = int(time.time())
        receipts = exercise(binary, case, profile, server, markers)
        ended = int(time.time())
        check_updates(root, before, tips)
        assert all_objects(client) == held | objects, case
        for path, (previous, old, new) in logs.items():
            data = path.read_bytes()
            assert data.startswith(previous)
            record, = data[len(previous):].splitlines()
            assert record.split()[:2] == [old.encode(), new.encode()]
        for receipt in receipts:
            assert set(receipt) == {"time", "state", "updates", "bytes", "objects"}
            assert started <= receipt["time"] <= ended
            updates = receipt["updates"]
            assert len(updates) == len(changes)
            assert {row["upstream"]: row for row in updates} == changes
            if not server or receipt["state"] == "failed":
                assert receipt["bytes"] is receipt["objects"] is None
            changes = {ref: dict(row, before=row["after"], count=0) for ref, row in changes.items()}
        statuses = check_server(case, server, tips, receipts, objects) if server else []
        sources = {os.fsencode(root / "remotes")}
        if server:
            sources.update((server.base.encode(), server.redirect.encode()))
        for folder in (profile, profile.parent / "state"):
            check_files(sources, folder)
        return dict(receipts=receipts, statuses=statuses, new_objects=len(objects - held))


def main():
    if sys.platform != "darwin" or len(sys.argv) != 1 or not __debug__ or "SUPER_GIT_DOGFOOD_ROOT" not in os.environ:
        raise SystemExit("Requires macOS, explicit external root, no input arguments and enabled assertions.")
    os.umask(0o077)
    binary = native_tests()
    os.environ["PATH"] = "/usr/bin"
    base = practice.dogfood_root()
    fetch_practice.prepare_root(base)
    output = Path(tempfile.mkdtemp(prefix="fetch-transactions-", dir=base))
    print(f"Private Fetch Practice evidence: {output}", flush=True)
    cases = {}
    for case in CASES:
        cases[case] = verify(binary, output, case)
        print(f"Verified {case}.", flush=True)
    result = dict(binary=hashlib.sha256(binary.read_bytes()).hexdigest(), cases=cases)
    (output / "results.json").write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
