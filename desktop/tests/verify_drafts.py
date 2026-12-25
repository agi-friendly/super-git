"""Drive the two-repository draft workflow with the AppKit test executable."""

import fcntl
import json
from pathlib import Path
import sys

import fixture
from verify import APP, PROBE, launch, read, snapshot, verify_rows


MESSAGE = "Add evening walks to the city guide\n\nLink the last bus to each route."
PICKS = ["draft.txt", "guide.md"]


def check_draft(screen):
    assert screen["target"] == "atlas    ·    main"
    assert screen["message"] == MESSAGE
    assert screen["files"] == PICKS
    assert screen["checked"] == [True, True, False, False]
    assert screen["editable"]


def check_status(screen, tree):
    # Compare both columns independently, including a file whose index and
    # working copy differ. These fixture paths have no renames or newlines.
    status = fixture.git(tree, "status", "--porcelain=v1", "-z", "-uall")
    expected = [(row[3:], row[0], row[1]) for row in status.decode().split("\0") if row]
    observed = [(file["path"], file["index"], file["worktree"]) for file in screen["changes"]]
    assert observed == expected
    assert {x + y for _, x, y in observed} == {"AM", " M", "A ", "??"}
    assert screen["summary"] == "2 staged  ·  2 unstaged  ·  1 new"


def check_combined(screen, root):
    assert screen["combined"] and not screen["graph"]
    expected = {}
    for source in ("atlas", "comet"):
        lines = fixture.git(root / source, "log", "--format=%H %ct", "HEAD").decode()
        for line in lines.splitlines():
            sha, timestamp = line.split()
            expected[(source, sha)] = int(timestamp)
    rows = screen["rows"]
    keys = list(zip(screen["sources"], [row["sha"] for row in rows]))
    assert len(keys) == len(set(keys)) == len(expected) == 123
    assert [expected[key] for key in keys] == sorted(expected.values(), reverse=True)
    assert [row["timestamp"] for row in rows] == sorted(expected.values(), reverse=True)


def verify_edge_cases(root, evidence, output):
    # Use independent repositories so exceptional status records cannot
    # change the five checkouts under before/after comparison.
    def create(name):
        tree = root / name
        tree.mkdir()
        fixture.git(tree, "init", "-q", "-b", "main", "--object-format=sha1")
        return tree

    def capture(tree, name, actions=""):
        before = fixture.snapshot(tree)
        launch(PROBE, root, evidence, output / (name + "-state"), tree.name, name + actions,
               tabs=("twin", "comet") if actions else ())
        assert fixture.snapshot(tree) == before
        return read(evidence / (name + ".json"))

    duplicate = create("duplicate")
    fixture.commit(duplicate, "route.txt", "Map the station", 1)
    fixture.git(duplicate, "rm", "--cached", "route.txt")
    screen = capture(duplicate, "ambiguous")
    assert [f["path"] for f in screen["changes"]] == ["route.txt", "route.txt"]
    assert screen["enabled"] == [False, False]

    conflicted = create("conflict")
    for step, subject in enumerate(("Base", "Alternate", "Current")):
        fixture.commit(conflicted, "route.txt", subject, step)
    fixture.git(conflicted, "read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1")
    screen = capture(conflicted, "conflicted")
    assert screen["changes"][0]["conflict"] and screen["enabled"] == [False]

    bad = create("status-error")
    fixture.commit(bad, "guide.md", "City guide", 1)
    fixture.git(bad, "config", "status.relativePaths", "invalid-boolean")
    screen = capture(bad, "unavailable")
    assert "Status unavailable" in screen["summary"]
    assert screen["editable"] and len(screen["rows"]) == 1

    # Same content, metadata and SHA in a different repository must produce
    # two separately labeled rows. An equal ID alone cannot connect projects.
    twin = create("twin")
    fixture.commit(twin, "sky.md", "Start the sky calendar", 116)
    capture(twin, "independent", "|tab 1|other-root|pair|equal-ids")
    paired = read(evidence / "equal-ids.json")
    assert len(paired["rows"]) == 5
    match = fixture.git(twin, "rev-parse", "HEAD").decode().strip()
    origins = [source for source, row in zip(paired["sources"], paired["rows"]) if row["sha"] == match]
    assert sorted(origins) == ["comet", "twin"]


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    fixture.create(root)
    expected = read(root / "expected.json")
    before = snapshot(root, output / "before.json")
    home = output / "state"
    evidence = output / "screens"
    evidence.mkdir()

    def screen(name):
        return read(evidence / (name + ".json"))

    def probe(actions, state=home):
        tabs = ("atlas", "comet", "Atlas Review", "Atlas Notes")
        launch(PROBE, root, evidence, state, actions=actions, tabs=tabs)

    typed = MESSAGE.replace("\n", "\\n")
    probe("start|more|loaded|cross|reading|type " + typed +
          "|typed|pick 0|picked|space 1|draft|files guide|filtered|unfilter|all-files|"
          "tab 1|other|pair|combined|more|all-commits|find city GUIDE|match|"
          "find no-such-commit|none|clear|cleared|target|returned")
    check_status(screen("start"), root / "atlas")
    assert screen("start")["checked"] == [False] * 4
    assert screen("filtered")["visibleFiles"] == 1
    assert screen("filtered")["files"] == PICKS
    for name in ("draft", "other", "combined", "all-commits", "match", "none", "cleared", "returned"):
        check_draft(screen(name))
    verify_rows(screen("other"), expected["comet"], 0)
    assert len(screen("combined")["rows"]) == 104
    check_combined(screen("all-commits"), root)
    assert screen("match")["sources"] == ["atlas"]
    assert screen("none")["selected"] == -1 and not screen("none")["sha"]
    check_combined(screen("cleared"), root)
    verify_rows(screen("returned"), expected["atlas"], 100)

    # Open a linked tree with identical path names, deliberately move the pin,
    # then verify that neither the draft nor its undo stack crossed the boundary.
    probe("restored|tab 2|linked|pair|shared|more|shared-all|pair|linked-only|"
          "pin|linked-blank|type 저녁 산책 경로 확인|second-message|pick 3|second-draft|"
          "tab 0|view-main|pin|original|comet|before-quit|pair|quit-combined")
    check_draft(screen("restored"))
    verify_rows(screen("restored"), expected["atlas"], 100)
    assert len(screen("shared-all")["rows"]) == 120
    assert {r["sha"] for r in screen("shared-all")["rows"]} == {
        c["sha"] for c in expected["Atlas Review"]["commits"]}
    assert not screen("linked-blank")["message"] and not screen("linked-blank")["files"]
    assert not screen("linked-blank")["canUndo"]
    for name in ("second-draft", "view-main"):
        assert screen(name)["message"] == "저녁 산책 경로 확인"
        assert screen(name)["files"] == ["local.txt"]
    assert not screen("original")["canUndo"]
    check_draft(screen("original"))
    check_draft(screen("quit-combined"))

    # Relaunch with B viewed and A pinned. A temporary query or combined
    # selection must never replace either worktree's saved single-log cursor.
    session = home / "session.json"
    original = read(session)
    assert len(original["drafts"]) == 2
    assert original["visits"][0]["location"]["path"] == str(root / "comet")
    assert original["target"]["path"] == str(root / "atlas")
    assert session.stat().st_mode & 0o777 == 0o600
    assert expected["comet"]["commits"][0]["sha"] in launch(APP, root, evidence, home)
    assert read(session) == original
    sha = expected["atlas"]["commits"][100]["sha"]
    probe("resume-other|pair|paired|find " + sha[:12] +
          "|deep-match|clear|all-loaded|target|resume-main|narrow|small")
    check_draft(screen("resume-other"))
    verify_rows(screen("resume-other"), expected["comet"], 0)
    assert screen("deep-match")["sources"] == ["atlas"]
    assert screen("deep-match")["rows"][0]["sha"] == sha
    check_draft(screen("resume-main"))
    verify_rows(screen("resume-main"), expected["atlas"], 100)
    check_draft(screen("small"))
    assert sha in launch(APP, root, evidence, home)

    # Corrupt copies of local state only. Never mutate the Git fixtures to
    # simulate stale selections in the measured interval.
    for case in ("stale", "missing"):
        state = output / case
        state.mkdir()
        saved = read(session)
        draft = next(d for d in saved["drafts"] if d["location"]["path"] == str(root / "atlas"))
        if case == "stale":
            draft["head"] = "e" * 40
            draft["files"][0]["path"] = "gone.txt"
        else:
            draft["location"]["path"] = str(root / "gone")
            saved["target"]["path"] = str(root / "gone")
        (state / "session.json").write_text(json.dumps(saved))
        probe(case, state=state)
        assert read(state / "session.json") == saved
    assert "Review required" in screen("stale")["selection"] and "HEAD changed" in screen("stale")["notice"]
    assert not screen("missing")["editable"] and not any(screen("missing")["enabled"])

    saved = session.read_bytes()
    with (home / "session.lock").open("r+") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        probe("locked")
    assert "already in use" in screen("locked")["status"]
    assert session.read_bytes() == saved
    verify_edge_cases(root, evidence, output)
    assert snapshot(root, output / "after.json") == before
    print("Verified draft, mixed Git status, 123 combined rows, deep search, linked isolation, "
          "restart, stale state and session lock. All five snapshots match.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_drafts.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
