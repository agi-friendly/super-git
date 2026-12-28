"""Extra Git data and independent checks for the macOS Manager branch example."""

import json
import os
from pathlib import Path
import stat
import subprocess
import sys

import organizer
import practice


def _family(profile, env):
    root = profile.parent
    if (sys.platform != "darwin" or profile.name != "profile"
            or root.parent.parts[-3:] != ("branch-manager", "organizer", "v1")
            or not any(root.name == prefix or root.name.startswith(prefix + "-")
                       for prefix in ("practice-v1", "practice-check"))
            or env.get("GIT_ALLOW_PROTOCOL") != "" or env.get("GIT_OPTIONAL_LOCKS") != "0"):
        raise ValueError("Expected the isolated Manager branch example.")
    for folder in (root, profile, root / "repos"):
        organizer.private(folder)
    _, north, _, first, second, _ = organizer.members(profile)
    return {"main": north, "review-1": first, "review-2": second}


def _git(tree, env, *args, data=b""):
    command = [practice.git_executable(env["PATH"]), "-c", "maintenance.auto=false",
               "-c", "gc.auto=0", "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", *args]
    return subprocess.run(command, cwd=tree, env=dict(env, GIT_CEILING_DIRECTORIES=str(tree.parent)),
                          input=data, check=True, stdout=subprocess.PIPE, timeout=30).stdout.decode("utf-8")


def extend(profile: Path, env: dict) -> None:
    """Called once between creating the six examples and sealing them."""
    family = _family(profile, env)
    if practice.dogfood.metadata(profile.parent / "examples.sha256") is not None or any(profile.iterdir()):
        raise ValueError("Never extend an existing example.")
    organizer.digest(profile.parent / "repos")
    north = family["main"]
    garden = family["review-1"] / "garden.txt"
    if garden.read_bytes() != b"north\n":
        raise ValueError("Expected the original linked example.")

    # The new history starts at main without advancing any existing tip.
    # Opposite date orders and varying offsets expose string-based date sorts.
    stream = bytearray()
    for number in range(1, 125):
        parent = "refs/heads/main" if number == 1 else f":{number - 1}"
        author_zone, commit_zone = ("+0900", "-0700") if number % 2 else ("-0400", "+0530")
        title = "별빛 정원 · <b>North & South</b>" if number == 2 else f"Survey route {number:03}"
        message = f"{title}\n".encode()
        content = f"Route {number:03}\n".encode()
        stream.extend((
            f"commit refs/heads/route/{number:03}\nmark :{number}\n"
            f"author Guide <guide@example.invalid> {1710000000 - number * 3600} {author_zone}\n"
            f"committer Surveyor <surveyor@example.invalid> {1720000000 + number * 3600} {commit_zone}\n"
            f"data {len(message)}\n"
        ).encode() + message)
        stream.extend(f"from {parent}\nM 100644 inline route.txt\ndata {len(content)}\n".encode() + content + b"\n")
    _git(north, env, "fast-import", "--quiet", "--done", data=stream + b"done\n")

    # Keep all six checked-out branches without an upstream for the existing
    # Overview check. Only the comparison branch tracks this local example ref.
    _git(north, env, "remote", "add", "origin", "https://example.invalid/garden.git")
    _git(north, env, "update-ref", "refs/remotes/origin/main", "refs/heads/main")
    _git(north, env, "branch", "--set-upstream-to=origin/main", "route/120")
    _git(north, env, "worktree", "lock", str(family["review-2"]))
    garden.write_bytes(b"Pending garden edit\n")


def _checkouts(family, env, head):
    results = {}
    main_dir = family["main"] / ".git"
    for branch, tree in family.items():
        admin = Path(_git(tree, env, "rev-parse", "--absolute-git-dir").rstrip("\n"))
        if branch == "main":
            if admin != main_dir:
                raise ValueError("Unexpected primary Git directory.")
        elif admin.parent != main_dir / "worktrees":
            raise ValueError("Unexpected linked Git directory.")
        if (_git(tree, env, "symbolic-ref", "HEAD").strip() != f"refs/heads/{branch}"
                or _git(tree, env, "rev-parse", "HEAD").strip() != head):
            raise ValueError("Unexpected checkout HEAD.")
        changes = _git(tree, env, "status", "--porcelain=v1", "-z", "--untracked-files=all")
        if changes != (" M garden.txt\0" if branch == "review-1" else ""):
            raise ValueError("Unexpected example changes.")
        locked = (admin / "locked").is_file()
        if locked != (branch == "review-2"):
            raise ValueError("Unexpected example lock state.")
        results[branch] = dict(main=branch == "main", locked=locked, status="dirty" if changes else "clean")
    return results


def verify(profile: Path, env: dict, report: dict) -> None:
    """Check the primary hidden-window report against the sealed examples, never renderer paths."""
    family = _family(profile, env)
    repos = profile.parent / "repos"
    stamp = profile.parent / "examples.sha256"
    info = stamp.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.getuid() or info.st_size != 64:
        raise ValueError("Invalid example seal.")
    seal = stamp.read_text(encoding="ascii")
    if organizer.digest(repos) != seal:
        raise ValueError("Branch examples changed before verification.")

    north = family["main"]
    tips = {}
    for line in _git(north, env, "show-ref", "--heads").splitlines():
        sha, name = line.split(" ")
        tips[name.removeprefix("refs/heads/")] = sha
    routes = [f"route/{n:03}" for n in range(1, 125)]
    expected = {*family, *routes, "file-statistics"}
    if report["selectedFiles"]:
        expected.add("viewer-tour")
    if tips.keys() != expected:
        raise ValueError("Incomplete branch example.")
    main = tips["main"]
    chain = _git(north, env, "rev-list", "--reverse", "refs/heads/route/124").splitlines()
    if chain != [main, *(tips[name] for name in routes)]:
        raise ValueError("Unexpected route history.")
    upstream = _git(north, env, "rev-parse", "--symbolic-full-name", "route/120@{upstream}").strip()
    if upstream != "refs/remotes/origin/main" or _git(north, env, "rev-parse", upstream).strip() != main:
        raise ValueError("Unexpected upstream.")
    trees = _checkouts(family, env, main)
    metadata = {}
    for line in _git(north, env, "log", "--branches", "--no-walk", "--format=%H%x00%s%x00%aI%x00%cI").splitlines():
        sha, subject, authored, committed = line.split("\0")
        metadata[sha] = dict(subject=subject, authoredAt=authored, committedAt=committed)

    # Count branch names, not unique commits. The three registered worktrees
    # have the same tip but different changes, locks and registration identities.
    def comparison(base):
        ancestors = set(_git(north, env, "rev-list", tips[base]).splitlines())
        count = sum(sha in ancestors for sha in tips.values())
        return dict(base=base, baseSha=tips[base], reachable=count), ancestors

    initial, reachable = comparison("main")
    alternate, _ = comparison("route/120")
    sample = []
    for branch in ("main", "review-1", "review-2", "route/002", "route/120"):
        sha = tips[branch]
        checkout = trees.get(branch, dict(main=False, locked=False, status="none"))
        sample.append(dict(branch=branch, sha=sha, merged=sha in reachable,
                           upstream=upstream if branch == "route/120" else None, **metadata[sha], **checkout))
    expected_report = dict(**initial, repo=report["ids"][1], rows=len(tips), worktrees=len(trees),
                           sample=sample, comparison=alternate, denied=4)
    # JSON comparison also rejects a numeric 0/1 in place of a boolean.
    if json.dumps(report["branches"], sort_keys=True) != json.dumps(expected_report, sort_keys=True):
        raise ValueError("The Manager branch report disagrees with Git.")
    if organizer.digest(repos) != seal:
        raise ValueError("Branch examples changed during verification.")
