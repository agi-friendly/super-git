"""Drive the actual manager, quick switcher and pinned editor on local worktrees."""

import json
import os
import subprocess
import time

from dogfood import CHECKOUT, qa_output
from fixture import commit
from manager_fixture import TABS, create
from verify import APP, PROBE, launch as walkthrough, read
from verify_commit import init_repo
from verify_locate import snapshot


MESSAGE = "Check the tide chart"


def run(output):
    output.mkdir(parents=True)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    folders = [expected[name]["path"] for name in TABS]
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "FIXTURE": str(root),
        "EVIDENCE": str(screens),
    }

    def launch(actions, binary=PROBE):
        settings = dict(env, STARTED=str(time.time()), ACTIONS=actions)
        result = subprocess.run([binary, "--check", "--workspace"], env=settings, cwd=home,
                                check=True, stdout=subprocess.PIPE, text=True, timeout=75)
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    def paths(*indices):
        return [folders[i] for i in indices]

    def selected(name, index):
        assert screen(name)["sha"].endswith(expected[TABS[index]]["head"]), name

    def draft(name):
        record = screen(name)
        assert record["message"] == MESSAGE and record["files"] == ["draft.txt"], name
        assert record["mgrTarget"] == folders[0] and "north/atlas" in record["target"], name
        assert read(state / "session.json")["target"]["path"] == folders[0]

    # A file URL may use decomposed spelling even before the user visits
    # either Korean tab. Catalog lookup must not label those folders missing.
    walkthrough(PROBE, root, screens, output / "shortcuts", tabs=TABS, actions=(
        "six|manager|six-listed|m-done|six-back|tab 4|fifth|tab 5|sixth"))
    assert screen("six-listed")["mgrTabs"] == folders and not screen("six-listed")["mgrMissing"]
    selected("fifth", 4)
    selected("sixth", 5)
    assert snapshot(root) == before

    # Add a linked checkout first. The real primary must be visible above
    # the child, even though nobody has created a named space.
    launch("empty|manager|blank|m-add north/Atlas Review|registered|m-open north/Atlas Review|single")
    assert not screen("empty")["rows"] and not screen("empty")["mgrNames"]
    assert screen("registered")["mgrMain"] == paths(0)
    assert screen("registered")["mgrFocus"] == folders[1]
    assert screen("registered")["mgrVisible"] == paths(0, 1)
    assert screen("single")["mgrTabs"] == paths(1) and not screen("single")["mgrNames"]
    selected("single", 1)
    launch("again|manager|folded|m-add north/atlas;south/atlas;별빛 정원|all|"
           "m-find hotfix/tide|found|m-check south/Atlas Review|child|m-clear|clear|"
           "m-check north/atlas|added|m-check south/atlas|twins|m-check 별빛 정원|five|"
           "m-row 1|highlight|m-down|moved|m-as|save|m-name Harbor|named|m-apply|harbor")
    assert screen("all")["mgrMain"] == paths(0, 2, 4)
    assert screen("found")["mgrVisible"] == paths(3)
    assert screen("found")["mgrBranches"] == ["hotfix/tide"]
    assert screen("five")["mgrSelected"] == paths(1, 3, 0, 2, 4)
    harbor = paths(1, 0, 3, 2, 4)
    assert screen("harbor")["mgrTabs"] == harbor and screen("harbor")["mgrGroups"] == [harbor]
    assert screen("harbor")["mgrActive"] == "Harbor"
    launch("resume|overview|five-live|ov-close|back|tab 1|primary|pin|pinned|type " + MESSAGE +
           "|typed|pick 0|draft|tab 3|reading|cue-pick 2|older|manager|manager|m-plus|create|m-name Test|"
           "discard|m-cancel|cancelled|m-plus|new|m-name Night|night-name|m-find 야간|night-only|"
           "m-check 야간 검토|night-picked|m-find 별빛|garden|m-check 별빛 정원|shared|"
           "m-find hotfix|coast|m-check south/Atlas Review|preview|m-apply|night")
    assert len(screen("five-live")["overview"]) == 5
    assert all(not item["error"] for item in screen("five-live")["overview"])
    assert screen("cancelled")["mgrNames"] == ["Harbor"]
    assert screen("shared")["mgrSelected"] == paths(5, 4)
    assert screen("night")["mgrGroups"] == [harbor, paths(5, 4, 3)]
    selected("reading", 2)
    selected("night", 5)
    draft("reading")
    draft("night")
    assert screen("night")["mgrOutside"]
    assert snapshot(root) == before

    # Neither choosing another space nor a cancelled review can repin a draft.
    launch("outside|review|warning|cancel|kept|manager|order|m-space 1|selected-space|"
           "m-earlier|earlier|m-row 2|third|m-up|ordered|m-apply|updated|quick 1|home")
    assert "OUTSIDE" in screen("warning")["mgrWarning"] and not screen("warning")["confirm"]
    assert screen("earlier")["mgrNames"] == ["Night", "Harbor"]
    night = paths(5, 3, 4)
    assert screen("updated")["mgrGroups"] == [night, harbor]
    cursor = screen("reading")["rows"][2]["sha"]
    assert screen("older")["sha"].endswith(cursor) and screen("home")["sha"].endswith(cursor)
    draft("home")
    assert not screen("home")["mgrOutside"]
    assert cursor in launch("", CHECKOUT / "desktop/trial.command")
    launch("reopened|quick 0|shift|close-tab|temporary|quick 1|unaffected|quick 0|restored|"
           "manager|modify|m-row 0|close-first|m-close|pending|m-apply|temporary-again")
    for stage in ("reopened", "shift", "temporary", "unaffected", "restored", "temporary-again"):
        assert screen(stage)["mgrNames"] == ["Night", "Harbor"]
        assert screen(stage)["mgrGroups"] == [night, harbor]
        draft(stage)
    assert screen("shift")["mgrTabs"] == night and screen("restored")["mgrTabs"] == night
    assert screen("temporary")["mgrTabs"] == screen("temporary-again")["mgrTabs"] == paths(3, 4)
    assert screen("unaffected")["mgrTabs"] == harbor
    launch("temp-restart|manager|edit|m-update|confirm|m-apply|replaced|manager|members|m-space 1|"
           "saved|m-row 4|last|m-close|removed|m-apply|after-remove|quick 1|final")
    assert screen("temp-restart")["mgrTabs"] == paths(3, 4)
    assert screen("temp-restart")["mgrGroups"] == [night, harbor]
    assert screen("replaced")["mgrGroups"] == [paths(3, 4), harbor]
    groups = [paths(3, 4), harbor[:-1]]
    assert screen("after-remove")["mgrGroups"] == groups
    assert screen("final")["mgrTabs"] == harbor[:-1]
    assert cursor in launch("", APP)
    launch("resume-final|quick 0|night-final")
    draft("resume-final")
    assert screen("resume-final")["mgrGroups"] == groups
    saved = read(state / "session.json")
    assert saved["target"]["path"] == folders[0]
    assert saved["manager"]["spaces"][0]["paths"] == paths(3, 4)
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    # Showing an outside target temporarily must not suppress its warning.
    launch("before-show|target|shown|review|outside-review|cancel|cancel-review|close-tab|after-close|"
           "quick 0|reset|tab 0|active")
    assert screen("shown")["mgrGroups"] == groups and screen("shown")["mgrOutside"]
    assert "OUTSIDE SPACE" in screen("outside-review")["mgrWarning"]
    selected("active", 3)
    assert snapshot(root) == before
    proof = dict(before=len(before), cursor=cursor, unchanged=True, groups=groups, target=folders[0],
                 heads={n: expected[n]["head"] for n in TABS})
    (output / "verified.json").write_text(json.dumps(proof, indent=2, ensure_ascii=False))

    # An external move, then an unrelated checkout at the saved path. Each
    # transition is test setup, outside the measured read-only interval.
    removed = root / TABS[3]
    missing = root / "disconnected"
    removed.rename(missing)
    absent = snapshot(root)
    launch("missing|manager|unavailable|m-done|back-missing|quick 1|available|quick 0|still-missing")
    assert folders[3] in screen("unavailable")["mgrMissing"]
    for label in ("missing", "still-missing"):
        row = screen(label)
        assert not row["rows"] and row["mgrGroups"] == groups
        assert "missing" in row["status"].lower()
        draft(label)
    launch("offline|tab 1|other|tab 0|failed-tab|manager-reload|retry|close-tab|remaining|"
           "close-tab|empty-tabs")
    assert screen("failed-tab")["mgrTab"] == screen("retry")["mgrTab"] == 0
    assert "missing" in screen("retry")["status"].lower()
    assert screen("remaining")["mgrTabs"] == paths(4)
    assert not screen("empty-tabs")["rows"] and not screen("empty-tabs")["mgrTabs"]
    launch("empty-again|quick 0|restore-night|tab 0|missing-again")
    assert not screen("empty-again")["rows"] and not screen("empty-again")["mgrTabs"]
    draft("empty-again")
    assert snapshot(root) == absent
    init_repo(removed)
    commit(removed, "other.txt", "Unrelated checkout", 8)
    replaced = snapshot(root)
    launch("rejected|manager|replaced-path|m-done|back-rejected")
    assert not screen("rejected")["rows"] and folders[3] in screen("replaced-path")["mgrMissing"]
    assert screen("back-rejected")["mgrGroups"] == groups
    assert snapshot(root) == replaced
    print("Verified three families, six folders, two spaces, restart, temporary edits, explicit updates and missing or replaced paths.")


if __name__ == "__main__":
    run(qa_output())
