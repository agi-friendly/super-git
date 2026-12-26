"""Check space switching before any Git callback runs and again after it settles."""

import json
import os
from pathlib import Path
import subprocess
import time
import unicodedata

from dogfood import qa_output
from manager_fixture import TABS, create
from verify import APP, PROBE, read
from verify_locate import snapshot
from verify_polish_upgrade import MESSAGE, NAMES, seed_previous


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, screens, state = output / "repos", output / "screens", output / "state"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    folders = [expected[name]["path"] for name in TABS]
    target = folders[0]
    names = NAMES + ["Review"]
    # Both shared folders change position. The third space has a different
    # length and excludes the pinned draft and both shared folders.
    groups = [[folders[2], folders[4], target], [folders[3], target, folders[4]], [folders[5], folders[1]]]
    seed_previous(root, state, groups[:2], [expected[TABS[i]]["head"] for i in (2, 3)], target)
    initial = read(state / "session.json")
    home = str(root / ".home")

    def launch(actions, binary=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "FIXTURE": str(root),
            "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
        }
        result = subprocess.run([binary, "--check", "--workspace"], env=env, cwd=home, timeout=75,
                                check=True, stdout=subprocess.PIPE, text=True)
        assert snapshot(root) == before, "Navigation changed a checkout or Git metadata"
        saved = read(state / "session.json")
        assert saved["target"] == initial["target"] and saved["drafts"] == initial["drafts"]
        assert [s["paths"] for s in saved["manager"]["spaces"]] == groups
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    # Store a different non-tip cursor on each destination. Keep the same
    # Working version checked in the editor even when its tab disappears.
    launch("start|tab 1|garden|cue-pick 2|garden-older|quick 1|night|tab 1|north|cue-pick 1|north-older|"
           "manager|list|m-plus|new|m-name Review|named|m-find review/night-sky|sky|m-check 야간 검토|first|"
           "m-find feature/coast|coast|m-check north/Atlas Review|second|m-apply|review|cue-pick 3|older|quick 1|ready")
    focus = [folders[4], target, folders[5]]
    commits = {folders[i]: expected[TABS[i]]["commits"][row]["sha"] for i, row in ((4, 2), (0, 1), (5, 3))}

    def check_screen(name, index):
        row = screen(name)
        path = focus[index]
        assert row["mgrActive"] == names[index] and row["mgrNames"] == names, name
        assert row["mgrGroups"] == groups and row["mgrTabs"] == groups[index], name
        assert row["mgrTab"] == groups[index].index(path) and row["sha"].endswith(commits[path]), name
        assert row["mgrTarget"] == target and row["mgrOutside"] == (index == 2), name
        assert row["message"] == MESSAGE and row["working"] == row["files"] == ["draft.txt"], name
        assert [v["sha"] for v in row["rows"]] == [
            entry["sha"] for entry in expected[TABS[folders.index(path)]]["commits"]
        ], name

    def check_snapshot(row, index, pending):
        path = focus[index]
        assert row["active"] == row["diskName"] == names[index], row
        assert row["paths"] == row["labelPaths"] == row["diskPaths"] == groups[index], row
        assert row["diskGroups"] == groups, row
        assert row["viewing"] == row["diskViewing"] == path, row
        assert row["selected"] == groups[index].index(path), row
        assert row["target"] == row["diskTarget"] == target, row
        assert row["message"] == row["diskDraft"] == MESSAGE, row
        # Display strings may be decomposed by AppKit. Stored paths above
        # must retain the exact filesystem spelling supplied by Git.
        name = "north/atlas" if path == target else unicodedata.normalize("NFC", Path(path).name)
        assert name in unicodedata.normalize("NFC", row["heading"]), row
        assert row["loading"] == pending, row
        if pending:
            assert name in unicodedata.normalize("NFC", row["title"]) and "Loading" in row["title"], row
            assert row["status"] == "Reading history…" and not row["sha"] and not row["rows"], row
        else:
            assert name in unicodedata.normalize("NFC", row["title"]), row
            assert "Loading" not in row["title"] and row["sha"].endswith(commits[path]) and row["rows"], row

    comparisons = {}

    def check_switch(name, order):
        row = screen(name)
        immediate = row["mgrImmediate"]
        assert len(immediate) == len(order), name
        for step, index in zip(immediate, order):
            check_snapshot(step, index, True)
        check_snapshot(row["mgrSettled"], order[-1], False)
        check_screen(name, order[-1])
        comparisons[name] = {"spaces": order, "selected": [step["selected"] for step in immediate]}

    check_screen("ready", 1)
    # Drive the real menu repeatedly in a single event, without a main-loop
    # turn between selections. Only the last requested result can be shown.
    switches = {
        "to-harbor": [0], "to-night": [1], "shorter": [2], "longer": [0],
        "rapid": [1, 0, 1, 0, 1, 2, 0, 2], "return": [1, 2, 1, 0, 1, 2, 0],
    }
    launch("resumed" + "".join("|burst " + ",".join(map(str, order)) + "|" + name
                                for name, order in switches.items()))
    check_screen("resumed", 1)
    for name, order in switches.items():
        check_switch(name, order)
    assert commits[focus[0]] in launch("", APP)

    # Same destination, different indexes. Neither switching to that same
    # checkout nor restarting may retain the index from the previous space.
    launch("restored|tab 2|shared|burst 1|same|burst 0|same-back")
    check_screen("restored", 0)
    focus[0] = target
    check_switch("same", [1])
    check_switch("same-back", [0])
    assert commits[target] in launch("", APP)
    launch("reopened|burst 1,0,1|last")
    check_screen("reopened", 0)
    check_switch("last", [1, 0, 1])
    assert not (state / "work-run.json").exists() and not (state / "fetch.json").exists()
    total = sum(len(v["spaces"]) for v in comparisons.values())
    result = dict(immediate=total, settled=len(comparisons), transitions=comparisons,
                  checkout_entries=len(before), unchanged=True)
    (output / "switches.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {total} immediate selections, {len(comparisons)} settled histories, pinned draft and restart.")


if __name__ == "__main__":
    run(qa_output())
