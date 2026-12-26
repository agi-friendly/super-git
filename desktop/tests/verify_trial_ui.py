"""Drive the packaged chooser, both profiles and real Git without activating a window."""

import json
import os
import subprocess
import time

from dogfood import CHECKOUT, qa_output
from fixture import git
from verify import APP, PROBE, read
from verify_commit import create
from verify_fetch import check_updates, expected, snapshot as fetch_snapshot
from verify_selective import entries, staged
from verify_locate import snapshot


COMMAND = CHECKOUT / "desktop/trial.command"


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    home, data, workspace, screens = (output / name for name in ("home", "Sample Data", "workspace", "screens"))
    home.mkdir()
    screens.mkdir()
    profile = data / "trial/example"
    state, repos = profile / "state", profile / "repos"
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_HOME": str(home / "cli"), "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "GIT_ALLOW_PROTOCOL": "",
        "SUPER_GIT_DESKTOP_HOME": str(workspace), "SUPER_GIT_DOGFOOD_ROOT": str(data),
    }

    def launch(binary, *args, actions="", fail=False, cwd=home):
        settings = dict(env, FIXTURE=str(repos), EVIDENCE=str(screens), ACTIONS=actions, STARTED=str(time.time()))
        result = subprocess.run([binary, "--check", *args], cwd=cwd, env=settings,
                                capture_output=True, text=True, timeout=90)
        if fail:
            assert result.returncode == 1 and "Example unavailable" in result.stderr
            assert str(output) not in result.stderr
        else:
            if result.returncode:
                print(result.stderr)
            result.check_returncode()
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    # Neither a Finder-style start nor opening the chooser touches a profile.
    assert "Open Example Space Open My Workspace" in launch(COMMAND)
    assert "Open My Workspace" in launch(PROBE)
    for flags in (["--exampel"], ["--workspace", "--example"], ["--example", "."]):
        refused = subprocess.run([COMMAND, "--check", *flags], cwd=home, env=env, capture_output=True, timeout=15)
        assert refused.returncode == 2
    assert not workspace.exists() and not data.exists()
    launch(PROBE, "--trial", "--workspace", actions="empty")
    empty = screen("empty")
    assert empty["profile"] == "MY WORKSPACE" and empty["canOpenFolder"]
    assert not empty["rows"] and not empty["message"] and not empty["changes"]
    assert not data.exists() and not (workspace / "session.json").exists()
    untouched = snapshot(workspace)

    # First launch through the user command must build its own example. No
    # external preparation script or active project is available in the cwd.
    initial = launch(COMMAND, "--example")
    assert "Checkpoint new 4 new" in initial and "Viewing all Checked out develop" in initial, initial
    before = snapshot(repos)
    original = {p.name: p.read_bytes() for p in (profile / ".trial-ready.json", state / "linked-work.json",
                                                  state / "review-checkpoints.json")}
    atlas, comet = repos / "atlas", repos / "comet"
    merge = git(atlas, "rev-parse", "refs/remotes/origin/main").decode().strip()
    partner = git(comet, "rev-parse", "HEAD").decode().strip()
    assert merge in initial
    assert git(atlas, "symbolic-ref", "--short", "HEAD").strip() == b"develop"
    launch(PROBE, "--trial", "--example", actions=(
        "example|jump|partner|back|return|type Check the ferry connection|typed|pick 0|draft|"
        "review|commit-preview|cancel|cancelled|new-cues|cued|new-next|shared|cue-enter|patch|close-detail|log"))
    start = screen("example")
    assert start["profile"] == "EXAMPLE SPACE" and not start["canOpenFolder"]
    assert len(start["tabs"]) == 4 and start["actualBranch"] == "develop"
    assert start["refScope"] == "all" and start["checkExample"] and start["newCount"] == 4
    assert start["sha"].endswith(merge) and len(start["rows"]) == 100
    assert screen("partner")["sha"].endswith(partner) and screen("return")["sha"].endswith(merge)
    assert start["target"] == screen("partner")["target"]
    assert screen("draft")["files"] == ["draft.txt"]
    preview = screen("commit-preview")
    assert not preview["confirm"] and "Evening walk" in preview["diff"] and "last bus" not in preview["diff"]
    patch = screen("patch")
    assert patch["selectedPath"].startswith("shared/") and patch["commitID"] != merge
    assert patch["patch"].encode() == git(atlas, "diff", "--full-index", patch["commitID"] + "^", patch["commitID"])
    assert screen("log")["sha"].endswith(patch["commitID"])
    assert patch["commitID"] in launch(APP, "--example")
    launch(PROBE, "--example", actions=(
        "restored|overview|overview|fetch|fetch-preview|fetch-close|refreshed|ov-close|after-overview|"
        "work|work|close-work|after-work|past|past|past-close|after-history"))
    restored, review = screen("restored"), screen("fetch-preview")
    for field in ("tabs", "target", "sha", "message", "files", "refScope", "checkState", "newCount"):
        assert restored[field] == screen("log")[field], field
    assert restored["message"] == "Check the ferry connection"
    assert review["fetchMode"] == "review" and not review["fetchCanExecute"]
    assert review["fetchStates"].count("Ready") == 2 and not any(review["fetchChecked"])
    assert snapshot(workspace) == untouched and snapshot(repos) == before
    for name, content in original.items():
        assert (profile / name if name.startswith(".") else state / name).read_bytes() == content

    # Exercise the independent workspace on a different synthetic linked
    # checkout. No example environment or CLI registry is inherited.
    example_files = snapshot(profile)
    other = output / "workspace-examples"
    _, chosen, _, _ = create(other)
    pristine = snapshot(other)
    tip = git(chosen, "rev-parse", "HEAD").decode().strip()
    assert tip in launch(COMMAND, "--workspace", ".", cwd=chosen)
    launch(PROBE, "--trial", "--workspace", actions="personal|type Check the route|edit|pick 0|selected")
    assert tip in launch(APP, "--workspace")
    launch(PROBE, "--trial", "--workspace", actions="resume")
    current = screen("resume")
    assert current["profile"] == "MY WORKSPACE" and current["canOpenFolder"]
    assert current["message"] == "Check the route" and current["files"] == ["guide.md"]
    assert current["target"] == screen("personal")["target"] and current["sha"].endswith(tip)
    assert current["checkState"] == "unset" and not current["badges"]
    saved = read(workspace / "session.json")
    assert saved["target"]["path"] == str(chosen) and saved["target"]["instance"]
    assert str(data) not in json.dumps(saved) and not (home / "cli").exists()
    env["SUPER_GIT_DESKTOP_HOME"] = str(state)
    assert "separate from example data" in launch(APP, "--workspace")
    env["SUPER_GIT_DESKTOP_HOME"] = str(workspace)
    assert snapshot(profile) == example_files and snapshot(other) == pristine
    assert snapshot(repos) == before
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()

    # Interrupted setup or a replaced profile cannot cause an implicit reset,
    # a fallback to another root or a launch of the personal session.
    env["SUPER_GIT_DOGFOOD_ROOT"] = str(output / "broken")
    partial = output / "broken/trial/example"
    partial.mkdir(parents=True)
    (partial / "keep").write_text("retained\n")
    preserved, unchanged = snapshot(partial), snapshot(workspace)
    launch(COMMAND, "--example", fail=True)
    assert snapshot(partial) == preserved and snapshot(workspace) == unchanged
    env["SUPER_GIT_DOGFOOD_ROOT"] = str(other / "city/new")
    launch(APP, "--example", fail=True)
    assert snapshot(other) == pristine
    assert snapshot(profile) == example_files and snapshot(workspace) == unchanged
    # Keep the read-only proof intact. A second disposable example exercises
    # real writes through review sheets, never on the reusable user profile.
    data = output / "Reviewed Actions"
    env["SUPER_GIT_DOGFOOD_ROOT"] = str(data)
    repos = data / "trial/example/repos"
    launch(APP, "--example")
    clients = ("atlas", "Atlas Review", "comet")
    initial_fetch = fetch_snapshot(repos, clients)
    updates = expected(repos, clients)
    empty_tree = snapshot(repos / "empty")
    launch(PROBE, "--example", actions=(
        "prepared|type Check the departures|message|pick 0|picked|overview|requests|fetch|choose|"
        "fetch-toggle 0|selected-a|fetch-toggle 1|selected-b|fetch-execute|fetched|fetch-close|overview-after"))
    assert screen("fetched")["fetchStates"][:2] == ["Updated", "Updated"]
    check_updates(repos, initial_fetch, updates)
    assert snapshot(repos / "empty") == empty_tree
    target = repos / "atlas"
    head = git(target, "rev-parse", "HEAD").decode().strip()
    expected_tree = entries(target, head)
    expected_tree["draft.txt"] = entries(target)["draft.txt"]
    protected = {name: snapshot(repos / name) for name in ("comet", "Atlas Review", "Atlas Notes", "remotes")}
    launch(PROBE, "--example", actions=(
        "after-fetch|ref-head|actual|review|pending|ack|approved|commit|committed|target|new-head"))
    assert screen("after-fetch")["message"] == "Check the departures"
    assert screen("after-fetch")["files"] == ["draft.txt"] and not screen("pending")["confirm"]
    committed = git(target, "rev-parse", "HEAD").decode().strip()
    assert screen("new-head")["sha"].endswith(committed) and committed != head
    assert git(target, "rev-parse", "HEAD^").decode().strip() == head
    assert entries(target, committed) == expected_tree and staged(target) == ["route notes.md"]
    assert b"last bus" in (target / "draft.txt").read_bytes()
    assert b"last bus" not in git(target, "show", "HEAD:draft.txt")
    post_write = snapshot(repos)
    assert committed in launch(COMMAND, "--example")
    assert snapshot(repos) == post_write
    for name, old in protected.items():
        assert snapshot(repos / name) == old
    assert snapshot(profile) == example_files and snapshot(workspace) == unchanged
    evidence = dict(example=merge, related=partner, restored=patch["commitID"], workspace=tip,
                    approved_commit=committed, parent=head, fetched={name: oid for (name, ref), oid in updates.items()
                                                                   if ref.endswith("/main")},
                    example_entries=len(before), workspace_entries=len(pristine), unchanged=True)
    (output / "verified.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print("Verified chooser, linked histories, patch, approved local fetch and commit, restart, isolation and refused roots.")


if __name__ == "__main__":
    run(qa_output())
