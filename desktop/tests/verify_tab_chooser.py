"""Verify the Work tab chooser and drag ordering on disposable checkout families."""

import json
import os
import subprocess
import time
import unicodedata

from dogfood import qa_output
from manager_fixture import TABS, create
from verify import APP, PROBE, read
from verify_locate import snapshot


MESSAGE = "Review the coastal route"


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    folders = [expected[name]["path"] for name in TABS]
    home = str(root / ".home")

    def paths(*indexes):
        return [folders[i] for i in indexes]

    def screen(name):
        return read(screens / (name + ".json"))

    def launch(actions, binary=PROBE, baseline=before):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
            # Enable the driver's local modified-click events. No copy action is sent.
            "SELECTION_PROBE": "1",
        }
        result = subprocess.run([binary, "--check", "--workspace"], env=env, cwd=home, timeout=90,
                                text=True, stdout=subprocess.PIPE, check=True)
        assert snapshot(root) == baseline, "Tab navigation changed a checkout or its Git metadata"
        return result.stdout

    def chooser(name, candidates, can_open=True):
        row = screen(name)
        assert row["plusOpen"] and row["plusCanOpen"] == can_open, name
        assert sorted(row["plusRows"]) == sorted(candidates), (name, row["plusRows"])
        if not can_open:
            assert row["plusStatus"].strip(), name

    # Start on an empty profile. Registering three main checkouts discovers
    # six worktrees, but opening one should not implicitly open its siblings.
    launch("empty|tab-plus|no-entries|plus-manager|blank-manager|"
           "m-add north/atlas;south/atlas;별빛 정원|registered|m-open north/atlas|single|"
           "type " + MESSAGE + "|typed|pick 0|draft|cue-pick 2|reading")
    chooser("no-entries", [], False)
    assert not screen("blank-manager")["plusOpen"]
    assert sorted(screen("registered")["mgrRegistered"]) == sorted(folders)
    assert screen("single")["mgrTabs"] == paths(0)
    cursor = expected[TABS[0]]["commits"][2]["sha"]
    assert screen("reading")["sha"].endswith(cursor)
    original = read(state / "session.json")
    assert original["target"]["path"] == folders[0]

    # Save two overlapping lists, then switch back to the first.
    launch("resumed|manager|catalog|m-check south/atlas|two|m-find feature/coast|coast-found|"
           "m-check north/Atlas Review|three|m-as|save|m-name Harbor|named|m-apply|harbor|"
           "manager|catalog-again|m-plus|create|m-name Night|night-name|m-check south/atlas|shared|"
           "m-find review/night-sky|sky-found|m-check 야간 검토|night-selected|m-apply|night|quick 0|home")
    harbor, night = paths(0, 2, 1), paths(2, 5)
    groups = [harbor, night]

    def work(name, tabs, viewed, selected_sha=None):
        row = screen(name)
        assert row["mgrTabs"] == tabs and row["mgrTab"] == tabs.index(folders[viewed]), name
        assert row["mgrGroups"] == groups and row["mgrNames"] == ["Harbor", "Night"], name
        assert row["mgrTarget"] == folders[0] and row["message"] == MESSAGE, name
        assert row["files"] == ["draft.txt"] and not row["plusOpen"], name
        if selected_sha:
            assert row["sha"].endswith(selected_sha), (name, row["sha"])
        return row

    def persisted(tabs, viewed):
        saved = read(state / "session.json")
        assert saved["space"] == tabs and saved["manager"]["viewing"] == folders[viewed]
        assert [group["paths"] for group in saved["manager"]["spaces"]] == groups
        assert saved["target"] == original["target"] and saved["drafts"] == original["drafts"]
        visit = next(item for item in saved["visits"] if item["location"]["path"] == folders[0])
        assert visit["selection"] == cursor

    work("night", night, 2, expected[TABS[2]]["head"])
    work("home", harbor, 0, cursor)
    persisted(harbor, 0)

    # Match duplicate names, a branch, an exact path and a decomposed Korean
    # query. Cancellation and zero results leave the viewed history intact.
    korean = unicodedata.normalize("NFD", "별빛 정원")
    launch("initial|tab-plus|all|plus-find no-such-checkout|none|plus-close|cancelled|"
           "tab-plus|again|plus-find ATLAS REVIEW|twins|plus-find hotfix/tide|branch|"
           "plus-find south/Atlas Review|by-path|plus-pick 0|picked|plus-enter|added|"
           "tab-plus|switch|plus-find feature/coast|existing|plus-open|switched|"
           "tab-plus|current|plus-find feature/coast|same|plus-enter|same-open|"
           "tab-plus|korean|plus-find " + korean + "|garden|plus-open|fifth|tab 0|back")
    chooser("all", folders)
    chooser("none", [], False)
    work("cancelled", harbor, 0, cursor)
    chooser("twins", paths(1, 3))
    for name in ("branch", "by-path", "picked"):
        chooser(name, paths(3))
    four = harbor + paths(3)
    work("added", four, 3, expected[TABS[3]]["head"])
    for name in ("existing", "same"):
        chooser(name, paths(1))
    for name in ("switched", "same-open"):
        work(name, four, 1, expected[TABS[1]]["head"])
    chooser("garden", paths(4))
    five = four + paths(4)
    work("fifth", five, 4, expected[TABS[4]]["head"])
    work("back", five, 0, cursor)
    persisted(five, 0)

    # Dragging the active tab or crossing it must preserve its checkout and
    # temporary selection. Restart restores only the last single commit.
    launch("before-drag|cue-pick 2|anchor|shift-click 3|range|cmd-click 0|multi|"
           "tab-plus|while-selected|plus-close|selection-kept|drag-tab-cancel 0,2|aborted|"
           "drag-tab 0,2|moved|drag-tab 4,0|crossed")
    assert screen("range")["selectedRows"] == [2, 3]
    moved = paths(2, 1, 0, 3, 4)
    crossed = paths(4, 2, 1, 0, 3)
    for name, tabs in [("multi", five), ("selection-kept", five), ("aborted", five),
                       ("moved", moved), ("crossed", crossed)]:
        row = work(name, tabs, 0)
        assert row["selectedRows"] == [0, 2, 3], name
        assert row["rows"][2]["sha"] == cursor, name
        assert row["mgrActive"] == "Harbor", name
    persisted(crossed, 0)
    assert cursor in launch("", APP)
    launch("restored|quick 1|other-space|quick 0|saved-order|tab-plus|choose-manager|"
           "plus-manager|manager-open|m-done|returned")
    assert work("restored", crossed, 0, cursor)["selectedRows"] == [2]
    work("other-space", night, 2, expected[TABS[2]]["head"])
    work("saved-order", harbor, 0, cursor)
    assert sorted(screen("manager-open")["mgrRegistered"]) == sorted(folders)
    assert not screen("manager-open")["plusOpen"]
    work("returned", harbor, 0, cursor)
    persisted(harbor, 0)

    # An external move is fixture setup, outside the read-only interval.
    # Refresh the catalog before checking the unavailable shortcut.
    linked = root / TABS[3]
    offline = root / "disconnected"
    linked.rename(offline)
    try:
        absent = snapshot(root)
        # Before a Manager refresh, the cached row can still be eligible.
        # A failed lookup must keep the old search, selection and current tab.
        launch("opening|find Atlas Demo|filter|multi 0,2|alive|tab-plus|cached|"
               "plus-find south/Atlas Review|stale|plus-open|failed", baseline=absent)
        assert "Tab not opened" in screen("failed")["status"]
        for key in ("query", "rows", "selectedRows", "mgrTab", "mgrTabs", "message", "mgrTarget"):
            assert screen("failed")[key] == screen("alive")[key], key
        persisted(harbor, 0)
        launch("offline|manager|refreshed|m-done|unchanged|tab-plus|with-missing|"
               "plus-find south/Atlas Review|missing|plus-close|after-close", baseline=absent)
        assert folders[3] in screen("refreshed")["mgrMissing"]
        chooser("missing", paths(3), False)
        work("after-close", harbor, 0, cursor)
        persisted(harbor, 0)
    finally:
        offline.rename(linked)

    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    result = dict(registered=len(folders), saved_spaces=len(groups), cursor=cursor,
                  reordered_tabs=len(crossed), snapshot_entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified Work tab search, cancellation, switching, temporary order, restart, drafts and missing paths.")


if __name__ == "__main__":
    run(qa_output())
