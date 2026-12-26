"""Check a closed Discovery profile across temporary log selections and rollback."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import time

from dogfood import qa_output
from manager_fixture import TABS, create
from verify import APP, PROBE, read
from verify_locate import snapshot
from verify_polish_upgrade import MESSAGE, NAMES, seed_previous


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    previous = os.environ.get("SUPER_GIT_DISCOVERY_PROBE")
    if previous is not None:
        binary = Path(previous)
        if not binary.is_absolute() or not binary.is_file() or binary.is_symlink() or binary.samefile(PROBE):
            raise SystemExit("Supply an absolute path to a separate, trusted Discovery Probe.")

    root, screens = output / "repos", output / "screens"
    old, current = output / "discovery", output / "selection"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    home = str(root / ".home")
    folders = [expected[name]["path"] for name in TABS]
    target = folders[0]
    groups = [[folders[2], folders[4], target], [folders[3], folders[4]]]
    favorites = [target, folders[4]]
    roots = [str(root / name) for name in ("north", "south")]
    registered = set(folders) - {folders[1]}
    # The saved Harbor cursor is between the two transiently highlighted
    # commits. Neither endpoint can accidentally pass the restart check.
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
        assert snapshot(root) == before, "Opening a profile changed a checkout or Git metadata"
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    def check_space(name, index):
        row = screen(name)
        assert row["mgrRoots"] == roots and set(row["mgrRegistered"]) == registered, name
        assert row["mgrFavorites"] == favorites and row["mgrNames"] == NAMES, name
        assert row["mgrGroups"] == groups and row["mgrTabs"] == groups[index], name
        assert row["mgrActive"] == NAMES[index] and row["mgrTab"] == 0, name
        assert row["mgrTarget"] == target and row["mgrOutside"] == (index == 1), name
        assert row["files"] == row["working"] == ["draft.txt"] and row["message"] == MESSAGE, name
        assert row["sha"].endswith(cursors[index]), name

    registration = (
        "empty|manager|blank|m-add north;south;별빛 정원|mixed|m-scan|parents|"
        "m-scan-pick north/atlas|one|m-scan-pick south/atlas|two|m-scan-pick south/Atlas Review|three|"
        "m-register|approved|m-star north/atlas|first-star|m-star 별빛 정원|starred")
    if previous is None:
        # Obtain real directory identities through the native walker, including
        # the birth timestamp precision that Python may lose on older macOS.
        source = output / "identities"
        launch(source, registration + "|m-work|complete")
        catalog = read(source / "session.json")["manager"]
        seed_previous(root, old, groups, cursors, target)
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
    assert [item["path"] for item in manager["scanRoots"]] == roots
    assert all(item["identity"] for item in manager["scanRoots"])
    discovered = {row["location"]["path"]: row["discoveredIn"] for row in manager["entries"] if "discoveredIn" in row}
    north, south = manager["scanRoots"]
    assert discovered == {target: north, folders[2]: south, folders[3]: south}
    assert original["target"]["path"] == target and original["visits"][0]["selection"] == cursors[0]
    preserved = snapshot(old)

    # Only the state is copied. The two builds refer to the same actual Git
    # directories and the unregistered sibling must stay out of the catalog.
    ignore_lock = shutil.ignore_patterns("session.lock")
    shutil.copytree(old, current, ignore=ignore_lock)
    assert cursors[0] in launch(current, "", APP)
    launch(current, "restored|manager|catalog|m-rescan 1|rescan|m-scan-back|dismissed|m-work|work|"
           "quick 1|other|quick 0|returned|multi 0,2|multiple")
    assert screen("rescan")["scanNew"] == [folders[1]] and not screen("rescan")["scanChecked"]
    assert not screen("catalog")["mgrMissing"]
    for label in ("restored", "work", "returned"):
        check_space(label, 0)
    check_space("other", 1)
    assert screen("multiple")["selectedRows"] == [0, 2]
    assert read(current / "session.json")["visits"][0]["selection"] == cursors[0]
    assert cursors[0] in launch(current, "", APP)
    launch(current, "reopened|quick 1|second|quick 0|first")
    for label in ("reopened", "first"):
        check_space(label, 0)
        assert screen(label)["selectedRows"] == [1]
    check_space("second", 1)
    upgraded = read(current / "session.json")
    for key in ("target", "drafts", "space"):
        assert upgraded[key] == original[key], key
    for key in ("scanRoots", "favorites", "spaces", "active", "viewing"):
        assert upgraded["manager"][key] == manager[key], key
    entries = upgraded["manager"]["entries"]
    assert len(entries) == len(manager["entries"]) and all(row in entries for row in manager["entries"])
    assert not (current / "work-run.json").exists() and not (current / "fetch.json").exists()

    # Keep the previous writer away from the new profile, even for rollback.
    if previous is not None:
        rollback = output / "rollback"
        shutil.copytree(old, rollback, ignore=ignore_lock)
        launch(rollback, "rollback|quick 1|rollback-night", binary)
        check_space("rollback", 0)
        check_space("rollback-night", 1)
    assert snapshot(old) == preserved and snapshot(root) == before
    result = dict(previous_probe=previous is not None, rollback_reopened=previous is not None,
                  spaces=NAMES, selected=cursors, roots=len(roots), discovered=len(discovered),
                  favorite_count=len(favorites), temporary_rows=[0, 2], restored_row=1,
                  original_unchanged=True, checkout_entries=len(before))
    (output / "upgrade.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified Discovery roots, selected registrations, both spaces, working draft and single-cursor restart.")


if __name__ == "__main__":
    run(qa_output())
