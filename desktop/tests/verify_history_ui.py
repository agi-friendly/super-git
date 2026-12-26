"""Verify archived and active history without repeating a recorded Git write."""

import json
from pathlib import Path
import sys
import time
from uuid import uuid4

import history_demo
from fixture import git
from verify import read, launch, PROBE
from verify_locate import snapshot
from verify_work import TABS, interrupted


def check(output):
    case = history_demo.prepare(output)
    screen = case.screen
    first, second = (output / "prepared").read_text().splitlines()
    archived = case.home / f"work-{first}.json"
    past = read(archived)
    active = read(case.run)
    assert first == past["id"] and second == active["id"]
    assert [item["status"] for item in active["targets"]] == ["succeeded", "failed"]
    assert [item["status"] for item in past["targets"]] == ["succeeded", "succeeded"]
    events = past["events"]
    assert [event["kind"] for event in events].count("failed") == 1
    assert [event["kind"] for event in events].count("committed") == 2
    assert "git update-ref --stdin" in [cmd["command"] for e in events for cmd in e["commands"]]
    assert all("approved" not in event for event in events)
    assert all(event["time"] > 0 for event in events)
    sha = past["targets"][0]["receipt"]["commit"]
    initial = snapshot(case.root)
    original = archived.read_bytes(), case.run.read_bytes(), case.links.read_bytes()

    case.untouched("start|past|records|past-filter 3|attention|past-filter 4|issues|"
                   "past-filter 2|archive|section 1|commands|command-filter update-ref|refs|"
                   "one-repo|only-a|section 0|a-events|one-repo|all-events|section 2|paths|"
                   "inspect-result|verified|diff-search route|filtered|diff-search|both|"
                   "diff-row 1|second-file|close-detail|proof|past-open|opened|details|object|"
                   "close-detail|back")
    assert screen("records")["records"] == ["Night service", "Harbor guide"]
    assert screen("records")["recordStatus"] == "Partial"
    assert screen("records")["canResume"] and not screen("records")["canInspect"]
    assert screen("attention")["records"] == ["Night service"]
    assert len(screen("issues")["records"]) == 2
    assert screen("archive")["records"] == ["Harbor guide"] and not screen("archive")["canResume"]
    assert "Commit refused" in screen("archive")["historyText"]
    assert "git write-tree" in screen("commands")["historyText"]
    assert screen("refs")["historyText"].count("git update-ref --stdin") == 2
    assert screen("only-a")["historyText"].count("git update-ref --stdin") == 1
    assert "comet" not in screen("a-events")["historyText"]
    assert "route notes.md" in screen("paths")["historyText"]
    assert screen("verified")["evidence"] == "Receipt verified" and screen("verified")["commitID"] == sha
    assert "last bus" not in screen("verified")["patch"]
    assert screen("verified")["fileCount"] == 2
    assert screen("filtered")["fileCount"] == 1
    assert screen("second-file")["selectedPath"] == "route notes.md"
    assert screen("second-file")["patchOffset"] > 0
    assert screen("opened")["sha"].endswith(sha)
    assert screen("object")["commitID"] == sha and screen("object")["evidence"] == "Git object only"
    assert screen("opened")["target"] == screen("start")["target"]
    assert screen("opened")["files"] == screen("start")["files"]

    case.untouched("relaunch|past|list|past-search Harbor|by-name|past-search " + sha[:12] +
                   "|by-sha|past-search write-tree|by-command|past-search|reset|past-filter 5|completed|"
                   "past-link|linked|close-links|closed|past|active|continue-work|resumed|close-work|left")
    assert screen("by-name")["records"] == screen("by-sha")["records"] == ["Harbor guide"]
    assert len(screen("by-command")["records"]) == 2
    assert screen("completed")["records"] == ["Harbor guide"]
    assert screen("linked")["group"] == "Harbor guide" and screen("linked")["memberStates"] == ["Available"] * 2
    assert screen("resumed")["workID"] == second
    assert screen("resumed")["workStates"] == ["succeeded", "failed"]
    assert not screen("resumed")["workExecute"]
    assert initial == snapshot(case.root)
    assert original == (archived.read_bytes(), case.run.read_bytes(), case.links.read_bytes())

    # Date simulation uses a separate local store. Never backdate an actual
    # run or rely on a journal file's modification time for the work date.
    samples = output / "isolated-state"
    samples.mkdir()
    (samples / "session.json").write_bytes((case.home / "session.json").read_bytes())
    sample = samples / archived.name

    def probe(actions):
        before = snapshot(case.root)
        content = sample.read_bytes()
        launch(PROBE, case.root, case.screens, samples, actions=actions, tabs=TABS)
        assert before == snapshot(case.root) and content == sample.read_bytes()

    older = read(archived)
    for event in older["events"]:
        event["time"] = time.time() - 7 * 86400
    sample.write_text(json.dumps(older))
    probe("old|past|any|period 3|last-week|period 1|today|period 0|all-dates|past-close|date-end")
    assert screen("last-week")["records"] == ["Harbor guide"] and screen("today")["records"] == []

    legacy = read(archived)
    del legacy["events"]
    sample.write_text(json.dumps(legacy))
    (samples / f"work-{uuid4()}.json").write_text("invalid")
    (samples / f"work-{uuid4()}.json").symlink_to(sample)
    probe("old-format|past|legacy|section 1|legacy-commands|period 3|no-date|past-close|legacy-end")
    assert screen("legacy")["records"] == ["Harbor guide"]
    assert "No recorded command" in screen("legacy-commands")["historyText"]
    assert screen("no-date")["records"] == []

    for name, change in [
        ("message", lambda item: item["targets"][0].update(message="A different message")),
        ("path", lambda item: item["targets"][0]["draft"]["files"][0].update(path="other")),
        ("tree", lambda item: item["targets"][0]["receipt"].update(tree="e" * 40)),
    ]:
        bad = read(archived)
        change(bad)
        sample.write_text(json.dumps(bad))
        probe(f"bad-{name}|past|before-{name}|inspect-result|refused-{name}|past-close|after-{name}")
        assert "Unverified" in screen(f"refused-{name}")["historyNotice"]
        assert "evidence" not in screen(f"refused-{name}")

    bad = read(archived)
    bad["events"][0].update(kind="committed", index=0, detail="invalid")
    sample.write_text(json.dumps(bad))
    probe("bad-events|past|quarantined|past-close|safe")
    assert not screen("quarantined")["records"]

    # Advance the synthetic checkout independently. An ancestor still has a
    # historical receipt. A missing binding must never downgrade to plain mode.
    tree = case.tree(0)
    git(tree, "commit", "--allow-empty", "-m", "Later unrelated work")
    case.untouched("later|past|later-list|past-filter 2|older|inspect-result|ancestor|close-detail|ok|past-close|end")
    assert screen("ancestor")["commitID"] == sha and screen("ancestor")["evidence"] == "Receipt verified"
    plan = past["targets"][0]["receipt"]["planId"]
    admin = Path(git(tree, "rev-parse", "--absolute-git-dir").decode().strip())
    binding = admin / "super-git-commits" / (plan + ".binding")
    binding.rename(output / "retired-proof")
    case.untouched("without|past|without-list|past-filter 2|saved|inspect-result|missing|past-close|final")
    assert "Unverified" in screen("missing")["historyNotice"]
    assert original == (archived.read_bytes(), case.run.read_bytes(), case.links.read_bytes())
    # Only an explicit return to Work Commit, a fresh individual review and
    # another execution click can change the remaining branch.
    before_retry = case.snapshot("before-retry")
    first_result = case.head(2)
    first_log = git(case.tree(2), "reflog", "show", "--format=%H")
    original_parent = case.head(3)
    case.probe("pending|past|resume-list|continue-work|dashboard|review-target|"
               "new-review|approve|approved|execute-work|completed-retry|close-work|"
               "ready-again|past|resolved|past-close|finish")
    assert screen("dashboard")["workStates"] == ["succeeded", "failed"]
    assert screen("approved")["workStates"] == ["succeeded", "approved"]
    assert screen("completed-retry")["workStates"] == ["succeeded", "succeeded"]
    assert screen("completed-retry")["workLinked"] == 2
    assert screen("resolved")["recordStatus"] == "Completed"
    assert case.head(2) == first_result and git(case.tree(2), "reflog", "show", "--format=%H") == first_log
    assert case.head(3) != original_parent
    assert git(case.tree(3), "rev-parse", "HEAD^").decode().strip() == original_parent
    assert git(case.tree(3), "show", "HEAD:route notes.md") == b"Updated ferry schedule for the evening walk.\n"
    for name in ("atlas", "Atlas Review", "Atlas Notes"):
        before_retry[name]["refs"] = before_retry[name]["refs"].replace(
            "refs/heads/main " + original_parent, "refs/heads/main " + case.head(3))
    assert case.snapshot("after-retry") == before_retry
    assert archived.read_bytes() == original[0] and read(case.run)["id"] == second

    recovery = output / "recovery"
    interrupted(recovery)
    state = recovery / "state"
    archive = state / "work-run.json"
    prior = archive.read_bytes()
    checkouts = snapshot(recovery / "repos")
    launch(PROBE, recovery / "repos", recovery / "screens", state,
           actions="recovered-log|past|recovery-history|one-repo|first-only|section 1|checked-commands", tabs=TABS)
    timeline = read(recovery / "screens/recovery-history.json")["historyText"]
    assert "Outcome uncertain" in timeline and "Receipt check failed" in timeline
    assert "Recovery recorded after receipt check" in timeline
    assert "git commit-tree" not in read(recovery / "screens/checked-commands.json")["historyText"]
    assert prior == archive.read_bytes() and checkouts == snapshot(recovery / "repos")
    report = {"archive": first, "active": second, "verifiedAncestor": sha,
              "eventCount": len(events), "commandCount": sum(len(e["commands"]) for e in events)}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified work search, activity, command filters, receipts, detail navigation, active-only resume and read-only archives.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_history_ui.py <new-output-directory>")
    check(Path(sys.argv[1]).resolve())
