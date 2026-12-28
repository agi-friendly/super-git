"""Exercise the no-argument launchers, including Manager before the second tab."""

import json
import os
from pathlib import Path
import shutil
import subprocess

from dogfood import CHECKOUT, qa_output
from fixture import git
from verify import APP, PROBE, read
from verify_locate import create, snapshot


TABS = ("Map 1k", "Harbor 10k", "Routes 100k")
COUNTS = (1000, 10000, 100000)
DRAFT = "Review the route before departure"

# Only the final executable in the disposable checkout is intercepted. Record
# what a normal launch actually passed, even if the launcher rebuilt its env.
# The signed app can check the first page. Only Probe can drive the controls.
SHIM = """#!/usr/bin/python3 -I
import json
import os
from pathlib import Path
import sys
import time

case = json.loads(Path(__file__).with_name("launch.json").read_text())
env = os.environ
assert sys.argv[1:] == case["args"], sys.argv[1:]
assert env.get("SUPER_GIT_DESKTOP_HOME") == case["state"]
assert env.get("SUPER_GIT_DEMO_ROOT") == case["demo"]
assert Path(env["HOME"]).resolve().is_relative_to(Path(case["output"]))
if case["demo"]:
    assert env["HOME"] == str(Path(case["demo"]) / ".home")
    assert env["GIT_ALLOW_PROTOCOL"] == "" and env["GIT_TERMINAL_PROMPT"] == "0"
with open(case["record"], "x") as stream:
    json.dump(dict(argv=sys.argv[1:], state=env["SUPER_GIT_DESKTOP_HOME"],
                   demo=env.get("SUPER_GIT_DEMO_ROOT"), binary=case["binary"]), stream)
if case["actions"]:
    env.update(FIXTURE=case["fixture"], EVIDENCE=case["screens"], ACTIONS=case["actions"],
               STARTED=str(time.time()), SELECTION_PROBE="1")
os.execv(case["binary"], [case["binary"], "--check", *sys.argv[1:]])
"""


def stage_launchers(folder):
    tests = folder / "desktop/tests"
    tests.mkdir(parents=True)
    for source in (CHECKOUT / "desktop/tests").glob("*.py"):
        shutil.copy2(source, tests)
    for name in ("practice.command", "workspace.command", "trial.command"):
        shutil.copy2(CHECKOUT / "desktop" / name, tests.parent)
    shim = folder / APP.relative_to(CHECKOUT)
    shim.parent.mkdir(parents=True)
    for name in ("desktop-catalog", "desktop-reader"):
        shutil.copy2(APP.parent / name, shim.parent)
    shim.write_text(SHIM)
    shim.chmod(0o700)
    return shim


def run(output):
    output.mkdir(mode=0o700, parents=True)
    home, screens = output / "home", output / "screens"
    home.mkdir()
    screens.mkdir()
    data = output / "Profile Data"
    demo = data / "demos/practice-history-v1"
    repos, state = demo / "repos", demo / "state"
    workspace = data / "workspaces/manual-v1/state"
    manual = output / "My Repositories"
    paths = [str(repos / tab) for tab in TABS]
    checkout = output / "Launch Copy"
    shim = stage_launchers(checkout)
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "TMPDIR": str(home), "CFFIXED_USER_HOME": str(home), "SUPER_GIT_DOGFOOD_ROOT": str(data),
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
    }

    def launch(label, command, actions=""):
        practice = command == "practice"
        record = output / (label + "-launch.json")
        case = dict(args=["--tabs", *paths] if practice else ["--workspace"],
                    state=str(state if practice else workspace), demo=str(repos) if practice else None,
                    output=str(output), record=str(record), screens=str(screens), actions=actions,
                    fixture=str(repos if practice else manual), binary=str(PROBE if actions else APP))
        shim.with_name("launch.json").write_text(json.dumps(case))
        result = subprocess.check_output([checkout / "desktop" / (command + ".command")],
                                         cwd=home, env=env, text=True, timeout=180)
        assert read(record)["binary"] == case["binary"]
        return result

    def screen(name):
        return read(screens / (name + ".json"))

    # Start via the signed executable before driving the same profile with
    # Probe. A successful first page alone says nothing about unvisited tabs.
    first = launch("first", "practice")
    before = {path: snapshot(Path(path)) for path in paths}
    histories = []
    for path, count in zip(paths, COUNTS):
        rows = git(Path(path), "rev-list", "--topo-order", "--parents", "HEAD").decode().splitlines()
        assert len(rows) == count
        histories.append([row.split() for row in rows])
    assert histories[0][0][0] in first and not workspace.exists()
    initial = read(state / "session.json")
    assert initial["space"] == paths and len(initial["visits"]) == 1
    assert initial["visits"][0]["location"]["path"] == paths[0]
    entries = initial["manager"]["entries"]
    assert [row["location"]["path"] for row in entries] == paths
    for entry in entries:
        assert entry["available"] and entry["main"]
        assert all(entry["location"][key] for key in ("family", "gitDir", "instance", "memberId"))

    actions = (
        "start|manager|unvisited|m-refresh|checked|m-browse all|all|m-plus|blank|m-browse all|clean|"
        "m-plus|untouched|m-work|no-edits|manager|again|"
        "m-plus|editing|m-name Journeys|named|m-browse all|paused|m-resume|resumed|m-cancel|cancelled|"
        f"m-work|back|type {DRAFT}|draft"
    )
    for i in range(len(paths)):
        if i:
            actions += f"|tab {i}|tab-{i}"
        actions += f"|auto-edge|scroll-{i}|jump-down|oldest-{i}|jump-up|newest-{i}"
    launch("navigate", "practice", actions + "|manager|visited|m-work|return|jump-down|saved")

    for name in ("unvisited", "checked", "all", "clean", "again", "cancelled", "visited"):
        row = screen(name)
        assert row["mgrCheckStatus"] == "Checked · 3 worktrees", name
        assert row["mgrVisible"] == paths and not row["mgrMissing"], name
        assert not row["mgrCanAdd"] and not row["mgrPaused"] and not row["mgrResumeVisible"], name
        assert not row["mgrGroups"] and row["mgrTabs"] == paths, name
    assert screen("paused")["mgrPaused"] and screen("paused")["mgrResumeVisible"]
    assert screen("resumed")["mgrInput"] == "Journeys" and screen("resumed")["mgrCompact"]

    def check_log(name, tab, offset=0, length=100, draft=DRAFT):
        row = screen(name)
        expected = histories[tab]
        assert row["profile"] == "DEMO" and not row["canOpenFolder"], name
        assert row["mgrTab"] == tab and row["mgrTabs"] == paths, name
        assert not row["mgrMissing"] and not any("⚠" in label for label in row["tabs"]), name
        assert row["mgrTarget"] == paths[0] and row["message"] == draft and not row["saveWarning"], name
        assert row["rowPaths"] == [paths[tab]] * length and row["actualHead"] == expected[0][0], name
        assert [[item["sha"], *item["parents"]] for item in row["rows"]] == expected[offset:offset + length], name
        assert len(row["graph"]) == length and row["windowOffset"] == offset, name
        if offset:
            assert row["windowTotal"] == len(expected) and row["selectedRows"] == [length - 1], name
        assert row["sha"].endswith(expected[-1 if offset else 0][0]), name

    check_log("start", 0, draft="")
    check_log("no-edits", 0, draft="")
    assert "mgrPaused" not in screen("no-edits")
    check_log("back", 0, draft="")
    for i, count in enumerate(COUNTS):
        check_log(f"tab-{i}" if i else "draft", i)
        check_log(f"scroll-{i}", i, length=200)
        check_log(f"oldest-{i}", i, offset=count - 100)
        check_log(f"newest-{i}", i, length=200)
    check_log("saved", 2, offset=COUNTS[-1] - 100)
    assert histories[2][-1][0] in launch("restart", "practice")
    launch("resume", "practice", "restored|number 1|first-tab|number 2|second-tab")
    check_log("restored", 2, offset=COUNTS[-1] - 100)
    check_log("first-tab", 0)
    check_log("second-tab", 1)
    assert not workspace.exists()

    # Verify the real launcher path as well as the standalone bridge tests.
    # The open snapshot follows Harbor while Changes stays pinned to Map.
    launch("versions", "practice",
           "harbor|changes|compare|change-path routes/산책 길.md|staged-patch|"
           "change-side unstaged|working-patch|changes-back|log-again|"
           "files-open|revision|files-show-routes|directory|files-show-산책 길.md|committed-file|"
           "files-history|lineage|files-diff-0|rename-patch|files-close|back-again")
    for name in ("compare", "staged-patch", "working-patch"):
        assert screen(name)["changeTarget"] == paths[0] and screen(name)["changeOpen"]
        assert screen(name)["message"] == DRAFT and not screen(name)["files"]
    def edits(name):
        return [line for line in screen(name)["changePatch"].splitlines()
                if line.startswith(("+", "-")) and not line.startswith(("+++", "---"))]
    assert edits("staged-patch") == ["-A0", "+A1"]
    assert edits("working-patch") == ["-A1", "+A2", "-B0", "+B1"]
    for name in ("harbor", "log-again", "back-again"):
        check_log(name, 1)
    committed = screen("committed-file")["fileView"]
    assert committed["checkout"] == paths[1] and committed["sha"] == histories[1][0][0]
    assert committed["readOnly"] and committed["preview"].splitlines()[::13] == ["A0", "B0"]
    edge = screen("lineage")["fileView"]["history"][0]
    assert edge["status"] == "R100" and edge["previousLabel"] == "routes/walk.md"
    assert "rename from routes/walk.md" in screen("rename-patch")["fileView"]["preview"]
    assert {path: snapshot(Path(path)) for path in paths} == before

    # The separate Workspace launcher may open real folders. Supply only
    # disposable picker results and prove it cannot inherit the demo session.
    untouched = snapshot(demo)
    manual.mkdir()
    (manual / ".home").mkdir()
    picked = create(manual / "Garden")
    added = create(manual / "Pier")
    pristine = snapshot(manual)
    assert "MY WORKSPACE" in launch("empty", "workspace")
    launch("choose", "workspace", "empty|folder-pick Garden|garden|manager|choose|m-add Pier|added|"
           "m-open Pier|pier")
    empty = screen("empty")
    assert empty["profile"] == "MY WORKSPACE" and empty["canOpenFolder"] and not empty["mgrTabs"]
    assert screen("garden")["sha"].endswith(picked) and screen("choose")["mgrCanAdd"]
    assert screen("added")["mgrAccepted"] == [str(manual / "Pier")]
    assert added in launch("reopen", "workspace")
    launch("personal", "workspace", "personal")
    for name in ("pier", "personal"):
        row = screen(name)
        assert row["canOpenFolder"] and row["sha"].endswith(added) and not row["message"]
        assert row["rowPaths"] == [str(manual / "Pier")] and row["mgrTarget"] == str(manual / "Garden")
    assert str(repos) not in (workspace / "session.json").read_text()
    assert snapshot(manual) == pristine and snapshot(demo) == untouched
    result = dict(commits=COUNTS, captures=len(list(screens.glob("*.json"))),
                  git_entries=sum(len(items) for items in before.values()) + len(pristine),
                  launches=len(list(output.glob("*-launch.json"))), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified both no-argument launchers, Manager before tab switches, log jumps and isolated restarts.")


if __name__ == "__main__":
    run(qa_output())
