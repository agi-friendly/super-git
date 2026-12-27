"""Keep Repo Space edits separate from Browse, Open Tabs and the pinned draft."""

import json
import os
import subprocess
import time

from discovery_fixture import snapshot
from dogfood import CHECKOUT, qa_output
from manager_fixture import TABS, create
from verify import PROBE, read


MESSAGE = "Check the evening departures"


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "FIXTURE": str(root), "EVIDENCE": str(screens), "SELECTION_PROBE": "1",
    }

    def launch(actions, binary=PROBE):
        settings = dict(env, STARTED=str(time.time()), ACTIONS=actions)
        subprocess.run([binary, "--check", "--workspace"], env=settings, cwd=home,
                       check=True, timeout=90)
        assert snapshot(root) == before, "Editing a space changed the repository or working files"
        return read(state / "session.json")

    def screen(name):
        return read(screens / (name + ".json"))

    def paths(*indices):
        return [expected[TABS[i]]["path"] for i in indices]

    # Read one family, pin another and include a never-opened linked checkout.
    # The candidate sets for Recent, Favorites and Open Tabs must differ.
    saved = launch("empty|manager|blank|m-add north/atlas;south/atlas;별빛 정원|catalog|"
                   "m-star 별빛 정원|starred|m-open north/atlas|pinned|"
                   f"type {MESSAGE}|typed|pick 0|picked|working 0|draft|manager|create|"
                   "m-plus|new|m-name Harbor|harbor-name|m-check south/atlas|harbor-first|"
                   "m-check 별빛 정원|harbor-choice|m-apply|harbor|manager|second|"
                   "m-plus|new-night|m-name Night|night-name|m-check south/atlas|shared|"
                   "m-find review/night-sky|linked|m-check 야간 검토|night-choice|"
                   "m-apply|night|cue-pick 2|reading")
    harbor, night = paths(2, 4), paths(2, 5)
    manager = saved["manager"]
    groups = manager["spaces"]
    assert [space["paths"] for space in groups] == [harbor, night]
    assert manager["active"] == groups[1]["id"] and manager["favorites"] == paths(4)
    assert saved["target"]["path"] == paths(0)[0] and saved["drafts"]
    cursor = expected[TABS[2]]["commits"][2]["sha"]
    assert screen("reading")["sha"].endswith(cursor)
    assert screen("reading")["working"] == ["draft.txt"]
    sources = {"all": paths(0, 2, 4), "favorites": paths(4), "recent": paths(2, 0), "tabs": night}

    def check_session(session, tabs, viewed, members):
        assert session["target"] == saved["target"] and session["drafts"] == saved["drafts"]
        assert session["space"] == tabs
        current = session["manager"]
        assert current["entries"] == manager["entries"] and current["favorites"] == paths(4)
        assert current["active"] == groups[1]["id"] and current["viewing"] == paths(viewed)[0]
        assert len(current["spaces"]) == 2 and current["spaces"][0] == groups[0]
        assert current["spaces"][1]["id"] == groups[1]["id"]
        assert current["spaces"][1]["paths"] == members

    # A failed Return must not open or rename a saved grouping. A suspended
    # new space can be resumed and cancelled without creating an empty one.
    cancelled = launch("start|manager|create-again|m-plus|creating|m-name harbor|duplicate|"
                       "m-name-enter|invalid-empty|m-check north/atlas|member|m-name-enter|invalid-name|"
                       "m-name Extra|ready|m-browse favorites|parked|m-work|protected|m-resume|resumed|"
                       "m-cancel|discarded|m-work|untouched")
    for name in ("invalid-empty", "invalid-name"):
        row = screen(name)
        assert row["mgrCompact"] and not row["mgrCanApply"] and row["mgrInput"] == "harbor"
    for name in ("parked", "protected"):
        assert screen(name)["mgrPaused"] and not screen(name)["mgrCompact"]
    assert screen("resumed")["mgrInput"] == "Extra" and screen("resumed")["mgrSelected"] == paths(0)
    assert not screen("discarded")["mgrPaused"]
    assert cancelled["manager"]["spaces"] == groups
    check_session(cancelled, night, 2, night)

    # The right selector filters candidates. The same choices on the left
    # must return to the full catalog even with a pending rename and reorder.
    changed = launch("before|find Atlas Demo|filter|multi 0,2|chosen|manager|edit|m-space 1|members|"
                     "m-source favorites|source-favorites|m-check 별빛 정원|added|m-source recent|"
                     "source-recent|m-source tabs|source-tabs|m-check south/atlas|removed|"
                     "m-source all|source-all|m-drag-member 0,1|reordered|m-rename Evening|renamed|"
                     "m-source favorites|chosen-source|m-find review/night-sky|chosen-filter|"
                     "m-browse recent|browse-recent|m-browse favorites|browse-favorites|"
                     "m-browse tabs|browse-tabs|m-browse all|browse-all|m-resume|returned|"
                     "m-name-enter|saved")
    for source, candidates in sources.items():
        right, left = screen("source-" + source), screen("browse-" + source)
        assert right["mgrCompact"] and right["mgrEditor"] and not right["mgrPaused"], source
        assert not left["mgrCompact"] and left["mgrPaused"], source
        assert left["mgrEditor"] == (source == "tabs"), source
        assert right["mgrSource"] == left["mgrSource"] == source
        assert right["mgrVisible"] == left["mgrVisible"] == candidates, source
        assert left["mgrSelected"] == night and left["mgrTabs"] == night
        assert left["mgrGroups"] == [harbor, night] and left["mgrNames"] == ["Harbor", "Night"]
    for name in ("added", "source-recent", "source-tabs"):
        assert screen(name)["mgrSelected"] == paths(2, 5, 4)
    for name in ("renamed", "returned"):
        row = screen(name)
        assert row["mgrSelected"] == paths(4, 5) and row["mgrInput"] == "Evening"
        assert row["mgrCompact"] and not row["mgrPaused"] and row["mgrCanApply"]
    for name in ("chosen-filter", "returned"):
        assert screen(name)["mgrSource"] == "favorites" and screen(name)["mgrVisible"] == paths(5)
    assert screen("chosen")["selectedRows"] == [0, 2] and screen("chosen")["query"] == "Atlas Demo"
    for key in ("query", "rows", "selectedRows", "rowPaths", "mgrTabs", "mgrTab", "mgrTarget",
                "message", "files", "working", "changes"):
        assert screen("chosen")[key] == screen("saved")[key], key
    assert screen("saved")["mgrActive"] == "Evening"
    check_session(changed, night, 2, paths(4, 5))
    assert changed["visits"][0]["selection"] == cursor

    # The old cursor belongs to the open layout even after its checkout was
    # removed from the saved space. Only an explicit Open Space replaces it.
    revised = launch("restart|manager|edit-again|m-space 1|edit-evening|m-find feature/coast|"
                     "coast|m-check north/Atlas Review|added-child|m-apply|applied")
    assert screen("restart")["mgrGroups"] == [harbor, paths(4, 5)]
    for name in ("restart", "applied"):
        row = screen(name)
        assert row["mgrTabs"] == night and row["mgrTab"] == 0 and row["sha"].endswith(cursor)
        assert row["message"] == MESSAGE and row["working"] == ["draft.txt"]
    check_session(revised, night, 2, paths(4, 5, 1))
    opened = launch("before-open|manager|layouts|m-space 1|open-evening|m-apply|opened")
    check_session(opened, paths(4, 5, 1), 4, paths(4, 5, 1))
    assert screen("opened")["sha"].endswith(expected[TABS[4]]["head"])

    # Verify the inverse direction separately. Closing a tab stays temporary
    # until Update Space explicitly replaces the saved combination.
    updated = launch("reopened|close-tab|temporary|manager|update|m-update|confirm|m-apply|replaced")
    assert screen("temporary")["mgrTabs"] == paths(5, 1)
    assert screen("temporary")["mgrGroups"] == [harbor, paths(4, 5, 1)]
    check_session(updated, paths(5, 1), 5, paths(5, 1))
    assert updated["manager"]["spaces"][1]["lastViewed"] == paths(5)[0]

    # The newly added tab is not yet in the saved combination, so its old
    # lastViewed still points elsewhere. Update must not follow that old cursor.
    expanded = launch("short|manager|add|m-open south/atlas|new-tab|manager|expand|"
                      "m-update|pending-update|m-apply|expanded")
    assert screen("new-tab")["mgrGroups"] == [harbor, paths(5, 1)]
    for name in ("new-tab", "expanded"):
        row = screen(name)
        assert row["mgrTabs"] == paths(5, 1, 2) and row["mgrTab"] == 2 and row["sha"].endswith(cursor), name
    check_session(expanded, paths(5, 1, 2), 2, paths(5, 1, 2))
    assert expanded["manager"]["spaces"][1]["lastViewed"] == paths(2)[0]

    # Create Only must not switch to the new space or consume the active
    # layout, even if a candidate from a different family is selected.
    created = launch("before-create-only|manager|layout|m-plus|third|m-name Holiday|new-name|"
                     "m-check north/atlas|one-choice|m-create-only|created")
    assert screen("created")["mgrGroups"] == [harbor, paths(5, 1, 2), paths(0)]
    assert screen("created")["mgrActive"] == "Evening" and screen("created")["mgrTabs"] == paths(5, 1, 2)
    assert created["manager"]["spaces"][:2] == expanded["manager"]["spaces"]
    assert created["manager"]["viewing"] == paths(2)[0] and created["space"] == paths(5, 1, 2)
    restored = launch("", CHECKOUT / "desktop/trial.command")
    for key in ("target", "drafts", "space", "manager"):
        assert restored[key] == created[key], key
    assert restored["drafts"] == saved["drafts"] and restored["target"] == saved["target"]
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    result = dict(sources=list(sources), spaces=len(restored["manager"]["spaces"]), preserved_cursor=cursor,
                  draft_preserved=True, selection_preserved=True, resumed_filter=True, create_only=True,
                  update_kept_view=True, entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified candidate sources, paused edits, name validation, explicit save, open and update.")


if __name__ == "__main__":
    run(qa_output())
