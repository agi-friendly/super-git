"""Use the native draft, folder and review controls on disposable Git checkouts."""

from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
import json
from pathlib import Path
import sys
import time

import fixture
from verify import APP, PROBE, launch, read, snapshot
from verify_selective import entries, staged


TABS = ("atlas", "comet", "Atlas Review", "Atlas Notes")
COAST = {"routes/coast/harbor.md", "routes/coast/pier.md"}
WORKING = COAST | {"guide.md"}
INCLUDED = WORKING | {"draft.txt"}
MESSAGE = "Plan the harbor walk\n\n항구 산책 경로를 추가합니다."


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    fixture.create(root, folders=True)
    evidence = output / "screens"
    evidence.mkdir()
    home = output / "state"
    target = root / "Atlas Review"
    other = root / "Atlas Notes"
    parent = fixture.git(target, "rev-parse", "HEAD").decode().strip()
    original = entries(target)
    before = snapshot(root, output / "before.json")

    def probe(actions):
        launch(PROBE, root, evidence, home, actions=actions, tabs=TABS)

    def screen(name):
        return read(evidence / (name + ".json"))

    # Plain checkbox picks, folder actions and switching versions are local
    # draft edits. A filter must not silently deselect a hidden mixed file.
    typed = MESSAGE.replace("\n", "\\n")
    probe("main|type Preserve this other draft|main-draft|tab 2|linked|pin|pinned|"
          "type " + typed + "|typed|pick 0|default|working 0|working|tree|tree|"
          "fold routes/coast|collapsed|folder routes/coast|folder|fold routes/coast|expanded|"
          "files harbor|filter|all-files|match-off|all-files|match-on|unfilter|unfiltered|"
          "all-files|all|all-files|none|flat|flat|pick 0|keep|pick 1|add|tree|folders|"
          "folder routes/coast|selected|tab 1|other|pair|combined|stage-review|stage|"
          "ack|stage-armed|cancel|cancelled")
    assert screen("default")["working"] == []
    assert screen("working")["working"] == ["draft.txt"]
    assert screen("tree")["visibleFiles"] - screen("collapsed")["visibleFiles"] == 2
    assert set(screen("folder")["files"]) == COAST | {"draft.txt"}
    assert set(screen("match-off")["files"]) == {"routes/coast/pier.md", "draft.txt"}
    assert set(screen("match-on")["files"]) == COAST | {"draft.txt"}
    assert screen("all")["all"] == 1 and len(screen("all")["files"]) == 7
    assert "draft.txt" in screen("all")["working"]
    assert screen("none")["files"] == [] and screen("none")["all"] == 0
    for name in ("selected", "other", "combined", "cancelled"):
        state = screen(name)
        assert set(state["files"]) == INCLUDED and set(state["working"]) == WORKING
        assert state["message"] == MESSAGE and state["tree"]
        assert state["stageEnabled"] and not state["commitEnabled"]
    assert screen("combined")["combined"]
    assert not screen("stage")["overwrite"] and not screen("stage")["confirm"]
    assert screen("stage-armed")["confirm"]
    assert "route notes.md" not in screen("stage")["diff"]
    assert snapshot(root, output / "cancelled.json") == before

    # Change an untracked selection after review. The original index and
    # every working file, including that newer edit, must survive refusal.
    with ThreadPoolExecutor(max_workers=1) as pool:
        attempt = pool.submit(probe, "resume|stage-review|previous|ack|waiting|after-drift|expired|cancel|retained")
        deadline = time.monotonic() + 12
        while not (evidence / "waiting.json").is_file():
            if attempt.done():
                attempt.result()
            if time.monotonic() > deadline:
                raise TimeoutError("Timed out waiting for the staging preview")
            time.sleep(0.02)
        (target / "routes/coast/pier.md").write_text("Reach the pier by the evening ferry.\n")
        changed = snapshot(root, output / "changed.json")
        (evidence / "continue").touch()
        attempt.result()
    assert "expired" in screen("expired")["review"]
    assert not screen("expired")["confirm"] and not screen("expired")["acknowledge"]
    assert snapshot(root, output / "after-expiry.json") == changed
    assert screen("retained")["message"] == MESSAGE

    probe("resumed|pair|both|stage-review|fresh|ack|approved-stage|stage-apply|staged|"
          "review|commit-review|unstaged|excluded|cancel|kept")
    assert screen("resumed")["tree"] and set(screen("resumed")["working"]) == WORKING
    assert "evening ferry" in screen("fresh")["diff"]
    assert screen("staged")["commitEnabled"] and not screen("staged")["stageEnabled"]
    assert set(screen("staged")["files"]) == INCLUDED and not screen("staged")["working"]
    assert screen("staged")["combined"] and screen("staged")["sha"] == screen("both")["sha"]
    assert screen("staged")["message"] == MESSAGE
    assert "last bus" not in screen("commit-review")["diff"]
    assert "last bus" in screen("excluded")["diff"]
    assert "route notes.md" not in screen("commit-review")["diff"]
    staged_state = snapshot(root, output / "after-stage.json")
    allowed = deepcopy(changed)
    for field in ("index", "staged"):
        assert allowed[target.name][field] != staged_state[target.name][field]
        allowed[target.name][field] = staged_state[target.name][field]
    assert allowed == staged_state
    expected = original.copy()
    for path in WORKING:
        expected[path] = ("100644", fixture.git(target, "hash-object", "--", path).decode().strip())
    assert entries(target) == expected
    assert set(staged(target)) == INCLUDED | {"route notes.md"}

    # A new process must retain the staged picks but require fresh approval.
    probe("ready|pair|both-again|review|included|ack|approved-commit|commit|committed|target|tip")
    assert screen("ready")["commitEnabled"] and set(screen("ready")["files"]) == INCLUDED
    assert screen("committed")["combined"] and screen("committed")["sha"] == screen("both-again")["sha"]
    commit = fixture.git(target, "rev-parse", "HEAD").decode().strip()
    assert commit != parent and screen("tip")["sha"].endswith(commit)
    assert fixture.git(target, "show", "-s", "--format=%P", "HEAD").decode().strip() == parent
    assert fixture.git(target, "cat-file", "commit", commit).split(b"\n\n", 1)[1] == (MESSAGE + "\n").encode()
    tree = entries(target, parent)
    tree.update({p: expected[p] for p in INCLUDED})
    assert entries(target, commit) == tree
    assert staged(target) == ["route notes.md"]
    assert entries(target) == expected
    assert b"last bus" in (target / "draft.txt").read_bytes()
    assert b"last bus" not in fixture.git(target, "show", "HEAD:draft.txt")
    after = snapshot(root, output / "after-commit.json")
    allowed = deepcopy(staged_state)
    for name in ("atlas", "Atlas Review", "Atlas Notes"):
        ref = "refs/heads/review "
        allowed[name]["refs"] = allowed[name]["refs"].replace(ref + parent, ref + commit)
    assert after == allowed
    assert commit in launch(APP, root, evidence, home, tabs=TABS)
    assert read(home / "session.json")["drafts"][0]["message"] == "Preserve this other draft"

    # Exercise the other version choice on a different checkout. Explicit
    # replacement is required even when the same path was restored on launch.
    probe("reopened|tab 3|notes|pin|next-target|flat|plain|pick 0|picked|working 0|replace-pick")
    probe("restore-pick|stage-review|replace-review|ack|need-replace|cancel|declined")
    assert screen("restore-pick")["working"] == ["draft.txt"]
    assert screen("need-replace")["overwrite"] and not screen("need-replace")["confirm"]
    assert snapshot(root, output / "declined.json") == after
    probe("resume-replace|stage-review|replacement|ack|checked|replace|permitted|stage-apply|replaced")
    assert screen("permitted")["confirm"] and "last bus" in screen("permitted")["diff"]
    assert fixture.git(other, "show", ":draft.txt") == (other / "draft.txt").read_bytes()
    final = snapshot(root, output / "after-replacement.json")
    for field in ("index", "staged"):
        assert after[other.name][field] != final[other.name][field]
        after[other.name][field] = final[other.name][field]
    assert after == final
    report = {"commit": commit, "parent": parent, "included": sorted(INCLUDED),
              "remaining_staged": staged(target), "working_paths": sorted(WORKING)}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified native tree, version choices, stale review, selective stage, partial commit and restart.", commit)


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_selective_ui.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
