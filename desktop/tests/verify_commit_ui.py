"""Exercise the commit sheet from native controls in a disposable Repo Space."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
import time

import fixture
from verify import APP, PROBE, launch, read, snapshot


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    fixture.create(root)
    evidence = output / "screens"
    evidence.mkdir()
    state = output / "state"
    tabs = ("atlas", "comet", "Atlas Review", "Atlas Notes")
    target = root / "Atlas Review"
    message = "Add an evening walk\n\n항구를 따라 걷는 산책 경로를 추가합니다."
    typed = message.replace("\n", "\\n")
    parent = fixture.git(target, "rev-parse", "HEAD").decode().strip()
    expected_tree = fixture.git(target, "write-tree").decode().strip()
    before = snapshot(root, output / "before.json")

    def probe(actions):
        launch(PROBE, root, evidence, state, actions=actions, tabs=tabs)

    def screen(name):
        return read(evidence / (name + ".json"))

    # Keep a different draft for the main checkout, then remove an unused
    # tab, add a folder and pin a linked checkout. No Git action is implied.
    probe("start|type Save this separate draft|first|space-picker|space|3|removed|"
          "add-folder|discovered|4|chosen|apply-tabs|configured|tab 2|linked|pin|pinned|"
          "type " + typed + "|message|pick 0|partial|review|blocked|cancel|closed|"
          "staged|selected|tab 1|other|pair|combined|review|staged|unstaged|unstaged|"
          "staged-diff|review|ack|armed|cancel|cancelled")
    assert screen("configured")["tabs"] == [*tabs[:3], "empty"]
    assert screen("configured")["message"] == "Save this separate draft"
    assert screen("pinned")["message"] == ""
    assert not screen("blocked")["acknowledge"] and not screen("blocked")["confirm"]
    assert "exactly the staged paths" in screen("blocked")["review"]
    assert screen("selected")["files"] == ["draft.txt", "route notes.md"]
    assert not screen("staged")["confirm"] and screen("staged")["acknowledge"]
    assert "Evening walk: start" in screen("staged")["diff"]
    assert "last bus" not in screen("staged")["diff"]
    assert "last bus" in screen("unstaged")["diff"]
    assert screen("armed")["confirm"]
    assert screen("cancelled")["combined"] and screen("cancelled")["message"] == message
    assert snapshot(root, output / "after-cancel.json") == before

    # Pause only the hidden test window while a separate writer changes a
    # tracked file without changing its porcelain status. No global events.
    status = fixture.git(target, "status", "--porcelain=v1", "-z")
    with ThreadPoolExecutor(max_workers=1) as pool:
        attempt = pool.submit(probe, "resume|review|second|ack|waiting|after-drift|expired|cancel|retained")
        until = time.monotonic() + 12
        while not (evidence / "waiting.json").is_file():
            if attempt.done():
                attempt.result()
            if time.monotonic() > until:
                raise TimeoutError("Commit sheet did not reach confirmation.")
            time.sleep(0.02)
        with (target / "draft.txt").open("ab") as file:
            file.write(b"Check the ferry timetable too.\n")
        assert fixture.git(target, "status", "--porcelain=v1", "-z") == status
        changed = snapshot(root, output / "changed.json")
        (evidence / "continue").touch()
        attempt.result()
    assert "expired" in screen("expired")["review"]
    assert not screen("expired")["confirm"] and not screen("expired")["acknowledge"]
    assert screen("retained")["message"] == message
    assert snapshot(root, output / "after-expiry.json") == changed

    # The checkout is deliberately different from the active log. Establish
    # a fresh review, compare both patches, then confirm once.
    probe("resumed|pair|both|review|fresh|unstaged|remaining|staged-diff|included|"
          "ack|approved|commit|committed|target|new-tip")
    assert screen("resumed")["tabs"] == screen("configured")["tabs"]
    assert "ferry timetable" in screen("remaining")["diff"]
    assert "ferry timetable" not in screen("included")["diff"]
    result = screen("committed")
    assert result["combined"] and result["viewing"] == screen("both")["viewing"]
    assert result["sha"] == screen("both")["sha"]
    assert "Atlas Review" in result["target"] and "Committed locally" in result["notice"]
    assert result["files"] == [] and result["message"] == ""
    git_dir = Path(fixture.git(target, "rev-parse", "--absolute-git-dir").decode().strip())
    saved = read(state / "session.json")
    assert len(saved["drafts"]) == 1 and saved["drafts"][0]["message"] == "Save this separate draft"
    receipt = saved["lastCommit"]
    commit = fixture.git(target, "rev-parse", "HEAD").decode().strip()
    assert commit == receipt["commit"] and commit != parent
    assert receipt["parent"] == parent and receipt["tree"] == expected_tree
    record = read(git_dir / "super-git-commits" / (receipt["planId"] + ".json"))
    record["planId"] = record.pop("plan_id")
    assert receipt == record
    assert fixture.git(target, "show", "-s", "--format=%T %P", "HEAD").decode().strip() == f"{expected_tree} {parent}"
    assert fixture.git(target, "cat-file", "commit", commit).split(b"\n\n", 1)[1] == (message + "\n").encode()
    assert fixture.git(target, "show", "HEAD:draft.txt") == b"Evening walk: start at the station.\n"
    assert fixture.git(target, "status", "--porcelain=v1", "-z") == b" M draft.txt\0 M guide.md\0?? local.txt\0"
    assert screen("new-tip")["sha"].endswith(commit)
    assert commit in launch(APP, root, evidence, state, tabs=tabs)
    probe("restarted|tab 0|browse-main|pin|original")
    assert screen("restarted")["sha"].endswith(commit)
    assert screen("original")["message"] == "Save this separate draft"

    # The review ref is shared by its family. Only that line may change.
    after = snapshot(root, output / "after.json")
    for name in ("atlas", "Atlas Review", "Atlas Notes"):
        old = f"refs/heads/review {parent} "
        assert changed[name]["refs"].count(old) == 1
        changed[name]["refs"] = changed[name]["refs"].replace(old, f"refs/heads/review {commit} ")
    assert changed == after
    (output / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
    print(f"Verified native review, cancellation, stale review refusal, exact commit {commit} and restart.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_commit_ui.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
