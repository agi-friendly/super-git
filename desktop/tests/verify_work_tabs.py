"""Check native tab gestures and local repository aliases on isolated worktrees."""

import json
import os
import subprocess
import time
import unicodedata

from discovery_fixture import snapshot
from dogfood import CHECKOUT, qa_output
from manager_fixture import TABS, create
from verify import PROBE, read


MESSAGE = "Check the tide chart before departure"
ALIAS = "별밤 여행"


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    folders = [expected[name]["path"] for name in TABS]
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_HOME": str(output / "cli"),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "FIXTURE": str(root), "EVIDENCE": str(screens), "SELECTION_PROBE": "1",
    }

    def launch(actions, binary=PROBE, profile=state):
        settings = dict(env, STARTED=str(time.time()), ACTIONS=actions, SUPER_GIT_DESKTOP_HOME=str(profile))
        result = subprocess.check_output([binary, "--check", "--workspace"], env=settings,
                                         cwd=home, text=True, timeout=90)
        assert snapshot(root) == before, "Navigation changed Git or working files"
        return result

    def screen(name):
        return read(screens / (name + ".json"))

    def saved():
        return read(state / "session.json")

    def paths(*indexes):
        return [folders[i] for i in indexes]

    launch("empty|nav-cmd-t|chooser|plus-manager|blank|m-add north/atlas;south/atlas;별빛 정원|"
           f"catalog|m-open north/atlas|single|type {MESSAGE}|typed|pick 0|picked|working 0|"
           "working|cue-pick 2|reading")
    assert screen("chooser")["plusOpen"] and not screen("chooser")["plusRows"]
    assert sorted(screen("catalog")["mgrRegistered"]) == sorted(folders)
    assert screen("working")["working"] == ["draft.txt"]
    north_cursor = expected[TABS[0]]["commits"][2]["sha"]
    assert screen("reading")["sha"].endswith(north_cursor)
    original = saved()
    assert original["target"]["path"] == folders[0] and original["drafts"]

    # The linked worktree starts as a saved tab without a visit. Closing
    # and reopening it must work even before its first log has been read.
    launch("resume|manager|main|m-check south/atlas|two|m-find feature/coast|child|"
           "m-check north/Atlas Review|three|m-as|save|m-name Harbor|named|m-apply|harbor|"
           "manager|second|m-plus|new|m-name Night|night-name|m-check south/atlas|shared|"
           "m-find review/night-sky|sky|m-check 야간 검토|both|m-apply|night|quick 0|home")
    harbor, night = paths(0, 2, 1), paths(2, 5)
    groups = [harbor, night]
    baseline = saved()["manager"]
    assert [space["paths"] for space in baseline["spaces"]] == groups
    assert baseline["active"] == baseline["spaces"][0]["id"]

    def work(name, tabs, viewed):
        row = screen(name)
        assert row["mgrTabs"] == tabs, (name, row["mgrTabs"])
        assert row["mgrTab"] == (tabs.index(folders[viewed]) if tabs else -1), name
        assert row["mgrGroups"] == groups and row["mgrNames"] == ["Harbor", "Night"], name
        assert row["mgrTarget"] == folders[0] and row["message"] == MESSAGE, name
        assert row["files"] == row["working"] == ["draft.txt"], name
        assert row["mgrOutside"] == (folders[0] not in tabs), name
        assert not row["navAliasOpen"] and not row["plusOpen"], name
        assert len(row["navTabTips"]) == len(tabs)
        assert all(path in tip for path, tip in zip(tabs, row["navTabTips"])), name
        if tabs:
            assert set(row["rowPaths"]) == {folders[viewed]}, name
        return row

    def persisted(tabs, viewed):
        current = saved()
        manager = current["manager"]
        assert current["space"] == tabs and manager["viewing"] == folders[viewed]
        assert current["target"] == original["target"] and current["drafts"] == original["drafts"]
        assert manager["entries"] == baseline["entries"]
        for key in ("id", "name", "paths"):
            assert [s[key] for s in manager["spaces"]] == [s[key] for s in baseline["spaces"]]
        north = next(v for v in current["visits"] if v["location"]["path"] == folders[0])
        assert north["selection"] == north_cursor
        return manager

    # Closing another row must not reset the selected log. The editor
    # remains pinned even when the target itself is the inactive tab.
    launch("start|tab 1|south|find Atlas Demo|search|cue-pick 2|anchor|shift-click 3|range|"
           "cmd-click 0|multi|nav-close 0|without-pin|nav-context-reopen 1|north-again|"
           "tab 1|south-again|multi 0,2|two-selected|nav-context-close 2|without-child|"
           "nav-reopen|child-again|nav-middle 0|middle|nav-reopen|restored-pin|"
           "nav-cmd-w|closed-active|nav-reopen|restored-active|nav-previous|wrap-last|nav-next|wrap-first|"
           "nav-ctrl-backtab|ctrl-last|nav-ctrl-tab|ctrl-first|nav-ctrl-tab|ctrl-second|nav-ctrl-backtab|ctrl-back")
    assert work("multi", harbor, 2)["selectedRows"] == [0, 2, 3]
    for earlier, later, tabs, viewed in (
        ("multi", "without-pin", paths(2, 1), 2),
        ("two-selected", "without-child", paths(0, 2), 2),
        ("child-again", "middle", paths(2, 1), 1),
    ):
        row = work(later, tabs, viewed)
        for key in ("rows", "rowPaths", "selectedRows", "query", "sha", "changes"):
            assert row[key] == screen(earlier)[key], (later, key)
        assert row["navReopen"], later
    for name in ("north-again", "restored-pin", "restored-active"):
        assert work(name, harbor, 0)["sha"].endswith(north_cursor), name
    work("closed-active", paths(2, 1), 2)
    assert work("child-again", harbor, 1)["sha"].endswith(expected[TABS[1]]["head"])
    work("wrap-last", harbor, 1)
    assert work("wrap-first", harbor, 0)["sha"].endswith(north_cursor)
    work("ctrl-last", harbor, 1)
    work("ctrl-second", harbor, 2)
    for name in ("ctrl-first", "ctrl-back"):
        assert work(name, harbor, 0)["sha"].endswith(north_cursor)
    persisted(harbor, 0)

    # A linked tab edits its family's name, never the neighboring same-name
    # checkout. Invalid input and IME keys must leave the editor open.
    launch("restart|tab 1|reading-south|cue-pick 1|south-cursor|multi 0,2|batch|"
           "nav-context-alias 2|editor|nav-alias " + "x" * 65 + "|long|nav-alias " + ALIAS +
           "|pending|nav-editor-keys|composing|nav-cancel|discarded|nav-context-alias 2|"
           f"again|nav-alias {ALIAS}|typed-name|nav-save|aliased")
    assert screen("editor")["navAliasOpen"] and not screen("editor")["navAliasText"]
    assert screen("long")["navAliasOpen"] and not screen("long")["navCanSave"]
    for name in ("pending", "composing"):
        assert screen(name)["navAliasOpen"] and screen(name)["navAliasText"] == ALIAS, name
    for name in ("discarded", "aliased"):
        row = work(name, harbor, 2)
        assert row["selectedRows"] == [0, 2] and row["rows"] == screen("batch")["rows"], name
    assert screen("discarded")["navAliases"] == ["", "", ""]
    assert screen("aliased")["navAliases"] == [ALIAS, "", ALIAS]
    north = original["target"]
    labels = screen("aliased")["tabs"]
    assert ALIAS in labels[0] and "main" in labels[0] and labels[1] == "atlas"
    assert ALIAS in labels[2] and "coast" in labels[2]
    for path, tip in zip(harbor, screen("aliased")["navTabTips"]):
        place = next(row["location"] for row in baseline["entries"] if row["location"]["path"] == path)
        assert all(text in tip for text in (place["name"], place["branch"], path,
                                           place["family"].removeprefix("sha256:")[:8]))
    assert persisted(harbor, 2)["aliases"] == [
        dict(family=north["family"], instance=north["instance"], name=ALIAS)
    ]

    # Same display name, distinct families. Both raw paths and the original
    # branch names must remain discoverable in the chooser and Manager.
    decomposed = unicodedata.normalize("NFD", ALIAS)
    launch("reopened|manager|library|m-alias south/atlas|edit-south|"
           f"nav-alias {ALIAS}|second-name|nav-save|saved|m-find {ALIAS}|alias-match|m-clear|"
           f"unfiltered|m-work|twins|nav-cmd-t|plus|nav-check-tab-focus|guarded|plus-find {decomposed}|by-alias|"
           "plus-find atlas|by-folder|plus-find south/Atlas Review|by-path|plus-find feature/coast|"
           "by-branch|plus-close|no-change|tab-plus|button|plus-find review/night-sky|"
           "korean|plus-enter|added|nav-close 3|closed-extra")
    all_atlas = sorted(paths(0, 1, 2, 3))
    assert sorted(screen("alias-match")["mgrVisible"]) == all_atlas
    for name in ("by-alias", "by-folder"):
        assert sorted(screen(name)["plusRows"]) == all_atlas
    assert screen("by-path")["plusRows"] == paths(3)
    assert screen("by-branch")["plusRows"] == paths(1)
    assert screen("korean")["plusRows"] == paths(5)
    for name in ("twins", "no-change"):
        row = work(name, harbor, 2)
        assert row["navAliases"] == [ALIAS] * 3 and len(set(row["tabs"])) == 3, name
        assert all(ALIAS in label for label in row["tabs"]), name
        assert all(part in label for part, label in zip(("north", "south", "coast"), row["tabs"])), name
        assert row["viewing"] != row["target"], name
    assert work("added", harbor + paths(5), 5)["navAliases"] == [ALIAS, ALIAS, ALIAS, ""]
    assert work("closed-extra", harbor, 1)["navReopen"]
    manager = persisted(harbor, 1)
    assert len(manager["aliases"]) == 2
    assert len({item["family"] for item in manager["aliases"]}) == 2
    assert expected[TABS[1]]["head"] in launch("", CHECKOUT / "desktop/trial.command")

    # A family key alone cannot prove that an alias belongs to this
    # instance. Simulate a stale alias in a separate, closed profile copy.
    stale = output / "stale-alias"
    stale.mkdir()
    copy = saved()
    aliases = copy["manager"]["aliases"]
    left = next(item for item in aliases if item["family"] == north["family"])
    right = next(item for item in aliases if item["family"] != north["family"])
    assert left["instance"] != right["instance"]
    left["instance"] = right["instance"]
    (stale / "session.json").write_text(json.dumps(copy))
    launch("stale-alias", profile=stale)
    assert work("stale-alias", harbor, 1)["navAliases"] == ["", ALIAS, ""]

    # Reopen history is private to this run and layout. Clearing one alias
    # leaves the second intact. An empty tab strip still owns the same draft.
    launch("same-tabs|nav-context-alias 1|existing|nav-clear|blank-name|nav-cancel|kept|"
           "nav-context-alias 1|clear-again|nav-clear|confirm|nav-save|removed|"
           "nav-close 0|short|quick 1|away|quick 0|back|tab 0|at-pin|nav-cmd-w|left-two|"
           "nav-cmd-w|last|nav-cmd-w|none|nav-reopen|one-back|nav-reopen|two-back|nav-reopen|all-back")
    assert not work("same-tabs", harbor, 1)["navReopen"]
    assert screen("existing")["navAliasText"] == ALIAS and not screen("blank-name")["navAliasText"]
    assert work("kept", harbor, 1)["navAliases"] == [ALIAS] * 3
    assert work("removed", harbor, 1)["navAliases"] == [ALIAS, "", ALIAS]
    short = work("short", paths(2, 1), 1)
    assert short["navReopen"] and short["tabs"] == ["atlas", ALIAS]
    assert not work("away", night, 2)["navReopen"]
    work("back", harbor, 1)
    for name, tabs, viewed in (
        ("left-two", paths(2, 1), 2), ("last", paths(1), 1), ("none", [], None),
        ("one-back", paths(1), 1), ("two-back", paths(2, 1), 2), ("all-back", harbor, 0),
    ):
        work(name, tabs, viewed)
    assert screen("none")["editable"] and not screen("none")["rows"]
    assert screen("all-back")["sha"].endswith(north_cursor)
    assert not screen("all-back")["navReopen"]
    assert len(persisted(harbor, 0)["aliases"]) == 1

    # Search can legitimately redraw the log during text composition.
    # Only the text editor should receive these keys. The driver checks
    # marked text, focus and blocked menu actions before composition ends.
    typing = output / "typing"
    typing.mkdir()
    (typing / "session.json").write_text(json.dumps(saved()))
    launch("before-draft|nav-input draft|draft-keys|find Atlas Demo|before-search|"
           "nav-input search|search-keys|manager|typing-manager|m-find feature/coast|"
           "before-manager|nav-input manager|manager-keys|m-clear|cleared|"
           "m-context-forget 별빛 정원|forget-prompt|m-keep|kept-folder|"
           "m-context-open 별빛 정원|opened-folder", profile=typing)
    for earlier, later in (("before-draft", "draft-keys"), ("before-search", "search-keys"),
                           ("before-manager", "manager-keys")):
        for key in ("query", "message", "files", "working", "mgrTabs", "mgrGroups",
                    "mgrTab", "mgrTarget", "mgrRegistered", "mgrSelected", "mgrVisible"):
            assert screen(earlier)[key] == screen(later)[key], (later, key)
        assert not screen(later)["navAliasOpen"] and not screen(later)["mgrPrompt"], later
    assert work("search-keys", harbor, 0)["query"] == "Atlas Demo"
    assert screen("typing-manager")["mgrVisible"] == paths(0, 2, 4)
    assert screen("manager-keys")["mgrVisible"] == paths(1)
    prompt = screen("forget-prompt")
    assert prompt["mgrAllowed"] and folders[4] in prompt["mgrPrompt"]
    assert sorted(screen("kept-folder")["mgrRegistered"]) == sorted(folders)
    assert work("opened-folder", harbor + paths(4), 4)["sha"].endswith(expected[TABS[4]]["head"])
    edited = read(typing / "session.json")
    assert edited["target"] == original["target"] and edited["drafts"] == original["drafts"]
    assert edited["manager"]["entries"] == baseline["entries"]
    assert [space["paths"] for space in edited["manager"]["spaces"]] == groups

    # A closed tab remembers the checkout that supplied it. Make the
    # recorded instance stale in a private profile without moving any Git
    # files. A different checkout must never take its place on reopen.
    replaced = output / "replaced"
    replaced.mkdir()
    copy = saved()
    for record in copy["manager"]["entries"] + copy["visits"]:
        if record["location"]["path"] == folders[1]:
            record["location"]["instance"] = right["instance"]
    (replaced / "session.json").write_text(json.dumps(copy))
    launch("old-identity|find Atlas Demo|before-close|multi 0,2|preserved|nav-close 2|"
           "without-stale|nav-reopen|denied", profile=replaced)
    denied = work("denied", paths(0, 2), 0)
    assert "Tab not opened" in denied["status"] and denied["navReopen"]
    for key in ("query", "selectedRows", "rowPaths", "rows", "changes"):
        assert denied[key] == screen("preserved")[key], key
    rejected = read(replaced / "session.json")
    assert rejected["space"] == paths(0, 2) and rejected["drafts"] == original["drafts"]
    assert rejected["manager"]["entries"] == copy["manager"]["entries"]
    for profile in (state, typing, stale, replaced):
        assert not (profile / "fetch.json").exists() and not (profile / "work-run.json").exists()
    result = dict(registered=len(folders), spaces=len(groups), restored=north_cursor,
                  protected_draft=True, duplicate_aliases=True, stale_reopen_blocked=True,
                  control_tab_order=[screen(s)["mgrTab"] for s in ("ctrl-last", "ctrl-first", "ctrl-second", "ctrl-back")],
                  single_alias=short["tabs"][1],
                  guarded_editors=4, cancelled_forget=True, entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified Work tab gestures, Ctrl-Tab cycling, reopen order, family aliases, search and draft isolation.")


if __name__ == "__main__":
    run(qa_output())
