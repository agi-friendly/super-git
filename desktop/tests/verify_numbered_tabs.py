"""Exercise Command-1 through Command-9 with more log destinations than tabs."""
import json
import os
import subprocess
import time

from discovery_fixture import snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from manager_fixture import TABS, create
from verify import PROBE, read


MESSAGE = "Review the harbor before departure"


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    north, south, garden = [expected[name]["path"] for name in TABS[::2]]
    hidden = expected[TABS[1]]["path"]
    # Seven additional siblings share North's tip. Their exact path is
    # the only way to tell if the right tab supplied those identical rows.
    extras = [root / "routes" / f"Pier {i:02}" for i in range(1, 8)]
    for i, tree in enumerate(extras):
        git(root / TABS[0], "worktree", "add", "-q", "-b", f"review/slot-{i}", str(tree))
    before = snapshot(root)
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_DESKTOP_HOME": str(state), "SUPER_GIT_HOME": str(output / "cli"),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "FIXTURE": str(root), "EVIDENCE": str(screens), "SELECTION_PROBE": "1",
    }

    def launch(actions, binary=PROBE):
        settings = dict(env, STARTED=str(time.time()), ACTIONS=actions)
        result = subprocess.check_output([binary, "--check", "--workspace"], env=settings,
                                         cwd=home, text=True, timeout=120)
        assert snapshot(root) == before, "Numbered navigation changed Git or working files"
        return result

    def screen(name):
        return read(screens / (name + ".json"))

    launch("empty|manager|blank|m-add north/atlas;south/atlas;별빛 정원|catalog|"
           "m-alias north/atlas|first|nav-alias Map|first-name|nav-save|first-saved|"
           "m-alias south/atlas|second|nav-alias Map|second-name|nav-save|second-saved|"
           f"m-open north/atlas|single|type {MESSAGE}|typed|pick 0|draft|cue-pick 2|anchor|"
           "manager|arrange|m-check south/atlas|two|m-check 별빛 정원|three|m-as|make|"
           "m-name Harbor|named|m-apply|ready")
    original = read(state / "session.json")
    saved = [north, south, garden]
    cursor = expected[TABS[0]]["commits"][2]["sha"]
    assert original["space"] == saved and original["drafts"]
    assert hidden in screen("catalog")["mgrRegistered"]

    def check(name, tabs, slot, accepted=None):
        row = screen(name)
        path = tabs[slot - 1]
        assert row["mgrTabs"] == tabs and row["mgrTab"] == slot - 1, name
        assert row["mgrGroups"] == [saved] and row["mgrActive"] == "Harbor", name
        assert row["mgrTarget"] == north and row["message"] == MESSAGE and row["files"] == ["draft.txt"], name
        assert [tip.split("\n")[-1] for tip in row["navTabTips"]] == tabs, name
        assert set(row["rowPaths"]) == {path}, name
        assert row["numbersMenu"] and not any(row["numbersMenu"]), name
        if accepted is not None:
            assert row["numberAccepted"] == accepted, name
        return row

    def persisted(tabs, slot):
        session = read(state / "session.json")
        assert session["space"] == tabs and session["manager"]["viewing"] == tabs[slot - 1]
        assert session["target"] == original["target"] and session["drafts"] == original["drafts"]
        assert session["manager"]["spaces"][0]["paths"] == saved
        assert session["manager"]["entries"] == original["manager"]["entries"]
        visits = [v["location"]["path"] for v in session["visits"]]
        assert visits[0] == tabs[slot - 1] and hidden not in visits

    # Menu #4 and #9 used to lead to unopened siblings. Neither missing
    # slot may change the log, temporary selection, query or saved layout.
    ready = check("ready", saved, 1)
    assert ready["navAliases"] == ["Map", "Map", ""]
    assert len(ready["numbersDestinations"]) >= 9
    assert hidden in ready["numbersDestinations"] and hidden not in saved
    assert all(ready["numbersDestinations"][i] not in saved for i in (3, 8))
    launch("restored|find Atlas Demo|filtered|multi 0,2|selected|number 4|no-four|"
           "number 9|no-nine|number 1|same|number 2|south|number 3|garden|number 1|north")
    for name in ("no-four", "no-nine", "same"):
        row = check(name, saved, 1, name == "same")
        for key in ("rows", "rowPaths", "sha", "selectedRows", "query", "numbersDestinations"):
            assert row[key] == screen("selected")[key], (name, key)
    check("south", saved, 2, True)
    assert check("garden", saved, 3, True)["numbersDestinations"][0] == garden
    assert check("north", saved, 1, True)["sha"].endswith(cursor)
    persisted(saved, 1)

    launch("before|drag-tab 2,0|moved|number 1|first-slot|number 3|third-slot|"
           "nav-close 1|pin-closed|number 2|short|nav-reopen|reopened|number 3|third-again|"
           "tab-plus|chooser|plus-find Pier 01|hit|plus-enter|four|number 9|no-last|"
           "number 1|four-first|number 4|four-last")
    moved = [garden, north, south]
    check("moved", moved, 2)
    check("first-slot", moved, 1, True)
    check("third-slot", moved, 3, True)
    assert check("short", [garden, south], 2, True)["mgrOutside"]
    assert check("reopened", moved, 2)["sha"].endswith(cursor)
    check("third-again", moved, 3, True)
    ten = moved + list(map(str, extras))
    check("no-last", ten[:4], 4, False)
    check("four-first", ten[:4], 1, True)
    check("four-last", ten[:4], 4, True)
    persisted(ten[:4], 4)

    def add_to(count, start):
        actions = ["manager", f"prepare-{count}"]
        for slot in range(start, count + 1):
            relative = extras[slot - 4].relative_to(root)
            actions.extend([f"m-find {relative}", f"found-{slot}", f"m-check {relative}", f"picked-{slot}"])
        return "|".join(actions + ["m-apply", f"size-{count}"])

    # Send the burst in one event-loop turn before a Git reply can land.
    # An absent final number is a no-op even when the previous read is busy.
    launch("before-eight|" + add_to(8, 5) + "|number 8|eighth|number 9|still-eight|"
           "numbers 2,3,8,4|burst|numbers 2,9|burst-missing")
    check("eighth", ten[:8], 8, True)
    check("still-eight", ten[:8], 8, False)
    check("burst", ten[:8], 4, True)
    check("burst-missing", ten[:8], 2, False)
    persisted(ten[:8], 2)
    digits = "|".join(f"number {n}|slot-{n}" for n in range(1, 10))
    launch("before-nine|" + add_to(9, 9) + "|number 9|ninth|" + add_to(10, 10) +
           "|tab 9|tenth|number 9|not-tenth|" + digits)
    check("ninth", ten[:9], 9, True)
    check("tenth", ten, 10)
    check("not-tenth", ten, 9, True)
    for slot in range(1, 10):
        check(f"slot-{slot}", ten, slot, True)
    persisted(ten, 9)
    assert expected[TABS[0]]["head"] in launch("", CHECKOUT / "desktop/trial.command")
    launch("restart|nav-input draft|draft-keys|nav-input search|search-keys|"
           "nav-context-alias 8|alias|nav-editor-keys|alias-keys|nav-cancel|closed|"
           "manager|in-manager|nav-input manager|manager-keys|m-work|back|"
           "tab-plus|plus|nav-check-tab-focus|guarded|plus-close|done")
    check("restart", ten, 9)
    check("done", ten, 9)
    persisted(ten, 9)
    result = dict(sizes=[3, 4, 8, 9, 10], digits=list(range(1, 10)), rapid_last=4,
                  unopened_preserved=True, draft_preserved=True, entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified numbered tab order, missing slots, rapid navigation, aliases, restart and hidden siblings.")


if __name__ == "__main__":
    run(qa_output())
