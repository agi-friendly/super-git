"""Compare three fresh app approvals with the bytes served over loopback HTTPS."""

import json
from pathlib import Path
import sys

from fixture import git
from https_fixture import TABS
from incremental_fixture import IncrementalServer
from verify import read
from verify_fetch import PAIR, check_updates, expected, snapshot
from verify_fetch_ui import MESSAGE, changes, check_review
from verify_https import check_files, check_secrets, credential_markers
from verify_https_ui import launch_ui
from verify_incremental import MAIN, inspect_records, measurement
from verify_locate import snapshot as fingerprint
from verify_overview_ui import feed


def check_advance(root, original, old):
    # Only the demo server publishes a small change after sending its first
    # response. Account for that exact commit before checking the client.
    remote = root / "remotes" / "atlas.git"
    assert git(remote, "rev-parse", "main^").decode().strip() == old
    objects = git(remote, "rev-list", "--objects", old + "..main").decode().splitlines()
    assert len(objects) == 3  # one commit, its tree and the added notice
    allowed = {"atlas.git/refs/heads/main"}
    for line in objects:
        oid = line.split()[0]
        allowed.add(f"atlas.git/objects/{oid[:2]}/{oid[2:]}")
    current = {str(p): value for p, value in fingerprint(root / "remotes").items()}
    files = {p for p, entry in (original | current).items() if entry[-1] is not None}
    assert {p for p in files if original.get(p) != current.get(p)} == allowed
    return current


def verify_wire(server, start, mode, tips, bases, displayed):
    events = server.events[start:]
    transfers = server.transfers[start:]
    requests = [("GET", "/atlas.git/info/refs")]
    if mode != "unchanged":
        requests.append(("POST", "/atlas.git/git-upload-pack"))
    assert len(events) == len(transfers) == len(requests)
    for (method, path), event, row in zip(requests, events, transfers):
        assert event == dict(method=method, path=path, auth="valid", status=200)
        assert (row["method"], row["path"], row["status"]) == (method, path, 200)
    if mode != "unchanged":
        assert transfers[1]["haves"] == bases
        assert transfers[1]["wants"] == [tip for tip in tips if tip not in bases]

    actual = measurement(transfers, mode)
    assert displayed == dict(mode=mode, advertisementBytes=actual["advertisement_bytes"],
                             responseBytes=actual["response_bytes"], packBytes=actual["pack_bytes"],
                             objects=actual["objects"], haves=actual["haves"])
    return dict(actual, requests=len(events), wants=len(transfers[-1]["wants"]))


def partial_and_unknown(output, server, bases):
    root = server.root
    screens = output / "screens"
    login = "fetch|{0}-review|auth|{0}-login|auth-demo|{0}-attached|fetch-toggle 0|{0}-selected"
    # Make an incremental publication first. A separate redirect must not
    # inherit a credential, learn the Atlas bases or undo this result.
    for name in ("partial", "uncertain"):
        server.advance()
        before = snapshot(root)
        approved = expected(root, PAIR)
        start = len(server.events)
        actions = name + "-start|" + login.format(name)
        if name == "partial":
            actions += "|fetch-toggle 2|mixed|fetch-execute|partial|fetch-close|mixed-overview"
        else:
            actions += "|fetch-toggle 1|both|fetch-lost|uncertain"
        launch_ui(output, server, actions)
        check_updates(root, before, approved)
        result = read(screens / (name + ".json"))
        assert not any(result["fetchCredentials"])
        transfers = server.transfers[start:]
        assert [t["method"] for t in transfers[:2]] == ["GET", "POST"]
        assert all(t["path"].startswith("/atlas.git/") for t in transfers[:2])
        assert transfers[1]["haves"] == bases
        # Repeated notices can share their blob. Count real object IDs
        # instead of assuming each changed path needs a new blob.
        delta = git(root / "remotes/atlas.git", "rev-list", "--objects", "--no-object-names",
                    *approved.values(), "--not", *bases, "--").splitlines()
        assert len(delta) == transfers[1]["objects"] and len(delta) > 0
        bases = list(approved.values())
        if name == "partial":
            assert result["fetchStates"] == ["Updated", "Skipped", "Failed"]
            assert result["fetchTransfers"][0]["mode"] == "incremental"
            assert len(transfers) == 3 and not transfers[2]["haves"]
            assert server.events[-1] == dict(method="GET", path="/beacon.git/info/refs", auth="none", status=302)
        else:
            assert len(transfers) == 2
            assert result["fetchStates"] == ["Unconfirmed", "Stopped", "Skipped"]
            assert result["fetchTransfers"] == [None, None, None]
            assert not any(result["fetchChanges"])

    # A verified helper may have published before the process lost its
    # response. Only the user can decide what to do on the next review.
    before = fingerprint(root)
    count = len(server.events)
    launch_ui(output, server, "reopened|fetch|not-replayed|fetch-close|end")
    reopened = read(screens / "not-replayed.json")
    assert "Unconfirmed" in reopened["fetchDetails"][0]
    assert not any(reopened["fetchChecked"]) and not any(reopened["fetchCredentials"])
    assert len(server.events) == count and fingerprint(root) == before


def check(output, server):
    root, screens = server.root, output / "screens"
    screens.mkdir()
    server.auto_advance = True
    markers = credential_markers(server.username, (server.token,))

    def screen(name):
        return read(screens / (name + ".json"))

    before = fingerprint(root)
    launch_ui(output, server, "start|type " + MESSAGE + "|typed|pick 0|draft", overview=False)
    assert not server.events and before == fingerprint(root)
    draft = screen("draft")
    assert draft["message"] == MESSAGE and draft["files"] == ["draft.txt"]

    samples = {}
    bases = []
    for mode, count in (("full", 4), ("incremental", 1), ("unchanged", 0)):
        before = snapshot(root)
        approved = expected(root, PAIR)
        tips = list(approved.values())
        arrivals = changes(root, "atlas") + changes(root, "Atlas Review")
        assert len(arrivals) == count
        start = len(server.events)
        actions = (f"{mode}-start|fetch|{mode}-review|auth|{mode}-login|auth-demo|{mode}-attached|"
                   f"fetch-toggle 0|{mode}-approved|fetch-execute|{mode}")
        if mode == "incremental":
            actions += "|fetch-details|incoming|close-detail|back"
        launch_ui(output, server, actions + f"|fetch-close|{mode}-refreshed|ov-close|{mode}-log")

        if mode == "full":
            before["remotes"] = check_advance(root, before["remotes"], approved[("atlas", MAIN)])
        check_updates(root, before, approved)
        assert len(inspect_records(output / "state" / "fetch-bases")) == 2
        review = screen(mode + "-review")
        check_review(review)
        assert review["fetchIncremental"] == [bool(bases), False, False]
        assert not any(review["fetchCredentials"])
        assert screen(mode + "-login")["authDestination"] == server.base + "/atlas.git"
        attached = screen(mode + "-attached")
        assert attached["fetchCredentials"] == [True, False, False] and not attached["fetchCanExecute"]
        assert screen(mode + "-approved")["fetchChecked"] == [True, False, False]

        result = screen(mode)
        assert result["fetchStates"] == ["Updated" if count else "Unchanged", "Skipped", "Skipped"]
        assert not any(result["fetchCredentials"]) and not result["fetchCanExecute"]
        family, public, redirect = result["fetchChanges"]
        assert sorted(family) == sorted(arrivals) and not public and not redirect
        displayed, *skipped = result["fetchTransfers"]
        assert skipped == [None, None]
        stats = verify_wire(server, start, mode, tips, bases, displayed)
        samples[mode] = dict(stats, new_commits=count)
        if mode == "incremental":
            detail = screen("incoming")
            assert detail["commitID"] == tips[0] and detail["fileCount"] == 1
            assert detail["patch"].encode() == git(root / "atlas", "diff", "--full-index", tips[0] + "^", tips[0])
        bases = tips
        assert screen(mode + "-refreshed")["ovMatches"] == feed(root, TABS)
        log = screen(mode + "-log")
        for key in ("message", "files", "target", "viewing", "selected", "sha", "rows"):
            assert log[key] == draft[key], (mode, key)

    assert samples["full"]["pack_bytes"] > 1024 * 1024
    assert samples["incremental"]["objects"] == 3
    assert 0 < samples["incremental"]["pack_bytes"] < samples["full"]["pack_bytes"]
    assert len(server.events) == len(server.transfers) == 5
    partial_and_unknown(output, server, bases)
    report = json.dumps({"samples": samples, "additional_checks": [
        "incremental update before a refused redirect", "lost response after publication",
        "queue stopped and no automatic retry"]}, indent=2) + "\n"
    check_secrets(markers | {server.base.encode()}, report.encode())
    (output / "results.json").write_text(report)
    check_files(markers, output)
    print(report, end="")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_incremental_ui.py <new-output-directory>")
    directory = Path(sys.argv[1]).resolve()
    directory.mkdir(parents=True, exist_ok=False)
    with IncrementalServer(directory / "repos") as service:
        check(directory, service)
