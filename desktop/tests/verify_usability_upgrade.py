"""Check Manager path sorting on a private copy of a closed Log profile."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from manager_fixture import TABS, create
from verify import APP, PROBE, read
from verify_polish_upgrade import MESSAGE, NAMES, seed_previous


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    previous = os.environ.get("SUPER_GIT_LOG_PROBE")
    if previous is not None:
        binary = Path(previous)
        if not binary.is_absolute() or not binary.is_file() or binary.is_symlink() or binary.samefile(PROBE):
            raise SystemExit("Supply an absolute path to a separate, trusted Log Probe.")

    root, screens = output / "repos", output / "screens"
    old, current = output / "log", output / "usability"
    screens.mkdir()
    expected = create(root)
    # A real hidden checkout and a deliberately unchecked sibling must
    # remain distinct from the registered family when the view is sorted.
    checkout(root / "north/.hidden/quiet")
    before = snapshot(root)
    home = str(root / ".home")
    folders = [expected[name]["path"] for name in TABS]
    north, sibling, south, review, garden, _ = folders
    groups = [[south, garden, north], [review, garden]]
    favorites = [north, garden]
    roots = [str(root / name) for name in ("north", "south")]
    registered = set(folders) - {sibling}
    cursors = [expected[TABS[2]]["commits"][1]["sha"], expected[TABS[3]]["commits"][2]["sha"]]

    def launch(state, actions, executable=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "FIXTURE": str(root),
            "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
        }
        result = subprocess.run([executable, "--check", "--workspace"], cwd=home, env=env,
                                check=True, stdout=subprocess.PIPE, text=True, timeout=90)
        assert snapshot(root) == before, "Opening or sorting the catalog changed a checkout"
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    def check_space(name, index):
        row = screen(name)
        assert row["mgrNames"] == NAMES and row["mgrGroups"] == groups, name
        assert row["mgrActive"] == NAMES[index] and row["mgrTabs"] == groups[index], name
        assert row["mgrTarget"] == north and row["mgrOutside"] == (index == 1), name
        assert row["message"] == MESSAGE and row["files"] == row["working"] == ["draft.txt"], name
        assert row["mgrTab"] == 0 and row["sha"].endswith(cursors[index]), name
        assert row["selectedRows"] == [index + 1], name

    def check_order(name, mode):
        row = screen(name)
        assert row["mgrSort"] == mode and not row["mgrMissing"], name
        assert row["mgrRoots"] == roots and row["mgrFavorites"] == favorites, name
        assert set(row["mgrRegistered"]) == registered and row["mgrGroups"] == groups, name
        visible = row["mgrVisible"]
        # Compare the two same-named ASCII paths independently of locale.
        assert (visible.index(north) < visible.index(south)) == (mode == "Path"), name

    # Register south first. Discovering north later creates an observable
    # difference between path order and the previous manual arrangement.
    registration = (
        "empty|manager|blank|m-add south/atlas;별빛 정원|direct|m-dismiss|registered|"
        "m-add north;south|parents|m-scan|search|m-scan-pick north/atlas|picked-north|"
        "m-register|approved|m-star north/atlas|north-star|m-star 별빛 정원|stars")
    if previous is None:
        # The native walker supplies exact filesystem identities even on
        # systems where Python rounds directory birth times.
        source = output / "identities"
        launch(source, registration + "|m-work|complete")
        catalog = read(source / "session.json")["manager"]
        seed_previous(root, old, groups, cursors, north)
        saved = read(old / "session.json")
        for key in ("entries", "scanRoots", "favorites"):
            saved["manager"][key] = catalog[key]
        (old / "session.json").write_text(json.dumps(saved) + "\n")
    else:
        launch(old, registration + "|m-open south/atlas|single", binary)
        launch(old, "start|manager|choose|m-check 별빛 정원|shared|m-check north/atlas|north|"
               "m-as|create|m-name Harbor|named|m-apply|harbor|tab 2|primary|pin|pinned|"
               f"type {MESSAGE}|typed|pick 0|picked|working 0|working|tab 0|south|cue-pick 1|reading", binary)
        launch(old, "continue|manager|spaces|m-plus|new|m-name Night|night-name|m-find hotfix/tide|found|"
               "m-check south/Atlas Review|linked|m-find 별빛|garden|m-check 별빛 정원|both|"
               "m-apply|night|cue-pick 2|night-older|quick 0|prior", binary)
        check_space("night-older", 1)
        check_space("prior", 0)

    original = read(old / "session.json")
    manager = original["manager"]
    assert manager["favorites"] == favorites and [item["path"] for item in manager["scanRoots"]] == roots
    assert {row["location"]["path"] for row in manager["entries"]} == registered
    scoped = {row["location"]["path"]: row["discoveredIn"] for row in manager["entries"] if "discoveredIn" in row}
    assert scoped == {north: manager["scanRoots"][0]}
    assert set(screen("search")["scanNew"]) == {north, sibling}
    assert original["target"]["path"] == north and original["visits"][0]["selection"] == cursors[0]
    preserved = snapshot(old)

    # Never move a linked checkout or copy the lock of a closed process.
    ignore_lock = shutil.ignore_patterns("session.lock")
    shutil.copytree(old, current, ignore=ignore_lock)
    assert cursors[0] in launch(current, "", APP)
    launch(current, "restored|manager|initial|m-browse all|manual|m-sort-path|ordered|m-work|work")
    check_space("restored", 0)
    check_order("manual", "Manual")
    check_order("ordered", "Path")
    check_space("work", 0)
    assert cursors[0] in launch(current, "", APP)
    launch(current, "reopened|manager|again|m-browse all|persisted|m-sort-manual|manual-again|"
           "m-sort-path|path-again|m-rescan 1|rescan|m-scan-back|dismissed|m-work|back|quick 1|away")
    check_order("persisted", "Path")
    check_order("manual-again", "Manual")
    check_order("path-again", "Path")
    assert screen("rescan")["scanNew"] == [sibling] and not screen("rescan")["scanChecked"]
    check_space("reopened", 0)
    check_space("back", 0)
    check_space("away", 1)
    assert cursors[1] in launch(current, "", APP)
    launch(current, "night-resumed|manager|saved|m-browse all|still-sorted|m-work|night-back|quick 0|returned")
    check_order("still-sorted", "Path")
    check_space("night-resumed", 1)
    check_space("returned", 0)

    upgraded = read(current / "session.json")
    for key in ("target", "drafts", "space"):
        assert upgraded[key] == original[key], key
    for key in ("scanRoots", "entries", "favorites", "spaces", "active", "viewing"):
        assert upgraded["manager"][key] == manager[key], key
    assert not (current / "work-run.json").exists() and not (current / "fetch.json").exists()

    # Roll back from the preserved input. An older writer may discard the
    # newer sort setting if it ever receives the upgraded state.
    if previous is not None:
        rollback = output / "rollback"
        shutil.copytree(old, rollback, ignore=ignore_lock)
        launch(rollback, "rollback|quick 1|rollback-night", binary)
        check_space("rollback", 0)
        check_space("rollback-night", 1)
    assert snapshot(old) == preserved and snapshot(root) == before
    result = dict(previous_probe=previous is not None, rollback_reopened=previous is not None,
                  restored_sort="Path", spaces=NAMES, selected=cursors, favorite_count=len(favorites),
                  roots=len(roots), registered=len(registered), original_unchanged=True, checkout_entries=len(before))
    (output / "upgrade.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified path sorting, manual order, hidden checkout, saved roots, spaces, working draft and cursors.")


if __name__ == "__main__":
    run(qa_output())
