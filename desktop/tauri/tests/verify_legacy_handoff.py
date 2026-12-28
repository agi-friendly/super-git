"""Offline macOS rehearsal only. No input paths and no existing profiles.

Build desktop/build.sh --tests and desktop/tauri/package-macos.sh first.
Run with python3 -IB and an explicit, private SUPER_GIT_DOGFOOD_ROOT.
"""

from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

TAURI = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TAURI), str(TAURI / "tests"), str(TAURI.parent / "tests")]
import practice
from fixture import git
from manager_fixture import build_family
from verify import PROBE
from verify_reader import fingerprint
from verify_workspace_changes import OFFLINE


REF = "refs/heads/main"
NAMES = ("north/atlas", "north/Atlas Review")
MESSAGE = "Review tide table · 한글"
# The selected commit on the named branch differs from B's HEAD reading.
# Reorder live tabs after saving the second space to catch conflated lists.
ACTIONS = (
    "empty|manager|start|m-add north/atlas|added|m-open north/atlas|main|type " + MESSAGE +
    "|typed|pick 0|mixed|manager|tabs|m-find feature/coast|found|m-check north/Atlas Review|"
    "linked|m-clear|both|m-as|new|m-name Morning|named|m-apply|created|manager|enter|m-plus|"
    "create|m-name Evening|named2|m-find feature/coast|search|m-check north/Atlas Review|one|"
    "m-clear|again|m-check north/atlas|pair|m-apply|saved|tab 0|view-b|cue-pick 2|head-b|refs|"
    "refs-list|ref-choose refs/heads/main|branch|cue-pick 0|scope|manager|live-tab|m-tabs|live|"
    "m-row 0|first|m-down|first-later|m-apply|position"
)


def appkit(root, profile, actions):
    screens = root / "observations"
    screens.mkdir(exist_ok=True)
    env = practice.isolated(root / "home")
    env.update(PATH=os.environ["PATH"], SUPER_GIT_HOME=str(root / "cli"),
               SUPER_GIT_DESKTOP_HOME=str(profile), SUPER_GIT_DOGFOOD_ROOT=str(root / "examples"),
               STARTED=str(time.time()), FIXTURE=str(root / "repos"), EVIDENCE=str(screens), ACTIONS=actions)
    subprocess.run([PROBE, "--check", "--workspace"], cwd=root / "home", env=env,
                   capture_output=True, check=True, timeout=180)
    return json.loads((screens / f"{actions.split('|')[-1]}.json").read_bytes())


def observe(root, restored=None):
    # Never ask Git about a path or revision expression from session.json.
    # Exact roots are known only because this process built both checkouts.
    repos = root / "repos"
    paths = [str(repos / name) for name in NAMES]

    def worker(source, op):
        with tempfile.TemporaryDirectory(dir=root / "home") as home:
            env = dict(OFFLINE, HOME=home, XDG_CONFIG_HOME=home, TMPDIR=home, LC_ALL="C",
                       PATH=str(practice.git_executable(os.environ["PATH"]).parent))
            result = subprocess.run([practice.APP, "--worker"], cwd=home, env=env, check=True,
                                    input=json.dumps([source, op]).encode(), capture_output=True, timeout=45)
            return json.loads(result.stdout)["Ok"]

    family = worker({"Folder": paths[0]}, {"Family": {"boundary": str(repos)}})
    assert len(family) == 2 and {row["path"] for row in family} == set(paths)
    entries = sorted(family, key=lambda row: paths.index(row["path"]))
    assert [row["main"] for row in entries] == [True, False]
    assert all(row["scope"] is None for row in entries)
    grants = [{"Member": dict(id=i, checkout=row, boundary=str(repos))} for i, row in enumerate(entries)]
    if restored is not None:
        assert restored == grants
        grants = restored
    pages = []
    for i, scope in ((0, "HEAD"), (1, "HEAD"), (1, REF)):
        identity = entries[i]["identity"]
        request = dict(repo=i, scope=scope, offset=0, snapshot=None, mode="page")
        page = worker(grants[i], {"Read": dict(identity=identity, request=request)})
        assert (page["identity"], page["repo"], page["scope"]) == (identity, i, scope)
        assert page["branch"] == entries[i]["branch"] and not page["shallow"] and page["next"] is None
        pages.append(page)
    pin, = worker(grants[0], "Catalog")
    assert pin["head"] == pages[0]["head"] and pin["identity"] == entries[0]["identity"]
    assert worker(grants[0], "ReviewFamily") == family
    return entries, pages, pin


def plan(old, entries, pages, pin):
    """Admit only this direct-registration fixture. Reject unmodeled state."""
    manager = old["manager"]
    assert set(old) == {"drafts", "visits", "space", "manager", "target", "refHistory"}
    assert set(manager) == {"version", "active", "viewing", "spaces", "entries"} and manager["version"] == 1
    locations = [dict(path=e["path"], name=e["name"], gitDir=e["git_dir"], branch=e["branch"],
                      family=e["family"], instance=e["instance"], memberId=e["member_id"]) for e in entries]
    a, b = locations
    paths = [a["path"], b["path"]]
    assert manager["entries"] == [dict(main=i == 0, location=loc, available=True) for i, loc in enumerate(locations)]
    assert old["target"] == a and manager["viewing"] == b["path"] and old["space"] == paths
    morning, evening = manager["spaces"]
    assert uuid.UUID(morning["id"]) != uuid.UUID(evening["id"]) and evening["id"] == manager["active"]
    spaces = []
    for space, order in ((morning, paths), (evening, paths[::-1])):
        assert set(space) == {"id", "name", "paths", "lastViewed"}
        assert space["paths"] == order and space["lastViewed"] == order[0]
        spaces.append(dict(name=space["name"], members=list(map(paths.index, order)),
                           last=paths.index(space["lastViewed"])))

    draft, = old["drafts"]
    # Confirm we really had a mixed choice. Its old path and versions
    # remain only in the closed source and its copy.
    assert draft == dict(location=a, head=pin["head"], message=MESSAGE,
                         files=[dict(index="A", worktree="M", conflict=False, path="draft.txt")])
    linked, main = old["visits"]
    for visit, loc in ((linked, b), (main, a)):
        assert set(visit) == {"location", "selection"} and visit["location"] == loc
    history, = old["refHistory"]
    bookmark, = history["bookmarks"]
    scope = dict(kind="ref", name=REF)
    assert history == dict(location=b, current=scope, bookmarks=[
        dict(scope=dict(scope, snapshot=pages[2]["snapshot"]), selection=bookmark["selection"])])
    assert linked["selection"] != bookmark["selection"]
    readings = []
    for page, selected in zip(pages, (main, linked, bookmark)):
        sha = selected["selection"]
        offset, = [i for i, row in enumerate(page["commits"]) if row["sha"] == sha]
        readings.append(dict(scope=page["scope"], sha=sha, offset=offset, first=0, pixel=0.0))
    return dict(entries=entries, readings=readings, spaces=spaces, tabs=list(map(paths.index, old["space"])),
                viewing=paths.index(manager["viewing"]), pin=pin, message=draft["message"])


def negatives(old, facts):
    cases = [
        ("commitReview", {"planId": "old"}), ("lastCommit", {}), ("manager.scanRoots", []),
        ("manager.entries.1.member", {}), ("manager.entries.1.location.memberId", "old"),
        ("manager.entries.0.location.instance", "old"), ("manager.entries.1.available", False),
        ("manager.entries.1.discoveredIn", {}), ("drafts.0.head", "0" * 40),
        ("drafts.0.workingOverrides", ["draft.txt"]), ("visits.0.selection", "1" * 40),
        ("refHistory.0.bookmarks.0.scope.snapshot", "a" * 64),
        ("refHistory.0.location.gitDir", "other"), ("manager.spaces.1.paths", old["space"]),
    ]
    for field, replacement in cases:
        bad = cursor = deepcopy(old)
        *parts, key = field.split(".")
        for part in parts:
            cursor = cursor[int(part)] if part.isdecimal() else cursor[part]
        cursor[key] = replacement
        try:
            plan(bad, *facts)
        except (AssertionError, ValueError):
            continue
        raise AssertionError(f"Accepted unsupported source field: {field}")
    return len(cases)


def native_tests():
    command = ["cargo", "test", "--locked", "--offline", "--release", "--no-run", "--message-format=json"]
    output = subprocess.check_output(command, cwd=TAURI)
    binary, = [row["executable"] for row in map(json.loads, output.splitlines())
               if row.get("executable") and row["profile"]["test"] and row["target"]["name"] == "super-git-log"]
    return binary


def replay(binary, root, proposal, phase, copy_id=""):
    # A native save has no Git dependency. Detect attempts separately
    # from fingerprint checks, since even failed calls may leave no trace.
    guard = root / "guard"
    marker = guard / "called"
    if phase == "interrupt":
        guard.mkdir()
        (guard / "git").write_text('#!/bin/sh\n: > "$HANDOFF_MARKER"\nexit 99\n')
        (guard / "git").chmod(0o700)
    env = dict(practice.isolated(root / "home"), PATH=str(guard),
               HANDOFF_MARKER=str(marker), HANDOFF_PHASE=phase, HANDOFF_ID=copy_id)
    result = subprocess.run([binary, "--ignored", "--exact", "--nocapture", "workspace::tests::handoff::private_copy"],
                            input=json.dumps(proposal).encode(), env=env, cwd=root,
                            check=True, stdout=subprocess.PIPE, timeout=30)
    assert not marker.exists() and b"1 passed" in result.stdout
    if phase in ("restart", "copy"):
        line, = [line for line in result.stdout.splitlines() if line.startswith(b"HANDOFF ")]
        return json.loads(line.removeprefix(b"HANDOFF "))


def verify_saved(state, report, proposal):
    saved = json.loads(state.read_bytes())
    layout = report["snapshot"]
    assert saved["roots"] == [] and len(saved["families"]) == 1
    assert saved["target"] == layout["target"] == 0
    assert saved["viewing"] == layout["viewing"] == proposal["viewing"] == 1
    assert saved["tabs"] == layout["tabs"] == proposal["tabs"]
    assert saved["spaces"] == layout["spaces"] and len(saved["spaces"]) == 2
    assert saved["active"] == layout["active"] == saved["spaces"][1]["id"]
    for space, expected in zip(saved["spaces"], proposal["spaces"]):
        assert (space["name"], space["members"], space["lastViewed"]) == (
            expected["name"], expected["members"], expected["last"])
    main, linked = saved["members"]
    assert [main["checkout"], linked["checkout"]] == proposal["entries"]
    assert not any(row.get("tracking") for row in saved["members"])
    assert [main["reading"], *linked["other_scopes"], linked["reading"]] == proposal["readings"]
    entry = main["checkout"]
    draft, = saved["drafts"]["records"]
    assert draft == dict(target=0, family=entry["family"], instance=entry["instance"], member_id=entry["member_id"],
                         message=MESSAGE, basis=dict(branch=entry["branch"], head=proposal["pin"]["head"]))


def main():
    if sys.platform != "darwin" or len(sys.argv) != 1 or not __debug__ or "SUPER_GIT_DOGFOOD_ROOT" not in os.environ:
        raise SystemExit("Requires macOS, explicit external root, no input arguments and enabled assertions.")
    os.umask(0o077)
    base = practice.dogfood_root()
    base.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="legacy-copy-", dir=base))
    print(f"Private handoff evidence: {output}", flush=True)
    binary = native_tests()
    root = output / "organizer/v1/practice-check-handoff"
    home = root / "home"
    home.mkdir(parents=True)
    repos = root / "repos"
    (repos / ".home").mkdir(parents=True)
    main, linked = [repos / name for name in NAMES]
    build_family(main, linked, "feature/coast", "coast")
    (main / "draft.txt").write_bytes(b"First version\n")
    git(main, "add", "--", "draft.txt")
    (main / "draft.txt").write_bytes(b"Second version\n")
    before = fingerprint(repos)
    original = output / "original"
    screen = appkit(root, original, ACTIONS)
    source = fingerprint(original)
    assert {p.name for p in original.iterdir()} == {"session.json", "session.lock"}
    assert fingerprint(repos) == before
    copy = output / "private-copy"
    copy.mkdir()
    session = copy / "session.json"
    shutil.copyfile(original / "session.json", session)
    assert session.read_bytes() == (original / "session.json").read_bytes()
    preserved = fingerprint(copy)
    data = json.loads(session.read_bytes())
    facts = observe(root)
    proposal = plan(data, *facts)
    assert screen["sha"].endswith(proposal["readings"][-1]["sha"]) and screen["message"] == MESSAGE
    rejected = negatives(data, facts)
    assert not (root / "profile").exists()
    replay(binary, root, proposal, "interrupt")
    assert not (root / "profile").exists()
    assert source == fingerprint(original) and preserved == fingerprint(copy) and before == fingerprint(repos)
    replay(binary, root, proposal, "save")
    state = root / "profile/workspace.json"
    saved = fingerprint(root / "profile")
    restored = replay(binary, root, proposal, "restart")
    verify_saved(state, restored, proposal)
    assert plan(data, *observe(root, restored["grants"])) == proposal
    assert saved == fingerprint(root / "profile")
    assert source == fingerprint(original) and preserved == fingerprint(copy) and before == fingerprint(repos)

    from profile_copy import check_copy
    product = check_copy(root, original, MESSAGE, proposal, binary, replay, verify_saved,
                         linked_head=facts[1][1]["head"])
    assert source == fingerprint(original) and preserved == fingerprint(copy) and before == fingerprint(repos)

    # AppKit may rewrite its own session on startup. Use a second private
    # copy to verify fallback without opening the original a second time.
    fallback = shutil.copytree(copy, output / "rollback")
    reopened = appkit(root, fallback, "reopened")
    assert reopened["sha"] == screen["sha"] and reopened["message"] == MESSAGE
    assert plan(json.loads((fallback / "session.json").read_bytes()), *facts) == proposal
    assert source == fingerprint(original) and preserved == fingerprint(copy) and before == fingerprint(repos)
    result = dict(product=product, checkouts=2, spaces=2, readings=proposal["readings"], refused=rejected,
                  gitItems=len(before), appkitCopyReopened=True, nativeRestart=True,
                  cancelledBeforePublication=True, retryPreservedBytes=True, gitOnPathDuringRetry=False,
                  binary=hashlib.sha256(practice.APP.read_bytes()).hexdigest(),
                  source=hashlib.sha256(session.read_bytes()).hexdigest())
    (output / "evidence.json").write_text(json.dumps(result, indent=2))
    print(json.dumps(result))


if __name__ == "__main__":
    main()
