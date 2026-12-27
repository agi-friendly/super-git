"""Create the unified desktop example once, using its packaged readers."""

import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import time
from uuid import uuid4

import checkpoint_fixture
from dogfood import dogfood_root, external_path
from fixture import git
from morning_fixture import incoming, track_main, upstream
from ref_fixture import TABS


READY = ".trial-ready.json"
ALL = {"kind": "all"}
IDENTITY = ("path", "git_dir", "family", "instance")
CHECKOUT = IDENTITY + ("branch", "head")


def store(path, value):
    # A failed first launch may leave a partial example. Never repair it
    # by replacing a session, checkout or activity record on a later run.
    with path.open("x") as file:
        os.fchmod(file.fileno(), 0o600)
        json.dump(value, file)


def check_tree(folder):
    # Check links before reading any nested state or Git pointer. A profile
    # must never redirect a later app launch to a file outside the example.
    for child in folder.iterdir():
        info = child.lstat()
        if info.st_uid != os.getuid():
            raise ValueError("Unexpected owner in the example profile.")
        if stat.S_ISDIR(info.st_mode):
            check_tree(child)
        elif not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise ValueError("Unexpected link or special file in the example profile.")


def pointer_bytes(path):
    if path.stat().st_size > 8192:
        raise ValueError("The linked example checkout changed.")
    return path.read_bytes()


def profile_identity(profile):
    # The app replaces JSON and index files atomically. Bind stable directories
    # instead, including the bare senders and the linked checkout's pointer.
    root = profile / "repos"
    check_tree(profile)
    for name in ("session.json", "review-checkpoints.json", "linked-work.json"):
        if not (profile / "state" / name).is_file():
            raise ValueError("The example state is incomplete.")
    linked = ("Atlas Review", "Atlas Notes")
    paths = [profile, profile / "state", root, root / ".home", root / "remotes"]
    for name in TABS + ("Atlas Notes",):
        paths.extend([root / name, root / name / ".git"])
    paths.extend(root / "remotes" / name for name in ("atlas.git", "comet.git"))
    # Resolve from the known admin directories, never from an untrusted
    # gitfile. An in-place edit keeps the same inode but can change its target.
    admins = root / "atlas/.git/worktrees"
    candidates = {os.fsencode(f"gitdir: {p}\n"): p for p in admins.iterdir() if p.is_dir()}
    pointers = [root / name / ".git" for name in linked]
    for pointer in pointers:
        admin = candidates.get(pointer_bytes(pointer))
        if (admin is None or pointer_bytes(admin / "gitdir") != os.fsencode(f"{pointer}\n")
                or pointer_bytes(admin / "commondir") != b"../..\n"):
            raise ValueError("The linked example checkout changed.")
        paths.append(admin)
    ids = []
    for path in paths:
        info = path.lstat()
        valid = stat.S_ISREG(info.st_mode) if path in pointers else stat.S_ISDIR(info.st_mode)
        if not valid or info.st_uid != os.getuid():
            raise ValueError("The example layout changed. Choose a fresh profile.")
        ids.append([info.st_dev, info.st_ino])
    return dict(version=1, profile=str(profile), ids=ids)


def location(page):
    return dict(path=page["path"], gitDir=page["git_dir"], family=page["family"],
                instance=page["instance"], memberId=page["member_id"], name=page["name"], branch=page["branch"])


def sender(root, name, branches, env):
    tree = root / name
    remote = root / "remotes" / (name + ".git")
    remote.mkdir()
    git(remote, "init", "-q", "--bare", "-b", "main", "--object-format=sha1")

    # Copy only the public example tips and their closure. Never link the
    # sender's files to a client or include its private draft and stash.
    revisions = "".join(tip + "\n" for tip in branches.values())
    pack = subprocess.check_output(["git", "pack-objects", "--revs", "--stdout"],
                                   cwd=tree, env=env, input=revisions.encode(), timeout=20)
    subprocess.run(["git", "index-pack", "--stdin"], cwd=remote, env=env, input=pack,
                   stdout=subprocess.DEVNULL, check=True, timeout=20)
    for branch, tip in branches.items():
        if branch == "main":
            tip = incoming(remote, tip, 16, "Evan Cole", "Add the last shuttle departure",
                           "shuttle.md", "The last shuttle leaves the pier for the observatory at 19:20.\n")
        git(remote, "update-ref", "refs/heads/" + branch, tip)
    git(tree, "config", "remote.origin.url", str(remote))


def create(profile, helpers):
    profile, helpers = external_path(Path(profile)), Path(helpers)
    if not helpers.is_absolute():
        raise ValueError("Expected an absolute packaged helper directory.")
    profile.mkdir(mode=0o700, parents=True, exist_ok=True)
    profile = profile.resolve()
    if profile.stat().st_uid != os.getuid() or any(profile.iterdir()):
        raise ValueError("Choose a new or empty example profile.")
    root, state = profile / "repos", profile / "state"
    root.mkdir(mode=0o700)
    state.mkdir(mode=0o700)
    checkpoint_fixture.create(root)
    home = root / ".home"
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "TMPDIR": str(home), "SUPER_GIT_DESKTOP_HOME": str(state), "SUPER_GIT_DEMO_ROOT": str(root),
    }

    def read(tool, request):
        binary = helpers / tool
        if binary.is_symlink() or not binary.is_file() or not os.access(binary, os.X_OK):
            raise ValueError(f"Missing packaged helper {tool}.")
        raw = subprocess.check_output([binary], cwd=home, env=env, timeout=30,
                                      input=json.dumps(request).encode())
        result = json.loads(raw)
        if not result["ok"]:
            raise ValueError(f"{tool} could not verify the generated example.")
        return result["data"]

    atlas, comet, review, _ = (root / name for name in TABS)
    git(atlas, "config", "branch.develop.remote", "origin")
    git(atlas, "config", "branch.develop.merge", "refs/heads/main")
    upstream(review, "review")
    git(atlas, "update-ref", "refs/remotes/origin/review", "refs/heads/review")
    track_main(comet, "HEAD")
    page = read("desktop-overview", dict(path=str(atlas)))
    request = {key: page[key] for key in CHECKOUT}
    request.update(scope=ALL, offset=0)
    initial = read("desktop-checkpoint", dict(request=request))["current"]
    added = checkpoint_fixture.advance(root)
    comparison = read("desktop-checkpoint", dict(request=request, baseline=initial))
    if comparison["state"] != "new" or comparison["new_ids"] != added:
        raise ValueError("The example checkpoint could not be verified.")
    scope = dict(ALL, snapshot=comparison["snapshot"])
    cues = read("desktop-cues", dict(request, scope=scope, shas=added, prefixes=["shared"]))
    if any(row["error"] for row in cues["rows"]) or [r["sha"] for r in cues["rows"] if r["matches"]] != added[:2]:
        raise ValueError("The example shared paths could not be verified.")

    (root / "remotes").mkdir()
    sender(root, "atlas", {"main": added[0], "review": git(review, "rev-parse", "HEAD").decode().strip()}, env)
    sender(root, "comet", {"main": git(comet, "rev-parse", "HEAD").decode().strip()}, env)
    pages = {path: read("desktop-overview", dict(path=str(path))) for path in (atlas, review, comet)}
    for group in ((atlas, review), (comet,)):
        targets = [{key: pages[path][key] for key in CHECKOUT + ("member_id", "upstream", "upstream_tip")} for path in group]
        plan = read("desktop-fetch", dict(action="preview", targets=targets))
        if plan["state"] != "ready" or plan["source"] != str(root / "remotes" / (group[0].name + ".git")):
            raise ValueError("The example local origin could not be verified.")

    # This is an explicit example link between the ferry and stargazing
    # schedules. It is not a commit receipt or evidence of an executed run.
    endpoints = []
    for tree, sha in ((atlas, added[0]), (comet, pages[comet]["head"])):
        endpoint = dict(location=location(pages[tree]), sha=sha)
        lookup = {key: pages[tree][key] for key in IDENTITY}
        if tree == atlas:
            endpoint["scope"] = lookup["scope"] = ALL
        tool = "desktop-ref-locate" if tree == atlas else "desktop-locate"
        if read(tool, dict(lookup, sha=sha))["state"] != "available":
            raise ValueError("The example commit link could not be verified.")
        endpoints.append(endpoint)
    link = dict(id=str(uuid4()), name="Winter stargazing trip", commits=endpoints)
    store(state / "linked-work.json", dict(version=1, groups=[link]))

    place = location(page)
    identity = {key: place[key] for key in ("path", "gitDir", "family", "instance", "branch")}
    identity["scope"] = ALL
    # Swift's default Date encoding counts seconds since 2001-01-01 UTC.
    example = dict(identity=identity, checkpoint=initial, date=time.time() - 978307200, example=True)
    store(state / "review-checkpoints.json", dict(version=1, entries=[example]))
    key = page["family"] + "/" + page["instance"]
    settings = dict(enabled=True, authors="", subjects="", noKey=False, paths={key: ["shared"]})
    bookmark = dict(scope=scope, selection=added[0])
    session = dict(target=place, visits=[dict(location=place, selection=page["head"])],
                   space=[str(root / name) for name in TABS], cues=settings,
                   refHistory=[dict(location=place, current=ALL, bookmarks=[bookmark])])
    store(state / "session.json", session)
    store(profile / READY, profile_identity(profile))


def ensure(profile, helpers):
    profile = external_path(Path(profile))
    if not profile.exists() or not any(profile.iterdir()):
        create(profile, helpers)
        return
    profile = profile.resolve()
    marker = profile / READY
    if (marker.is_symlink() or not marker.is_file() or marker.stat().st_nlink != 1
            or marker.stat().st_uid != os.getuid() or marker.stat().st_size > 16384
            or json.loads(marker.read_text()) != profile_identity(profile)):
        raise ValueError("Incomplete or replaced example. Existing files were preserved.")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        example = dogfood_root() / "trial/example"
        ensure(example, sys.argv[1])
        print(example)
    elif len(sys.argv) == 3:
        ensure(sys.argv[1], sys.argv[2])
    else:
        raise SystemExit("Usage: trial_fixture.py [example-profile] <packaged-helpers>")
