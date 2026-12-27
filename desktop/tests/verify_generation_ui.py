"""Exercise checkout replacement across the offscreen Work, Manager and Overview UI."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import time

from discovery_fixture import entry, snapshot
from dogfood import qa_output
from fetch_fixture import clone, seed
from fixture import git
from morning_fixture import incoming
from verify import PROBE, read
from verify_overview_ui import wait_for_selection


LINK = "Atlas Review"
MESSAGE = "Preserve the original route"
FILE = "route.txt"
ORIGINAL = "First crossing"


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    main, remote, link = root / "atlas", root / "origin.git", root / LINK
    base = seed(remote, "Harbor guide")
    tip = incoming(remote, base, 9, "Atlas Demo", "Evening service", "evening.md", "Return at dusk.\n")
    git(remote, "update-ref", "refs/heads/review", tip)
    clone(remote, main, "main")
    git(main, "branch", "review", base)
    git(main, "branch", "-q", "--set-upstream-to=origin/review", "review")
    git(main, "worktree", "add", "-q", str(link), "review")
    (link / FILE).write_text(ORIGINAL + "\n")
    return entry(link), tip


def replace(root, prior):
    # Preserve the original directories so neither inode can be reused. Git
    # recreates both paths, with the very same branch and upstream as before.
    link, admin = root / LINK, Path(prior["git_dir"])
    assert admin.parent == root / "atlas/.git/worktrees"
    link.rename(root / "saved-folder")
    admin.rename(root / "saved-admin")
    git(root / "atlas", "worktree", "add", "-q", str(link), "review")
    (link / FILE).write_text("Replacement crossing\n")
    (link / "replacement-only.txt").write_text("Not part of the original draft.\n")
    current = entry(link)
    for key in ("path", "branch", "head", "git_dir", "common_dir"):
        assert current[key] == prior[key], key
    assert git(link, "rev-parse", "--symbolic-full-name", "@{u}").strip() == b"refs/remotes/origin/review"


def verify_blocked(row):
    assert row["fetchStates"] == ["Blocked"], row["fetchDetails"]
    assert row["fetchChecked"] == [False] and not row["fetchCanExecute"] and not row["authOpen"]


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = output / "repos"
    original, tip = create(root)
    home = root / ".home"
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "TMPDIR": str(output),
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "FIXTURE": str(root),
    }
    before = snapshot(root)

    def launch(profile, actions, direct=False):
        folder = output / profile
        screens = folder / "screens"
        screens.mkdir(parents=True, exist_ok=True)
        settings = dict(env, SUPER_GIT_DESKTOP_HOME=str(folder / "state"), EVIDENCE=str(screens),
                        STARTED=str(time.time()), ACTIONS=actions)
        args = [PROBE, "--check", "--workspace"]
        if direct:
            args.append(root / LINK)
        subprocess.run(args, cwd=home, env=settings, check=True, stdout=subprocess.DEVNULL, timeout=60)

    def screen(profile, name):
        return read(output / profile / "screens" / (name + ".json"))

    def saved(profile):
        return read(output / profile / "state/session.json")

    # The positive controls use the same staging preview and offline Fetch
    # review as a real workspace. No confirmation or connection is requested.
    sessions = {}
    for profile in ("direct", "once", "tracked"):
        steps = ""
        if profile != "direct":
            steps = "blank|manager|catalog|m-add atlas|registered|"
            if profile == "tracked":
                steps += "m-track atlas|scope|f-preview|preview|f-approve|enrolled|"
            steps += f"m-find {LINK}|found|m-open {LINK}|"
        launch(profile, steps + f"work|type {MESSAGE}|typed|pick 0|selected|stage-review|review|"
               "cancel|returned|overview|healthy|fetch|plans|fetch-toggle 0|checked|fetch-close|done",
               direct=profile == "direct")
        assert snapshot(root) == before
        selected = screen(profile, "selected")
        assert selected["stageEnabled"] and selected["working"] == [FILE]
        assert selected["trackedFamilies"] == int(profile == "tracked")
        assert ORIGINAL in screen(profile, "review")["diff"]
        assert screen(profile, "healthy")["overview"][0]["untracked"] == 1
        assert screen(profile, "checked")["fetchCanExecute"]
        sessions[profile] = saved(profile)
        pin = sessions[profile]["target"]
        assert pin["path"] == original["path"] and pin["gitDir"] == original["git_dir"]
        assert pin.get("memberId") and pin == sessions[profile]["visits"][0]["location"]
        if profile != "direct":
            entries = sessions[profile]["manager"]["entries"]
            assert next(item["location"] for item in entries if not item["main"]) == pin
        assert sessions[profile]["drafts"][0]["location"] == pin
        assert sessions[profile]["drafts"][0]["message"] == MESSAGE
        assert sessions[profile]["drafts"][0]["files"][0]["path"] == FILE

    # Simulate an older direct-open profile. Reading today's path cannot
    # establish the generation at which yesterday's draft was created.
    legacy = saved("direct")
    for location in (legacy["target"], legacy["drafts"][0]["location"], legacy["visits"][0]["location"]):
        location.pop("memberId", None)
    legacy_folder = output / "legacy/state"
    legacy_folder.mkdir(parents=True)
    (legacy_folder / "session.json").write_text(json.dumps(legacy))

    # The incoming row is already on screen when the checkout changes.
    # Opening it or requesting a plan must not inherit the cached snapshot.
    screens = output / "tracked/screens"
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, "tracked", "resumed|overview|visible|ov-pick 0|ready|"
                              "ov-drift|refused|fetch|stale-plans")
        wait_for_selection(screens, pending)
        assert snapshot(root) == before
        assert screen("tracked", "ready")["ovFocused"] == tip
        replace(root, original)
        after = snapshot(root)
        (screens / "continue").touch()
        pending.result()
    assert snapshot(root) == after
    refused = screen("tracked", "refused")
    assert "patch" not in refused and "Cannot inspect" in refused["ovNotice"]
    verify_blocked(screen("tracked", "stale-plans"))

    launch("legacy", "prior")
    restored = screen("legacy", "prior")
    assert restored["message"] == MESSAGE and not restored["commitEnabled"]
    # A review button may remain available to explain the refusal. Even a
    # second launch after the pin is refreshed cannot authorize old files.
    if restored["stageEnabled"]:
        launch("legacy", "relaunch|stage-review|rejected")
        denied = screen("legacy", "rejected")
        assert "diff" not in denied and "identity" in denied["status"].lower()
    else:
        launch("legacy", "relaunch")
        assert not screen("legacy", "relaunch")["stageEnabled"]
    assert saved("legacy")["drafts"][0]["message"] == MESSAGE
    assert snapshot(root) == after

    for profile, session in sessions.items():
        launch(profile, "restart|manager|verified|m-work|back|overview|unavailable|fetch|blocked")
        assert snapshot(root) == after
        for name in ("restart", "back"):
            work = screen(profile, name)
            assert not work["editable"] and not work["stageEnabled"] and not work["commitEnabled"]
            assert not work["rows"] and not work["changes"] and "diff" not in work
        if profile == "tracked":
            assert screen(profile, "verified")["mgrFamilyStates"][original["path"]] == "changed"
        overview = screen(profile, "unavailable")
        row, = overview["overview"]
        assert row["error"] and "untracked" not in row and not overview["ovMatches"]
        assert not overview["ovCanOpen"] and not overview["ovCanInspect"]
        verify_blocked(screen(profile, "blocked"))
        current = saved(profile)
        for key in ("target", "drafts", "space"):
            assert current[key] == session[key], (profile, key)
        assert session["target"]["memberId"] == sessions["tracked"]["target"]["memberId"]

    # A fresh profile can open the replacement. This proves that the
    # refusal above was tied to the old checkout, not a damaged fixture.
    launch("new", "fresh", direct=True)
    fresh = screen("new", "fresh")
    assert fresh["editable"] and not fresh["message"] and not fresh["files"]
    assert {item["path"] for item in fresh["changes"]} == {FILE, "replacement-only.txt"}
    old, new = sessions["direct"]["target"], saved("new")["target"]
    assert old["memberId"] and new["memberId"] and old["memberId"] != new["memberId"]
    for key in ("family", "instance", "path", "branch", "gitDir"):
        assert old[key] == new[key], key
    assert snapshot(root) == after
    report = dict(profiles=list(sessions), legacy_review_blocked=True, stale_detail_blocked=True, stale_fetch_blocked=True,
                  unchanged=True, original_entries=len(before), replacement_entries=len(after))
    (output / "verified.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified direct, one-time and tracked checkout generations. All Git fingerprints match.")


if __name__ == "__main__":
    run(qa_output())
