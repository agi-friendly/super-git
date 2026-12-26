"""Exercise independent approvals, partial success, recovery and link-only retries."""

from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
import json
from pathlib import Path
import subprocess
import sys
import time

import fixture
from fixture import git
from verify import APP, PROBE, launch, read
from verify_locate import snapshot as fingerprint
from verify_selective import entries, staged


TABS = ("Atlas Review", "comet", "beacon", "atlas")
NAMES = fixture.TREES + ("beacon",)
MESSAGES = ("Map the evening walk", "List night sky events", "Publish the ferry schedule")
FILES = ("draft.txt", "route notes.md", "draft.txt")
DRAFTS = ("first|type Map the evening walk|typed-a|pick 0|a|"
          "tab 1|other|pin|pinned-b|type List night sky events|typed-b|pick 1|b")
TWO = DRAFTS + "|work|new|work-name Harbor guide|named|choose 0|choose-a|choose 1|selected"
APPROVE = ("review-target|review-a|approve|approved-a|"
           "review-target|review-b|approve|approved-b")


class Case:
    def __init__(self, output):
        output.mkdir(parents=True, exist_ok=False)
        self.out = output
        self.root = output / "repos"
        fixture.create(self.root, work=True)
        self.home = output / "state"
        self.screens = output / "screens"
        self.screens.mkdir()
        self.run = self.home / "work-run.json"
        self.links = self.home / "linked-work.json"
        self.parents = [self.head(i) for i in range(3)]

    def tree(self, index):
        return self.root / TABS[index]

    def head(self, index):
        return git(self.tree(index), "rev-parse", "HEAD").decode().strip()

    def probe(self, actions):
        return launch(PROBE, self.root, self.screens, self.home, actions=actions, tabs=TABS)

    def check(self):
        launch(APP, self.root, self.screens, self.home, tabs=TABS)

    def screen(self, name):
        return read(self.screens / (name + ".json"))

    def snapshot(self, name):
        data = {n: fixture.snapshot(self.root / n) for n in NAMES}
        (self.out / (name + ".json")).write_text(json.dumps(data, indent=2, sort_keys=True) + "\n")
        return data

    def untouched(self, actions):
        before = fingerprint(self.root)
        self.probe(actions)
        assert fingerprint(self.root) == before, "read-only action changed a checkout"

    def assert_refs(self, before, after, advanced):
        expected = deepcopy(before)
        for i in advanced:
            prefix = "refs/heads/" + ("review" if i == 0 else "main") + " "
            for name in (("atlas", "Atlas Review", "Atlas Notes") if i == 0 else (TABS[i],)):
                refs = expected[name]["refs"]
                assert refs.count(prefix + self.parents[i]) == 1
                expected[name]["refs"] = refs.replace(prefix + self.parents[i], prefix + self.head(i))
        assert expected == after

    def verify_commits(self, indices, shared=None):
        for i in indices:
            tree = self.tree(i)
            expected = entries(tree, self.parents[i])
            expected[FILES[i]] = entries(tree)[FILES[i]]
            assert entries(tree, "HEAD") == expected
            assert git(tree, "show", "-s", "--format=%P", "HEAD").decode().strip() == self.parents[i]
            message = git(tree, "cat-file", "commit", "HEAD").split(b"\n\n", 1)[1].decode()
            assert message == (shared or MESSAGES[i]) + "\n"
            assert staged(tree) == (["draft.txt"] if i == 1 else ["route notes.md"])

    def verify_links(self, count):
        run = read(self.run)
        group, = read(self.links)["groups"]
        assert group["id"] == run["id"] and group["name"] == run["name"]
        assert run["linkedCount"] == count == len(group["commits"])
        for i, end in enumerate(group["commits"]):
            record = run["targets"][i]
            assert record["status"] == "succeeded"
            assert end["sha"] == self.head(i) == record["receipt"]["commit"]
            assert end["location"] == record["draft"]["location"]
            assert Path(end["location"]["path"]).name == TABS[i]

    def intervene(self, actions, edit):
        with ThreadPoolExecutor(max_workers=1) as pool:
            attempt = pool.submit(self.probe, actions)
            until = time.monotonic() + 18
            while not (self.screens / "ready.json").is_file():
                if attempt.done():
                    attempt.result()
                if time.monotonic() > until:
                    raise TimeoutError("Expected the approved work snapshot")
                time.sleep(0.02)
            edit()
            (self.screens / "continue").touch()
            attempt.result()


def success(output):
    case = Case(output)
    before = case.snapshot("before")
    # The first choice has both an indexed version and later edits.
    case.untouched(TWO + "|prepare-work|prepared|review-target|review|inspect-working|"
                   "working|cancel-review|cancelled|ask-end|confirm-end|keep-work|kept|"
                   "close-work|back")
    assert "last bus" not in case.screen("review")["workDiff"]
    assert "last bus" in case.screen("working")["workDiff"]
    assert not case.screen("cancelled")["workExecute"]
    assert case.screen("kept")["workStates"] == ["pending", "pending"]
    case.probe("return|work|resume|" + APPROVE + "|execute-work|complete|work-links|"
               "linked|member 0|selected-first|open-member|first-result|jump|second-result")
    case.assert_refs(before, case.snapshot("after"), [0, 1])
    case.verify_commits([0, 1])
    case.verify_links(2)
    assert case.screen("first-result")["sha"].endswith(case.head(0))
    assert case.screen("second-result")["sha"].endswith(case.head(1))
    assert case.screen("first-result")["target"] == "comet    ·    main"
    assert case.screen("complete")["workStates"] == ["succeeded", "succeeded"]
    case.untouched("restart|work|saved|target-row 0|already-done|close-work|closed")
    assert not case.screen("already-done")["workCanReview"] and not case.screen("saved")["workExecute"]
    return [case.head(i) for i in range(2)]


def partial(output):
    case = Case(output)
    before = case.snapshot("before")
    case.untouched(DRAFTS + "|tab 2|third|pin|pinned-c|type Publish the ferry schedule|typed-c|pick 0|c|"
                   "tab 3|sibling|pin|sibling-target|type Keep this independent draft|independent|pick 0|duplicate|"
                   "work|new|work-name Night routes|named|choose 0|one|choose 1|two|choose 2|three|"
                   "prepare-work|prepared|review-target|first-review|approve|first-approval|"
                   "review-target|second-review|cancel-review|cancelled|close-work|closed")
    assert case.screen("one")["workChoices"] == [True, True, True, False]
    assert case.screen("first-approval")["workStates"] == ["approved", "pending", "pending"]
    assert not case.screen("cancelled")["workExecute"]
    assert [t["status"] for t in read(case.run)["targets"]] == ["pending"] * 3
    assert case.snapshot("after-review") == before
    work_id = read(case.run)["id"]
    case.check()

    def drift():
        # Change only the staged blob of C, preserving both status letters.
        draft = case.tree(2) / "draft.txt"
        working = draft.read_bytes()
        old = git(case.tree(2), "status", "--porcelain=v1", "-z")
        draft.write_bytes(b"Updated ferry schedule after approval.\n")
        git(case.tree(2), "add", "--", "draft.txt")
        draft.write_bytes(working)
        assert git(case.tree(2), "status", "--porcelain=v1", "-z") == old
        case.snapshot("after-external-edit")

    case.intervene("restart|work|reset|" + APPROVE + "|review-target|review-c|approve|ready|execute-after-change|partial", drift)
    assert case.screen("reset")["workStates"] == ["pending"] * 3
    assert case.screen("ready")["workExecute"] and case.screen("ready")["workStates"] == ["approved"] * 3
    assert case.screen("partial")["workStates"] == ["succeeded", "succeeded", "failed"]
    assert not case.screen("partial")["workExecute"]
    changed = read(output / "after-external-edit.json")
    case.assert_refs(changed, case.snapshot("after-partial"), [0, 1])
    case.verify_commits([0, 1])
    case.verify_links(2)
    previous = [case.head(0), case.head(1)]
    logs = {name: git(case.tree(i), "reflog", "show", "--format=%H") for i, name in enumerate(TABS[:2])}
    case.probe("resume|work|resumed|target-row 0|locked|target-row 2|retry|review-target|fresh|"
               "approve|retry-ready|execute-work|complete|work-links|group|close-links|after")
    assert case.screen("resumed")["workID"] == work_id
    assert not case.screen("locked")["workCanReview"]
    assert "Updated ferry schedule after approval." in case.screen("fresh")["workDiff"]
    assert case.screen("retry-ready")["workStates"] == ["succeeded", "succeeded", "approved"]
    assert case.screen("complete")["workStates"] == ["succeeded"] * 3
    assert case.screen("after")["message"] == "Keep this independent draft"
    assert case.screen("group")["memberStates"] == ["Available"] * 3
    assert [case.head(0), case.head(1)] == previous
    for i, name in enumerate(TABS[:2]):
        assert logs[name] == git(case.tree(i), "reflog", "show", "--format=%H")
    case.verify_commits(range(3))
    case.verify_links(3)
    case.assert_refs(changed, case.snapshot("after"), [0, 1, 2])
    assert read(case.run)["id"] == work_id
    return [case.head(i) for i in range(3)]


def interrupted(output):
    case = Case(output)
    before = case.snapshot("before")
    try:
        case.probe(TWO + "|prepare-work|prepared|" + APPROVE + "|crash-work|never")
    except subprocess.CalledProcessError as error:
        assert error.returncode == 86, error
    else:
        raise AssertionError("The fixture probe must stop immediately after the first receipt")
    run = read(case.run)
    assert [t["status"] for t in run["targets"]] == ["executing", "pending"]
    case.assert_refs(before, case.snapshot("after-loss"), [0])
    case.verify_commits([0])
    assert not case.links.exists()

    # Temporarily isolate the binding to ensure a missing proof never permits
    # a retry or a link, even though a plausible new HEAD exists.
    target = run["targets"][0]
    directory = Path(target["draft"]["location"]["gitDir"]) / "super-git-commits"
    proof = directory / (target["planId"] + ".binding")
    isolated = output / "isolated-binding"
    proof.rename(isolated)
    case.untouched("interrupt|work|uncertain|check-receipt|no-proof|ask-end|archive-check|keep-work|preserved|target-row 1|blocked|close-work|no-retry")
    assert case.screen("uncertain")["workStates"] == ["uncertain", "pending"]
    assert not case.screen("uncertain")["workNew"] and case.screen("uncertain")["workVerify"]
    assert not case.screen("no-proof")["workExecute"] and not case.screen("blocked")["workCanReview"]
    assert not case.links.exists()
    isolated.rename(proof)
    case.untouched("reopened|work|check|check-receipt|verified|close-work|closed")
    assert case.screen("verified")["workStates"] == ["succeeded", "pending"]
    assert not case.screen("verified")["workExecute"]
    case.probe("return|work|left|review-target|fresh|approve|ready|execute-work|done")
    case.assert_refs(before, case.snapshot("after"), [0, 1])
    case.verify_commits([0, 1])
    case.verify_links(2)
    return [case.head(i) for i in range(2)]


def link_failure(output):
    case = Case(output)
    original = case.snapshot("before")
    shared = "Publish the night guide"
    case.intervene(TWO + "|shared " + shared + "|override|prepare-work|prepared|" +
                   APPROVE + "|target-row 1|ready|execute-after-change|link-failed", case.links.mkdir)
    assert case.screen("link-failed")["workStates"] == ["succeeded"] * 2
    assert case.screen("link-failed")["workRetryLink"] and not case.screen("link-failed")["workExecute"]
    case.assert_refs(original, case.snapshot("commits"), [0, 1])
    case.verify_commits([0, 1], shared)
    case.links.rename(output / "blocked-path")
    case.untouched("restart|work|pending-links|retry-links|saved|close-work|clear|related|linked|close-links|after")
    case.verify_links(2)
    assert case.screen("saved")["workLinked"] == 2
    saved = read(case.home / "session.json")
    assert sorted(d["message"] for d in saved["drafts"]) == sorted(MESSAGES[:2])
    assert not any(d["files"] for d in saved["drafts"])
    case.untouched("return|work|complete|new-work|archived")
    assert not case.run.exists() and len(list(case.home.glob("work-*.json"))) == 1
    return [case.head(i) for i in range(2)]


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_work.py <new-output-directory>")
    root = Path(sys.argv[1]).resolve()
    root.mkdir(parents=True, exist_ok=False)
    result = {"success": success(root / "success"), "partial": partial(root / "partial"), "interrupted": interrupted(root / "interrupted"),
              "link_failure": link_failure(root / "link-failure")}
    (root / "results.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified partial success, fresh retry, crash recovery and link-only repair on six synthetic checkouts.")
