"""Upgrade a copy of a closed Repo Manager profile. Never move its Git checkouts."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import time
from uuid import uuid4

from dogfood import qa_output
from manager_fixture import TABS, create
from trial_fixture import location
from verify import APP, PROBE, read
from verify_commit import invoke
from verify_locate import snapshot


MESSAGE = "Confirm the last bus"
NAMES = ["Harbor", "Night"]


def seed_previous(root, state, groups, cursors, target):
    # No archived build is required for a schema check. Identities and
    # the mixed-file selection still come from the actual Git readers.
    home = root / ".home"
    entries = []
    for name in TABS[::2]:
        rows = invoke(home, "desktop-catalog", dict(path=str(root / name)))["data"]["entries"]
        entries.extend(dict(location=location(row), main=row["main"], available=row["available"]) for row in rows)
    places = {row["location"]["path"]: row["location"] for row in entries}
    assert len(places) == len(TABS)
    request = dict(path=target, include_changes=True, metadata_only=True)
    page = invoke(home, "desktop-reader", request)["data"]
    mixed, = [row for row in page["changes"] if row["path"] == "draft.txt"]
    assert (mixed["index"], mixed["worktree"]) == ("A", "M")
    draft = dict(location=places[target], head=page["head"], message=MESSAGE,
                 files=[{key: value for key, value in mixed.items() if value is not None}],
                 workingOverrides=["draft.txt"])
    spaces = [dict(id=str(uuid4()).upper(), name=name, paths=paths, lastViewed=paths[0])
              for name, paths in zip(NAMES, groups)]
    visits = [dict(location=places[paths[0]], selection=sha) for paths, sha in zip(groups, cursors)]
    visits.append(dict(location=places[target], selection=page["head"]))
    manager = dict(version=1, entries=entries, spaces=spaces, active=spaces[0]["id"], viewing=groups[0][0])
    session = dict(target=places[target], visits=visits, drafts=[draft], space=groups[0], manager=manager)
    state.mkdir(mode=0o700)
    (state / "session.json").write_text(json.dumps(session) + "\n")


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    previous = os.environ.get("SUPER_GIT_MANAGER_PROBE")
    if previous is not None:
        binary = Path(previous)
        if not binary.is_absolute() or not binary.is_file() or binary.is_symlink() or binary.samefile(PROBE):
            raise SystemExit("Supply an absolute path to a separate, trusted v16 Probe.")

    root, screens = output / "repos", output / "screens"
    old, current = output / "previous", output / "polish"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    folders = [expected[name]["path"] for name in TABS]
    target = folders[0]
    # The two atlas folders share a label and branch, but only the northern
    # checkout is pinned and starred. The garden belongs to both spaces.
    groups = [[folders[2], folders[4], target], [folders[3], folders[4]]]
    cursors = [expected[TABS[2]]["commits"][2]["sha"], expected[TABS[3]]["commits"][1]["sha"]]
    home = str(root / ".home")

    def launch(state, actions, executable=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "FIXTURE": str(root),
            "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
        }
        result = subprocess.run([executable, "--check", "--workspace"], env=env, cwd=home, timeout=75,
                                check=True, stdout=subprocess.PIPE, text=True)
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    def check_space(name, index):
        row = screen(name)
        assert row["mgrNames"] == NAMES and row["mgrGroups"] == groups, name
        assert row["mgrActive"] == NAMES[index] and row["mgrTabs"] == groups[index], name
        assert row["mgrTarget"] == target and row["mgrOutside"] == (index == 1), name
        assert row["message"] == MESSAGE and row["files"] == row["working"] == ["draft.txt"], name
        assert row["mgrTab"] == 0 and row["sha"].endswith(cursors[index]), name

    if previous is None:
        seed_previous(root, old, groups, cursors, target)
    else:
        launch(old, "empty|manager|blank|m-add north/atlas;south/atlas;별빛 정원|added|m-open south/atlas|single", binary)
        launch(old, "start|manager|choose|m-check 별빛 정원|shared|m-check north/atlas|north|"
               "m-as|create|m-name Harbor|named|m-apply|harbor|tab 2|primary|pin|pinned|"
               f"type {MESSAGE}|typed|pick 0|picked|working 0|working|tab 0|south|cue-pick 2|reading", binary)
        launch(old, "continue|manager|spaces|m-plus|new|m-name Night|night-name|m-find hotfix/tide|found|"
               "m-check south/Atlas Review|linked|m-find 별빛|garden|m-check 별빛 정원|both|"
               "m-apply|night|cue-pick 1|night-older|quick 0|prior", binary)
        check_space("night-older", 1)
        check_space("prior", 0)

    original = read(old / "session.json")
    manager = original["manager"]
    assert manager["version"] == 1 and "favorites" not in manager
    assert [space["paths"] for space in manager["spaces"]] == groups
    assert original["target"]["path"] == target and original["space"] == groups[0]
    assert snapshot(root) == before
    preserved = snapshot(old)

    # Quit each process before copying its state. Reusing the same physical
    # Git directories keeps linked pointers, common IDs and instances valid.
    shutil.copytree(old, current, ignore=shutil.ignore_patterns("session.lock"))
    assert cursors[0] in launch(current, "", APP)
    launch(current, "restored|manager|manager|m-browse all|all|m-star north/atlas|starred|"
           "m-browse favorites|favorites|m-work|closed|quick 1|away")
    check_space("restored", 0)
    check_space("away", 1)
    assert not screen("all")["mgrFavorites"]
    assert screen("favorites")["mgrFavorites"] == [target]
    assert target in screen("favorites")["mgrVisible"] and folders[2] not in screen("favorites")["mgrVisible"]
    assert cursors[1] in launch(current, "", APP)
    launch(current, "resumed|manager|again|m-browse favorites|saved|m-browse all|catalog|m-work|done|quick 0|back")
    check_space("resumed", 1)
    check_space("back", 0)
    assert screen("saved")["mgrFavorites"] == [target] and target in screen("saved")["mgrVisible"]
    assert {target, folders[2]} <= set(screen("catalog")["mgrVisible"])
    updated = read(current / "session.json")
    assert updated["drafts"] == original["drafts"] and updated["target"] == original["target"]
    assert updated["manager"]["spaces"] == manager["spaces"]
    for key in ("active", "viewing"):
        assert updated["manager"][key] == manager[key]
    for entry in manager["entries"]:
        assert entry["location"] in [row["location"] for row in updated["manager"]["entries"]]

    # The previous encoder never receives a newer profile containing stars.
    # Reopen a second copy of the intact v16 state to exercise rollback.
    if previous is not None:
        rollback = output / "rollback"
        shutil.copytree(old, rollback, ignore=shutil.ignore_patterns("session.lock"))
        launch(rollback, "rollback|quick 1|rollback-night", binary)
        check_space("rollback", 0)
        check_space("rollback-night", 1)
    assert snapshot(old) == preserved and snapshot(root) == before
    result = dict(previous_probe=previous is not None, rollback_reopened=previous is not None,
                  spaces=NAMES, selected=cursors, favorite_count=1, original_unchanged=True,
                  checkout_entries=len(before), profile_entries=len(preserved))
    (output / "upgrade.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified both spaces, shared member, pinned working version, selected commits and favorite across restart.")


if __name__ == "__main__":
    run(qa_output())
