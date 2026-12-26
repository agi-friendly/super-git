"""Compare the incremental fetch report with the loopback server's packet observations."""

import json
from pathlib import Path
import re
import shutil
import sys
import time

from fixture import git
from incremental_fixture import IncrementalServer
from verify_fetch import ATLAS, COMET, PAIR, check_updates, expected, history, snapshot, targets
from verify_https import check_files, check_secrets, credential_markers, helper
from verify_locate import snapshot as fingerprint


MAIN = "refs/remotes/origin/main"


def inspect_records(folder):
    assert folder.is_dir() and not folder.stat().st_mode & 0o077
    files = sorted(folder.iterdir())
    for path in files:
        assert re.fullmatch(r"[0-9a-f]{64}\.json", path.name)
        assert path.is_file() and not path.is_symlink() and not path.stat().st_mode & 0o077
        record = json.loads(path.read_text())
        assert set(record) == {"version", "witness"} and record["version"] == 1
        assert re.fullmatch("[0-9a-f]{64}", record["witness"])
    return files


def measurement(transfers, mode):
    # The advertisement and the POST response are different HTTP bodies.
    # In particular, an unchanged result must skip the POST completely.
    get = transfers[0]
    assert get["method"] == "GET" and get["response_bytes"] > 0
    post = transfers[1] if len(transfers) > 1 else None
    return {
        "mode": mode,
        "advertisement_bytes": get["response_bytes"],
        "response_bytes": post["response_bytes"] if post else 0,
        "pack_bytes": post["pack_bytes"] if post else 0,
        "objects": post["objects"] if post else 0,
        "haves": len(post["haves"]) if post else 0,
    }


class Trial:
    def __init__(self, server):
        self.server = server
        self.root = server.root
        self.state = self.root.parent / "state"
        self.state.mkdir(mode=0o700, exist_ok=True)
        self.bases = self.state / "fetch-bases"
        self.markers = credential_markers(server.username, (server.token,))
        self.samples = {}
        self.refusals = []
        self.observed = 0
        assert re.fullmatch(r"https://127\.0\.0\.1:[1-9][0-9]{0,4}", server.base)

    def review(self, incremental, names=PAIR):
        request = {"action": "preview", "targets": targets(self.root, names)}
        state = fingerprint(self.state)
        before = snapshot(self.root)
        result = helper(self.server, request, self.markers)
        assert len(self.server.events) == self.observed
        assert state == fingerprint(self.state) and before == snapshot(self.root)
        assert result["ok"]
        data = result["data"]
        assert data["state"] == "ready" and not data["updates"] and data.get("transfer") is None
        assert data["incremental"] is incremental
        assert data["transport"] == "https" and data["demo"] is True
        return dict(request, action="execute", confirmed=True, approval=data["plan_id"],
                    credential=dict(username=self.server.username, token=self.server.token))

    def call(self, label, request, statuses, remote="atlas"):
        assert len(self.server.transfers) == len(self.server.events) == self.observed
        start = time.perf_counter_ns()
        result = helper(self.server, request, self.markers)
        elapsed = round((time.perf_counter_ns() - start) / 1_000_000, 2)
        events = self.server.events[self.observed:]
        transfers = self.server.transfers[self.observed:]
        check_secrets(self.markers, json.dumps([events, transfers]).encode())
        endpoints = [("GET", "info/refs"), ("POST", "git-upload-pack")]
        assert len(transfers) == len(events) == len(statuses), label
        for event, transfer, (method, suffix), status in zip(events, transfers, endpoints, statuses):
            path = f"/{remote}.git/{suffix}"
            assert event == dict(method=method, path=path, status=status, auth="valid"), label
            assert transfer["method"] == method and transfer["path"] == path and transfer["status"] == status
        if transfers:
            assert not transfers[0]["wants"] and not transfers[0]["haves"], label
        if len(transfers) == 2:
            # Even a rejected request can disclose IDs before the error.
            tips = expected(self.root, PAIR)
            approved = {tips[(ATLAS, row["upstream"])] for row in request["targets"]}
            assert set(transfers[1]["wants"]).issubset(approved), label
        self.observed += len(events)
        return result, transfers, elapsed

    def refuse(self, label, request, statuses=(), haves=()):
        before = snapshot(self.root)
        state = fingerprint(self.state)
        result, rows, _ = self.call(label, request, statuses)
        assert not result["ok"] and result["error"]["outcome"] == "failed", label
        assert state == fingerprint(self.state), label
        check_updates(self.root, before, {})
        if len(rows) == 2:
            assert rows[1]["haves"] == list(haves), label
        self.refusals.append(label)

    def publish(self, label, request, mode, haves=(), remote="atlas", family=ATLAS):
        before = snapshot(self.root)
        source = expected(self.root, PAIR)
        approved = {(family, row["upstream"]): source[(ATLAS, row["upstream"])]
                    for row in request["targets"]}
        codes = (200,) if mode == "unchanged" else (200, 200)
        result, rows, elapsed = self.call(label, request, codes, remote)
        assert result["ok"], label
        check_updates(self.root, before, approved)
        report = result["data"]
        assert report["plan_id"] == request["approval"] and report["base_saved"]
        assert report["source"] == f"{self.server.base}/{remote}.git"
        actual = measurement(rows, mode)
        assert report["transfer"] == actual, label

        tips = list(approved.values())
        if mode != "unchanged":
            post = rows[1]
            assert post["haves"] == list(haves), label
            assert post["wants"] == [oid for oid in tips if oid not in haves], label
            assert 0 < actual["pack_bytes"] < actual["response_bytes"]
            assert actual["objects"] > 0
        updates = {u["upstream"]: u for u in report["updates"]}
        assert len(updates) == len(report["updates"]) == len(approved)
        changes = 0
        for (_, ref), tip in approved.items():
            old = before["clients"][family]["refs"][ref]
            row = updates[ref]
            assert row["before"] == old and row["after"] == tip
            revision = f"{old}..{tip}"
            assert row["commits"] == history(self.root / family, revision)
            assert row["count"] == int(git(self.root / family, "rev-list", "--count", revision))
            changes += row["count"]
        assert report["state"] == ("updated" if changes else "unchanged")
        self.samples[label] = dict(actual, elapsed_ms=elapsed, new_commits=changes,
                                   requests=len(rows), wants=len(rows[-1]["wants"]))
        return tips


def demonstrate(trial):
    # Cached refs predate the first verified connection. The first upload
    # must contain no have lines, even though all tracking tips already exist.
    first = trial.review(False)
    assert all(t["upstream_tip"] for t in first["targets"])
    bases = trial.publish("first", first, "full")
    assert trial.samples["first"]["new_commits"] == 4
    source = trial.root / "remotes/atlas.git"
    walk = ("rev-list", "--objects", "--no-object-names")
    full = git(source, *walk, *bases, "--").splitlines()
    assert trial.samples["first"]["objects"] == len(full)
    assert int(git(trial.root / ATLAS, "cat-file", "-s", bases[0] + ":harbor-map.bin")) == 2 * 1024 * 1024
    assert len(inspect_records(trial.bases)) == 2

    second = trial.review(True)
    tip = trial.server.advance()
    updated = trial.publish("next", second, "incremental", bases)
    assert updated == [tip, bases[1]]
    assert trial.samples["next"]["new_commits"] == 1
    delta = git(source, *walk, *updated, "--not", *bases, "--").splitlines()
    assert trial.samples["next"]["objects"] == len(delta)
    for field in ("objects", "pack_bytes", "response_bytes"):
        assert 0 < trial.samples["next"][field] < trial.samples["first"][field]
    trial.publish("no changes", trial.review(True), "unchanged")
    assert trial.samples["no changes"]["new_commits"] == 0
    trial.refuse("stale approval", second)
    return updated


def reject_drift(trial, bases):
    server = trial.server
    approved = trial.review(True)
    private = approved["targets"][0]["head"]
    assert private not in bases
    for key in ("haves", "proof"):
        trial.refuse("caller-supplied " + key, dict(approved, **{key: [private]}))

    ca = server.ca.read_bytes()
    try:
        server.ca.write_bytes(ca + b"\n")
        trial.refuse("changed trust", approved)
    finally:
        server.ca.write_bytes(ca)

    server.advance()
    try:
        for mode, statuses in (("redirect", (302,)), ("bad-ack", (200, 200)), ("truncated", (200, 200))):
            server.mode = mode
            trial.refuse(mode, trial.review(True), statuses, bases)
    finally:
        server.mode = "normal"

    # Once a user edits the tracking ref to a purely local commit, even the
    # valid sibling must not cause a partial disclosure. Refuse the rewind.
    atlas = trial.root / ATLAS
    git(atlas, "update-ref", MAIN, private, bases[0])
    trial.refuse("private tracking ref", trial.review(False), (200, 200))
    git(atlas, "update-ref", MAIN, bases[0], private)
    trial.publish("fresh approval", trial.review(True), "incremental", bases)


def check_records(trial):
    files = inspect_records(trial.bases)
    assert len(files) == 2
    checked = trial.review(True)
    # Remove one witness during the GET. Any POST using the old approval
    # would now be an unintended disclosure.
    held = trial.state / "held"
    trial.server.advance()
    trial.server.after_advertisement = lambda: files[0].rename(held)
    try:
        before = snapshot(trial.root)
        result, _, _ = trial.call("late proof loss", checked, (200,))
        assert not result["ok"] and held.is_file() and not files[0].exists()
        check_updates(trial.root, before, {})
        trial.refusals.append("late proof loss")
    finally:
        trial.server.after_advertisement = None

    # Keep the other witness. The new review must disclose neither base.
    trial.publish("partial evidence", trial.review(False), "full")
    held.unlink()
    for path in inspect_records(trial.bases):
        path.write_text(json.dumps({"version": 1, "witness": "0" * 64}))
    trial.server.advance()
    trial.publish("invalid evidence", trial.review(False), "full")
    for path in inspect_records(trial.bases):
        path.unlink()
    trial.server.advance()
    trial.publish("missing evidence", trial.review(False), "full")


def check_scope(trial):
    atlas, comet = trial.root / ATLAS, trial.root / COMET
    approved = trial.review(True)
    # A different URL serves the same bare objects. Origin changes invalidate
    # approval and the next request cannot send IDs proved under the old URL.
    git(atlas, "config", "remote.origin.url", trial.server.base + "/alias.git")
    trial.refuse("destination changed", approved)
    trial.server.advance()
    trial.publish("different origin", trial.review(False), "full", remote="alias")

    # Give a different local repository the very same tracking tip and URL,
    # but no proof of its own. Never borrow evidence across families.
    git(comet, "config", "remote.origin.url", trial.server.base + "/atlas.git")
    for path in (atlas / ".git/objects/pack").iterdir():
        destination = comet / ".git/objects/pack" / path.name
        if not destination.exists():
            shutil.copyfile(path, destination)
    tip = expected(trial.root, (ATLAS,))[(ATLAS, MAIN)]
    git(comet, "update-ref", MAIN, tip)
    trial.publish("matching clone first observation", trial.review(False, (COMET,)), "unchanged", family=COMET)
    trial.server.advance()
    trial.publish("previously matched clone", trial.review(True, (COMET,)), "incremental", [tip], family=COMET)
    # With distinct tips, another clone without its own proof must still
    # request full history and send no previously observed sibling ID.
    for file in inspect_records(trial.bases):
        file.unlink()
    trial.server.advance()
    trial.publish("different family", trial.review(False, (COMET,)), "full", family=COMET)


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    with IncrementalServer(output / "repos") as server:
        assert re.fullmatch(r"https://127\.0\.0\.1:[1-9][0-9]{0,4}", server.base)
        trial = Trial(server)
        bases = demonstrate(trial)
        reject_drift(trial, bases)
        check_records(trial)
        check_scope(trial)
        inspect_records(trial.bases)
        assert len(server.events) == len(server.transfers) == trial.observed
        report = {"samples": trial.samples, "refusals": trial.refusals}
        path = output / "results.json"
        path.write_text(json.dumps(report, indent=2) + "\n")
        check_secrets(trial.markers | {server.base.encode()}, path.read_bytes())
    check_files(trial.markers, output)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_incremental.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
