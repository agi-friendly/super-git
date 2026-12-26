"""Save discovery roots on a private copy of a closed Spaces profile."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import time

from dogfood import qa_output
from manager_fixture import TABS, build_family, create
from verify import APP, PROBE, read
from verify_locate import snapshot
from verify_polish_upgrade import MESSAGE, NAMES, seed_previous


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    previous = os.environ.get("SUPER_GIT_SPACES_PROBE")
    if previous is not None:
        binary = Path(previous)
        if not binary.is_absolute() or not binary.is_file() or binary.is_symlink() or binary.samefile(PROBE):
            raise SystemExit("Supply an absolute path to a separate, trusted Spaces Probe.")

    root, screens = output / "repos", output / "screens"
    old, current = output / "spaces", output / "discovery"
    screens.mkdir()
    expected = create(root)
    # Keep one discoverable family out of the old catalog. Saving only the
    # parent folders must never silently add a new checkout or tab.
    build_family(root / "north/weather", root / "north/Weather Review", "feature/rain", "rain garden")
    before = snapshot(root)
    folders = [expected[name]["path"] for name in TABS]
    target = folders[0]
    groups = [[folders[2], folders[4], target], [folders[3], folders[4]]]
    cursors = [expected[TABS[2]]["commits"][2]["sha"], expected[TABS[3]]["commits"][1]["sha"]]
    favorites = [target, folders[4]]
    roots = [str(root / name) for name in ("north", "south")]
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
        assert snapshot(root) == before, "A checkout changed while opening or scanning the profile"
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    def check_space(name, index):
        row = screen(name)
        assert row["mgrFavorites"] == favorites and row["mgrNames"] == NAMES, name
        assert row["mgrGroups"] == groups and row["mgrTabs"] == groups[index], name
        assert row["mgrActive"] == NAMES[index] and row["mgrTab"] == 0, name
        assert row["mgrTarget"] == target and row["mgrOutside"] == (index == 1), name
        assert row["files"] == row["working"] == ["draft.txt"] and row["message"] == MESSAGE, name
        assert row["sha"].endswith(cursors[index]), name

    if previous is None:
        # The earlier manager schema gained an optional array of main
        # worktree paths in Spaces. Use Git-derived IDs in both modes.
        seed_previous(root, old, groups, cursors, target)
        session = read(old / "session.json")
        session["manager"]["favorites"] = favorites
        (old / "session.json").write_text(json.dumps(session) + "\n")
    else:
        launch(old, "empty|manager|blank|m-add north/atlas;south/atlas;별빛 정원|added|m-dismiss|registered|"
               "m-star north/atlas|north-star|m-star 별빛 정원|stars|m-open south/atlas|single", binary)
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
    assert manager["favorites"] == favorites and [s["paths"] for s in manager["spaces"]] == groups
    assert {entry["location"]["path"] for entry in manager["entries"]} == set(folders)
    assert original["target"]["path"] == target and original["space"] == groups[0]
    preserved = snapshot(old)
    # Copy only the closed profile, leaving the original absolute worktree
    # locations and linked Git pointers intact for both versions.
    ignore_lock = shutil.ignore_patterns("session.lock")
    shutil.copytree(old, current, ignore=ignore_lock)
    assert cursors[0] in launch(current, "", APP)
    launch(current, "restored|manager|catalog|m-add north;south|parents|m-scan|preview|"
           "m-save-root|saved|m-work|work|quick 1|away")
    assert not screen("catalog")["mgrRoots"]
    assert screen("saved")["mgrRoots"] == roots
    check_space("restored", 0)
    check_space("work", 0)
    check_space("away", 1)
    assert cursors[1] in launch(current, "", APP)
    launch(current, "resumed|manager|reopened|m-browse favorites|starred|m-work|done|quick 0|back")
    assert screen("reopened")["mgrRoots"] == roots
    assert screen("starred")["mgrFavorites"] == favorites
    check_space("resumed", 1)
    check_space("back", 0)
    updated = read(current / "session.json")
    for key in ("target", "drafts", "space"):
        assert updated[key] == original[key], key
    for key in ("favorites", "spaces", "active", "viewing"):
        assert updated["manager"][key] == manager[key], key
    entries = updated["manager"]["entries"]
    assert len(entries) == len(manager["entries"]) and all(row in entries for row in manager["entries"])
    assert not (current / "work-run.json").exists() and not (current / "fetch.json").exists()

    # An old writer could discard discovery data. Exercise rollback on a
    # second copy of the preserved input, never on the upgraded profile.
    if previous is not None:
        rollback = output / "rollback"
        shutil.copytree(old, rollback, ignore=ignore_lock)
        launch(rollback, "rollback|quick 1|rollback-night", binary)
        check_space("rollback", 0)
        check_space("rollback-night", 1)
    assert snapshot(old) == preserved and snapshot(root) == before
    result = dict(previous_probe=previous is not None, rollback_reopened=previous is not None,
                  spaces=NAMES, selected=cursors, favorite_count=len(favorites), roots=len(roots),
                  catalog_entries=len(entries), original_unchanged=True, checkout_entries=len(before))
    (output / "upgrade.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified root-only registration, copied spaces, favorites, pin, working draft, cursors and unchanged originals.")


if __name__ == "__main__":
    run(qa_output())
