"""Open a private copy of the previous trial's state without moving any Git roots."""

import json
import os
from pathlib import Path
import shutil

from dogfood import qa_output
from fixture import git
import trial_fixture
from verify import APP, PROBE, launch, read
from verify_commit import invoke
from verify_locate import snapshot


MAIN = "Check the ferry departure"
LINKED = "Review the evening route"
RECORDS = ("linked-work.json", "review-checkpoints.json")


def seed_drafts(root, session):
    # The previous UI can be supplied for a cross-build test. Otherwise
    # recreate its exact draft shape from the real reader and checked-out HEADs.
    saved = read(session)
    drafts = []
    for name, message in (("atlas", MAIN), ("Atlas Review", LINKED)):
        request = dict(path=str(root / name), include_changes=True, metadata_only=True)
        page = invoke(root / ".home", "desktop-reader", request)["data"]
        mixed, = [row for row in page["changes"] if row["path"] == "draft.txt"]
        assert mixed["index"] == "A" and mixed["worktree"] == "M"
        selected = {key: value for key, value in mixed.items() if value is not None}
        draft = dict(location=trial_fixture.location(page), head=page["head"], message=message, files=[selected])
        if name == "atlas":
            draft["workingOverrides"] = ["draft.txt"]
        else:
            saved["target"] = draft["location"]
            saved["visits"].append(dict(location=draft["location"], selection=page["head"]))
        drafts.append(draft)
    saved.update(drafts=drafts, treeLayout=True)
    session.write_text(json.dumps(saved))


def drafts(saved):
    return {Path(d["location"]["path"]).name: d for d in saved["drafts"]}


def check_restored(screen, selected, message):
    assert screen["refScope"] == "all" and screen["actualBranch"] == "develop"
    assert screen["sha"].endswith(selected) and screen["jump"]
    assert screen["checkExample"] and screen["checkState"] == "new" and screen["newCount"] == 4
    assert "Atlas Review" in screen["target"] and "review" in screen["target"]
    assert screen["message"] == message and screen["files"] == ["draft.txt"]
    assert screen["working"] == [] and screen["editable"] and screen["tree"]
    assert len(screen["tabs"]) == len(trial_fixture.TABS)


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    profile, screens = output / "previous", output / "screens"
    root, old = profile / "repos", profile / "state"
    screens.mkdir()
    trial_fixture.ensure(profile, APP.parent)
    initial = snapshot(root)
    selected = git(root / "atlas", "rev-parse", "refs/remotes/origin/main").decode().strip()
    previous = os.environ.get("SUPER_GIT_OLD_PROBE")
    if previous is not None:
        binary = Path(previous)
        if not binary.is_absolute() or not binary.is_file() or binary.is_symlink() or binary.samefile(PROBE):
            raise SystemExit("Supply an absolute path to a separately built, trusted previous Probe.")
        launch(binary, root, screens, old, actions=(
            f"start|type {MAIN}|main|pick 0|picked|working 0|working|tab 2|linked|pin|pinned|"
            f"type {LINKED}|typed|pick 0|staged|tree|layout|tab 0|previous"))
        check_restored(read(screens / "previous.json"), selected, LINKED)
    else:
        seed_drafts(root, old / "session.json")

    original = read(old / "session.json")
    assert "manager" not in original and original["target"]["path"] == str(root / "Atlas Review")
    assert original["space"] == [str(root / name) for name in trial_fixture.TABS]
    expected = drafts(original)
    assert len(original["drafts"]) == len(expected) == 2
    assert expected["atlas"]["workingOverrides"] == ["draft.txt"]
    assert expected["atlas"]["message"] == MAIN and expected["Atlas Review"]["message"] == LINKED
    a, b = (expected[name]["location"] for name in ("atlas", "Atlas Review"))
    assert a["family"] == b["family"] and a["instance"] == b["instance"] and a["gitDir"] != b["gitDir"]
    assert snapshot(root) == initial

    # Only copy a closed state directory. Linked worktree pointers and the
    # checkout identities recorded by the older app remain valid in place.
    untouched = snapshot(profile)
    current = output / "manager"
    shutil.copytree(old, current, ignore=shutil.ignore_patterns("session.lock"))
    assert selected in launch(APP, root, screens, current)
    launch(PROBE, root, screens, current, actions="restored")
    check_restored(read(screens / "restored.json"), selected, LINKED)
    restored = read(current / "session.json")
    for key in ("space", "target", "cues", "treeLayout", "refHistory"):
        assert restored[key] == original[key], key
    assert drafts(restored) == expected
    assert restored["visits"][0]["location"] == original["visits"][0]["location"]

    # A real edit must be retained by the new profile without leaking into
    # the other draft, even when both selected files have the same name.
    launch(PROBE, root, screens, current, actions="loaded|type !|edited")
    launch(PROBE, root, screens, current, actions="resumed")
    check_restored(read(screens / "resumed.json"), selected, LINKED + "!")
    updated = read(current / "session.json")
    assert drafts(updated) == {"atlas": expected["atlas"],
                               "Atlas Review": dict(expected["Atlas Review"], message=LINKED + "!")}
    assert updated["target"] == original["target"] and updated["space"] == original["space"]
    for record in RECORDS:
        assert (old / record).read_bytes() == (current / record).read_bytes()

    # Rollback uses the preserved input. Never pass a newer state file
    # containing named spaces to an older encoder that could drop them.
    if previous is not None:
        rollback = output / "rollback"
        shutil.copytree(old, rollback, ignore=shutil.ignore_patterns("session.lock"))
        launch(binary, root, screens, rollback, actions="rollback")
        check_restored(read(screens / "rollback.json"), selected, LINKED)
    assert snapshot(profile) == untouched and snapshot(root) == initial
    result = dict(previous_probe=previous is not None, rollback_reopened=previous is not None,
                  selected=selected, drafts=len(expected), tabs=len(original["space"]),
                  original_unchanged=True, checkout_entries=len(initial))
    (output / "upgrade.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified prior tabs, two draft versions, pin, scoped selection, link, checkpoint and unchanged originals.")


if __name__ == "__main__":
    run(qa_output())
