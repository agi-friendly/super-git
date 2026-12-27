"""A saved work item can request its original tab, never an implicit retry."""

import json
import subprocess

from dogfood import qa_output
from fixture import git
from verify import PROBE, launch, read
from verify_locate import snapshot
from verify_work import APPROVE, DRAFTS, TWO, Case


def pending(output):
    case = Case(output)
    screen = case.screen
    case.untouched(DRAFTS + "|close-tab|no-b|work|fresh|close-work|back|nav-reopen|returned|"
                   "work|new|work-name Night tour|named|choose 0|one|choose 1|two|"
                   "prepare-work|plan|close-work|ready|close-tab|closed")
    assert screen("fresh")["workRows"] == 1 and not screen("fresh")["workStart"]
    assert screen("new")["workRows"] == 2
    session = case.home / "session.json"
    original = read(session)
    run = read(case.run)
    other_member = run["targets"][0]["draft"]["location"]["memberId"]
    assert str(case.tree(1)) not in original["space"] and len(original["drafts"]) == 2

    # A different message, missing draft or older unbound checkout must
    # never become eligible simply because the original tab can be opened.
    before = snapshot(case.root)
    for defect, reason in (("edited", "changed"), ("missing", "missing"),
                           ("generation", "changed"), ("legacy", "identity")):
        profile = output / defect
        profile.mkdir()
        saved = read(session)
        second = next(d for d in saved["drafts"] if d["location"]["path"] == str(case.tree(1)))
        if defect == "edited":
            second["message"] += "!"
        elif defect == "missing":
            saved["drafts"].remove(second)
        elif defect == "generation":
            second["location"]["memberId"] = other_member
        else:
            del second["location"]["memberId"]
        (profile / "session.json").write_text(json.dumps(saved))
        (profile / case.run.name).write_bytes(case.run.read_bytes())
        launch(PROBE, case.root, case.screens, profile,
               actions=f"start-{defect}|work|run-{defect}|target-row 1|{defect}")
        row = screen(defect)
        assert reason in row["workStatus"], row["workStatus"]
        assert not row["workCanOpenTab"] and not row["workCanReview"] and not row["workExecute"]
        assert read(profile / case.run.name) == run and snapshot(case.root) == before

    # Agreement between two older JSON files is not proof that this is
    # still the checkout on disk. Opening must recheck the generation.
    stale = output / "generation"
    outdated = read(stale / case.run.name)
    outdated["targets"][1]["draft"]["location"]["memberId"] = other_member
    (stale / case.run.name).write_text(json.dumps(outdated))
    launch(PROBE, case.root, case.screens, stale,
           actions="old|work|saved|target-row 1|candidate|open-original|refused")
    assert screen("candidate")["workCanOpenTab"] and not screen("candidate")["workCanReview"]
    assert screen("refused")["mgrTabs"] == original["space"]
    assert screen("old")["viewing"] == screen("refused")["viewing"]
    assert "Tab not opened" in screen("refused")["status"]
    assert read(stale / case.run.name) == outdated and snapshot(case.root) == before

    case.untouched("start|work|resumed|review-target|inspect|approve|second|open-original|opened|"
                   "work|again|target-row 1|available|review-target|preview|cancel-review|cancelled")
    assert screen("second")["workStates"] == ["approved", "pending"]
    assert screen("second")["workCanOpenTab"] and not screen("second")["workCanReview"]
    assert screen("opened")["mgrTabs"] == original["space"] + [str(case.tree(1))]
    assert "comet" in screen("opened")["viewing"]
    assert screen("again")["workID"] == run["id"]
    assert screen("again")["workStates"] == ["pending", "pending"]
    assert screen("available")["workCanReview"] and not screen("available")["workCanOpenTab"]
    assert "route notes.md" in screen("preview")["workDiff"]
    assert not screen("cancelled")["workExecute"]
    for key in ("target", "drafts"):
        assert original[key] == read(session)[key]


def partial(output):
    case = Case(output)
    screen = case.screen

    def drift():
        tree = case.tree(1)
        (tree / "route notes.md").write_text("Fresh review of the second route.\n")
        git(tree, "add", "--", "route notes.md")
        case.snapshot("changed")

    case.intervene(TWO + "|prepare-work|plan|" + APPROVE +
                   "|target-row 1|ready|execute-after-change|partial", drift)
    assert screen("partial")["workStates"] == ["succeeded", "failed"]
    changed = read(output / "changed.json")
    case.assert_refs(changed, case.snapshot("before-retry"), [0])
    first = git(case.tree(0), "reflog", "show", "--format=%H")
    run = read(case.run)
    case.untouched("return|close-tab|closed|find guide|reading|past|active|continue-work|resume|"
                   "close-work|unchanged|work|back|open-original|original|work|remaining|"
                   "target-row 0|done|target-row 1|retry|review-target|fresh|cancel-review|cancel")
    assert screen("resume")["workCanOpenTab"] and screen("resume")["workID"] == run["id"]
    for key in ("mgrTabs", "mgrTarget", "query", "message", "files", "sha"):
        assert screen("reading")[key] == screen("unchanged")[key], key
    assert not screen("done")["workCanReview"] and not screen("done")["workCanOpenTab"]
    assert "Fresh review of the second route." in screen("fresh")["workDiff"]
    assert not screen("cancel")["workExecute"]
    case.probe("restart|work|resumed|review-target|latest|approve|approved|execute-work|complete")
    assert screen("approved")["workStates"] == ["succeeded", "approved"]
    assert screen("complete")["workStates"] == ["succeeded", "succeeded"]
    assert read(case.run)["targets"][0] == run["targets"][0]
    assert git(case.tree(0), "reflog", "show", "--format=%H") == first
    case.assert_refs(changed, case.snapshot("after-retry"), [0, 1])
    case.verify_commits([0, 1])
    case.verify_links(2)


def receipt(output):
    case = Case(output)
    before = case.snapshot("before")
    try:
        case.probe(TWO + "|prepare-work|plan|" + APPROVE + "|crash-work|never")
    except subprocess.CalledProcessError as error:
        assert error.returncode == 86
    else:
        raise AssertionError("Expected interruption after the first verified receipt")
    case.assert_refs(before, case.snapshot("interrupted"), [0])
    # A foreign plan or member must not consume a pending draft, even
    # when a real receipt is present in the same Git directory.
    fingerprint = snapshot(case.root)
    for defect in ("plan", "member"):
        profile = output / defect
        profile.mkdir()
        state = case.home / "session.json"
        (profile / state.name).write_bytes(state.read_bytes())
        run = read(case.run)
        target = run["targets"][0]
        if defect == "plan":
            target["planId"] = "0" * len(target["planId"])
        else:
            target["draft"]["location"]["memberId"] = run["targets"][1]["draft"]["location"]["memberId"]
        (profile / case.run.name).write_text(json.dumps(run))
        launch(PROBE, case.root, case.screens, profile,
               actions=f"start-{defect}|work|uncertain-{defect}|check-receipt|blocked-{defect}")
        result = case.screen("blocked-" + defect)
        assert result["workStates"] == ["uncertain", "pending"]
        assert not result["workExecute"] and not result["workCanReview"]
        assert read(profile / state.name)["drafts"] == read(state)["drafts"]
        assert snapshot(case.root) == fingerprint

    # Verification doesn't move HEAD. Preserve the filtered selection in
    # both the original log and a sibling worktree's log.
    for tab, name in ((3, "sibling"), (0, "original")):
        browsing = output / name
        browsing.mkdir()
        for source in (case.run, case.home / "session.json"):
            (browsing / source.name).write_bytes(source.read_bytes())
        launch(PROBE, case.root, case.screens, browsing,
               actions=f"before-{name}|tab {tab}|opened-{name}|cue-pick 2|cursor-{name}|find guide|filtered-{name}|"
                       f"multi 0,1|reading-{name}|work|interrupted-{name}|check-receipt|"
                       f"recovered-{name}|close-work|after-{name}")
        reading = case.screen("reading-" + name)
        assert reading["selectedRows"] == [0, 1] and reading["query"] == "guide"
        assert case.screen("recovered-" + name)["workStates"] == ["succeeded", "pending"]
        for key in ("mgrTabs", "mgrTarget", "query", "selectedRows", "rows", "message", "files"):
            assert reading[key] == case.screen("after-" + name)[key], key
        saved = read(browsing / "session.json")
        assert saved["visits"][0]["selection"] == case.screen("cursor-" + name)["rows"][2]["sha"]
        assert snapshot(case.root) == fingerprint

    case.untouched("start|close-tab|three|close-tab|two|close-tab|one|close-tab|empty|"
                   "work|uncertain|check-receipt|verified|close-work|closed")
    assert case.screen("uncertain")["workVerify"]
    assert case.screen("verified")["workStates"] == ["succeeded", "pending"]
    assert not case.screen("verified")["workExecute"]
    case.untouched("restart|work|pending|close-work|finished")
    assert case.screen("pending")["workCanOpenTab"]
    for step in ("empty", "closed", "restart", "finished"):
        row = case.screen(step)
        assert row["mgrTabs"] == [] and not row["rows"], step
        assert row["mgrTarget"] == str(case.tree(1)), step
        assert row["files"] == ["route notes.md"] and row["message"] == "List night sky events"
    saved = read(case.home / "session.json")
    assert saved["space"] == [] and len(saved["drafts"]) == 1
    assert saved["drafts"][0] == read(case.run)["targets"][1]["draft"]


if __name__ == "__main__":
    root = qa_output()
    root.mkdir(parents=True, exist_ok=False)
    pending(root / "pending")
    partial(root / "partial")
    receipt(root / "receipt")
    print("Verified closed-tab review, changed and missing drafts, remaining-only retry and empty-tab receipt recovery.")
