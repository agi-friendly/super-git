"""Exercise the native catalog and status with built-in Git performance settings."""

import json
import os
from pathlib import Path
import subprocess
import time

import monitor_index
from discovery_fixture import checkout, entry, snapshot
from dogfood import CHECKOUT, external_path, qa_output
from fixture import git
from manager_fixture import build_family
from verify import PROBE, read
from verify_discovery_parity_ui import disconnect, identities
from verify_monitor_settings import BOTH, install_guard


ROOT = "projects"
SEED = "projects/01-maps/atlas"
MAIN = "projects/02-harbor/Harbor"
LINKED = "projects/02-harbor/Evening Review"
BROKEN = "projects/02-harbor/Archive"
EXISTING = [SEED] + [f"projects/01-maps/Route {i:02}" for i in range(1, 100)]
ARRIVALS = [MAIN, LINKED] + [f"projects/02-harbor/Pier {i:02}" for i in range(1, 25)]
MESSAGE = "Check the last evening ferry"


def create(root):
    root = external_path(root)
    root.mkdir(mode=0o700, parents=True, exist_ok=False)
    (root / ".home").mkdir()
    # An already registered family fills the first batch. The next batch
    # must still expose a whole new family and a genuine missing admin.
    checkout(root / SEED)
    for i, name in enumerate(EXISTING[1:], 1):
        git(root / SEED, "worktree", "add", "-q", "-b", f"route/{i}", str(root / name))
    build_family(root / MAIN, root / LINKED, "review/evening", "harbor")
    for i, name in enumerate(ARRIVALS[2:], 1):
        git(root / MAIN, "worktree", "add", "-q", "-b", f"review/pier-{i}", str(root / name))
    git(root / MAIN, "worktree", "add", "-q", "-b", "archive", str(root / BROKEN))
    disconnect(root, BROKEN, "retired")

    expected = {}
    for name in (MAIN, LINKED):
        tree = root / name
        (tree / "draft.txt").write_text(f"Stage {name}\n")
        git(tree, "add", "--", "draft.txt")
        (tree / "draft.txt").write_text(f"Working {name}\n")
        (tree / "notes.txt").write_text("Confirm the departure time\n")
        if name == LINKED:
            (tree / "guide.md").write_text("Review the ferry terminal\n")
        row = entry(tree)
        raw = git(tree, "status", "--porcelain=v1", "-z", "-uall")
        row["changes"] = [(r[3:], r[0], r[1]) for r in raw.decode().split("\0") if r]
        expected[name] = row

    admins = {root / name: Path(row["git_dir"]) for name, row in expected.items()}
    admins[root / SEED] = root / SEED / ".git"
    monitor_index.record_sources(root.parent, admins)
    # Capture independent Git answers first. Do not run a fixture Git command
    # on the enabled family after this point, even to read the config back.
    config = root / MAIN / ".git/config"
    with config.open("a") as stream:
        stream.write(BOTH)
    assert not (config.parent / "config.worktree").exists()
    assert not any((config.parent / "worktrees").glob("*/config.worktree"))
    return expected


def guarded_path(output):
    # The shared guard checks the overrides and private status directory
    # before forwarding any PATH-based read to the installed Git.
    tools = external_path(output) / "tools"
    tools.mkdir()
    (output / "tmp").mkdir()
    install_guard(tools, output)
    return str(tools) + os.pathsep + os.environ["PATH"]


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, screens = output / "repos", output / "screens"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    indexes = monitor_index.live_stamps(output)
    home = root / ".home"
    env = {
        "PATH": guarded_path(output), "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "TMPDIR": str(output / "tmp"),
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "FIXTURE": str(root), "EVIDENCE": str(screens),
    }

    def launch(profile, actions, binary=PROBE):
        settings = dict(env, SUPER_GIT_DESKTOP_HOME=str(output / profile),
                        STARTED=str(time.time()), ACTIONS=actions)
        try:
            return subprocess.check_output([binary, "--check", "--workspace"], cwd=home,
                                           env=settings, text=True, timeout=150)
        finally:
            unsafe = output / "unsafe"
            assert not unsafe.exists(), ("Unprotected Git call blocked", unsafe.read_text())
            assert snapshot(root) == before, "The app changed checkout or Git data"
            assert monitor_index.live_stamps(output) == indexes, "The app changed an index identity"

    def screen(name):
        return read(screens / (name + ".json"))

    def session(profile):
        return read(output / profile / "session.json")

    def paths(names):
        return {str(root / name) for name in names}

    def status(name, target):
        row = screen(name)
        assert row["mgrTarget"] == str(root / target), name
        actual = [(f["path"], f["index"], f["worktree"]) for f in row["changes"]]
        assert actual == expected[target]["changes"] and row["editable"], name

    launch("direct", f"blank|manager|start|m-add {LINKED}|family|m-open {MAIN}|main-log")
    direct = identities(session("direct"))
    assert set(direct) == paths(ARRIVALS)
    assert screen("main-log")["sha"].endswith(expected[MAIN]["head"])
    status("main-log", MAIN)
    for name in (MAIN, LINKED):
        row = direct[str(root / name)]
        assert row["branch"] == expected[name]["branch"] and row["gitDir"] == expected[name]["git_dir"]
        assert row["main"] == (name == MAIN)

    # Choose one linked checkout without importing its 25 siblings. A
    # restored tab and a second explicit selection must preserve this scope.
    launch("scan", f"empty|manager|browse|m-add {SEED};{ROOT}|known|m-scan|first|"
           f"m-scan-continue|continued|m-scan-pick {LINKED}|picked|m-register|single|"
           f"m-find review/evening|match|m-open {LINKED}|linked-log|type {MESSAGE}|"
           "typed|pick 0|draft|cue-pick 2|reading")
    first = screen("first")
    assert first["scanMarkers"] == first["scanBatch"] == 100 and first["scanRemaining"] == 27
    assert first["scanCanContinue"] and not first["scanNew"] and not first["scanChecked"]
    assert len(first["scanRows"]) == 100 and all(r["status"] == "Registered" for r in first["scanRows"])
    assert set(first["mgrRegistered"]) == paths(EXISTING)
    assert set(screen("continued")["scanNew"]) == paths(ARRIVALS)
    assert not screen("continued")["scanCanRegister"]
    assert screen("picked")["scanChecked"] == [str(root / LINKED)]
    assert set(screen("single")["mgrRegistered"]) == paths(EXISTING + [LINKED])
    assert screen("linked-log")["sha"].endswith(expected[LINKED]["head"])
    status("linked-log", LINKED)
    cursor = expected[LINKED]["commits"][2]["sha"]
    saved = session("scan")
    assert saved["target"]["path"] == str(root / LINKED)

    launch("scan", f"restart|manager|restored|m-add {LINKED}|again|m-rescan 1|page|"
           "m-scan-continue|remaining|m-scan-all|selected|m-register|complete|m-work|returned|"
           "overview|overview-open|ov-close|after")
    for name in ("restart", "restored", "again"):
        assert set(screen(name)["mgrRegistered"]) == paths(EXISTING + [LINKED]), name
    assert set(screen("remaining")["scanNew"]) == paths(ARRIVALS) - paths([LINKED])
    assert set(screen("selected")["scanChecked"]) == set(screen("remaining")["scanNew"])
    for name in ("continued", "remaining"):
        row = screen(name)
        assert row["scanMarkers"] == 127 and row["scanBatch"] == 27 and not row["scanPartial"]
        assert not row["scanChecked"] and not row["scanReviewable"]
        skipped = [r for r in row["scanRows"] if r["status"] == "Skipped"]
        assert len(skipped) == 1 and skipped[0]["path"] == str(root / BROKEN)
        assert "missing" in skipped[0]["detail"].lower()

    final = session("scan")
    scoped = identities(final)
    assert set(scoped) == paths(EXISTING + ARRIVALS)
    assert {path: scoped[path] for path in direct} == direct
    for field in ("target", "drafts", "space", "visits"):
        assert saved[field] == final[field], field
    for name in ("reading", "restart", "returned", "after"):
        row = screen(name)
        assert row["sha"].endswith(cursor) and row["files"] == ["draft.txt"], name
        assert row["message"] == MESSAGE and row["mgrTabs"] == [str(root / LINKED)], name
        status(name, LINKED)
    summary, = screen("overview-open")["overview"]
    assert not summary.get("statusError") and not summary["error"]
    assert (summary["staged"], summary["unstaged"], summary["untracked"]) == (1, 2, 1)
    assert cursor in launch("scan", "", CHECKOUT / "desktop/trial.command")
    assert session("scan") == final
    guarded = (output / "commands").read_text().splitlines()
    assert {"status", "worktree", "rev-parse", "ls-files"}.issubset(guarded)
    result = dict(markers=127, registered=100, continued=27, direct_matches=len(direct), missing=1,
                  selective=1, restored=cursor, preserved_drafts=True, guarded_reads=len(guarded),
                  unchanged=True, entries=len(before))
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified 100 existing, 26 monitored checkouts and one missing admin, "
          "read-only status, selective registration and draft restoration.")


if __name__ == "__main__":
    run(qa_output())
