"""Build large local histories and seed their exact verified checkout identities."""

import json
import os
from pathlib import Path
import subprocess

from dogfood import external_path
from fixture import git
from trial_fixture import location, store


SIZES = {"Map 1k": 1_000, "Harbor 10k": 10_000, "Routes 100k": 100_000}


# The same path is useful in both readers. Its committed version stays
# distinct from the two draft choices, with independent hunks at each end.
WALK = "routes/산책 길.md"


def walk_text(start, end):
    stops = "".join(f"Stop {i} · Follow the riverside path\n" for i in range(1, 13))
    return f"{start}\n{stops}{end}\n".encode()


def history(tree, count, env):
    tree.mkdir(mode=0o700)
    git(tree, "init", "-q", "-b", "main", "--template=")
    git(tree, "config", "user.name", "Atlas Demo")
    git(tree, "config", "user.email", "demo@example.invalid")
    # Keep setup options on the command line. Persisting either setting
    # would make Manager reject an otherwise valid checkout at first use.
    args = ["git", "-c", "gc.auto=0", "-c", "maintenance.auto=false", "fast-import", "--quiet", "--done"]
    with subprocess.Popen(args, cwd=tree, env=env, stdin=subprocess.PIPE) as process:
        for i in range(1, count + 1):
            # Put a merge at the bottom of a page and its second parent on
            # the next. A backdated descendant makes date-based jumps wrong.
            side = i % 200 == 100
            merge = i % 200 == 101
            branch = "side" if side else "main"
            parent = i - (3 if side else 2 if merge else 1)
            stamp = 1700000000 + i * 10 - (2_000_000 if i == 499 else 0)
            message = f"[{i:06d}] 지도 변경 / Adjust route {i % 107} on the west shore\n".encode()
            process.stdin.write((
                f"commit refs/heads/{branch}\nmark :{i}\n"
                f"author Author {i % 7} <author@example.invalid> {stamp - 1} +0900\n"
                f"committer Builder <test@example.invalid> {stamp} +0000\ndata {len(message)}\n"
            ).encode() + message)
            if parent:
                process.stdin.write(f"from :{parent}\n".encode())
            if merge:
                process.stdin.write(f"merge :{i - 1}\n".encode())
            if i == 1 or i % 379 == 0:
                process.stdin.write(b"M 100644 inline map.txt\ndata 8\njourney\n")
            if i == count - 54:
                data = walk_text("A0", "B0")
                process.stdin.write(f"M 100644 inline routes/walk.md\ndata {len(data)}\n".encode() + data + b"\n")
            if i == count - 28:
                process.stdin.write(f"R routes/walk.md {WALK}\n".encode())
            process.stdin.write(b"\n")
        process.stdin.write(b"done\n")
        process.stdin.close()
        if process.wait() != 0:
            raise ValueError("Practice history creation failed.")

    git(tree, "read-tree", "-m", "-u", "HEAD")
    (tree / "note.txt").write_text("Synthetic draft for the navigation test.\n")
    git(tree, "add", "note.txt")
    (tree / "note.txt").write_text("Later working version\n")
    if git(tree, "show", "HEAD:" + WALK) != walk_text("A0", "B0"):
        raise ValueError("Practice snapshot is incomplete.")
    (tree / WALK).write_bytes(walk_text("A1", "B0"))
    os.utime(tree / WALK, (1700000000, 1700000000))
    git(tree, "add", "--", WALK)
    (tree / WALK).write_bytes(walk_text("A2", "B1"))
    if int(git(tree, "rev-list", "--count", "HEAD")) != count:
        raise ValueError("Incomplete practice history.")


def verified_location(tree, helpers, env):
    def read(tool, **fields):
        binary = helpers / tool
        if binary.is_symlink() or not binary.is_file():
            raise ValueError("Missing practice reader. Rebuild the desktop app.")
        request = dict(path=str(tree), **fields)
        result = json.loads(subprocess.check_output([binary], cwd=tree.parent / ".home", env=env,
                                                    input=json.dumps(request).encode(), timeout=30))
        if not result["ok"]:
            raise ValueError(f"Practice checkout rejected by {tool}.")
        return result["data"]

    # Work and Manager have different contracts. Neither a successful
    # log nor a saved tab path alone establishes a catalog identity.
    catalog = read("desktop-catalog")
    if catalog["selected"] != str(tree) or len(catalog["entries"]) != 1:
        raise ValueError("Unexpected practice family.")
    row = catalog["entries"][0]
    if not row["main"] or not row["available"] or not row["instance"] or not row["member_id"]:
        raise ValueError("Practice checkout unavailable.")
    page = read("desktop-reader", expected_checkout=str(tree), metadata_only=True,
                family=row["family"], git_dir=row["git_dir"], expected_member_id=row["member_id"])
    if location(page) != location(row) or not page["head"] or page["path"] != str(tree):
        raise ValueError("The practice readers disagree on the checkout.")
    return location(page), page["head"]


def create(profile, helpers):
    profile = external_path(Path(profile))
    if any(profile.iterdir()):
        raise ValueError("Practice setup needs an empty profile.")
    root, state = profile / "repos", profile / "state"
    home = root / ".home"
    home.mkdir(mode=0o700, parents=True)
    state.mkdir(mode=0o700)
    env = dict(PATH=os.environ["PATH"], HOME=str(home), XDG_CONFIG_HOME=str(home),
               GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_CEILING_DIRECTORIES=str(root),
               GIT_ALLOW_PROTOCOL="", GIT_NO_LAZY_FETCH="1", GIT_TERMINAL_PROMPT="0")
    entries = []
    for name, count in SIZES.items():
        tree = root / name
        history(tree, count, env)
        place, head = verified_location(tree, helpers, env)
        if not entries:
            visit = dict(location=place, selection=head)
        entries.append(dict(location=place, main=True, available=True))
    paths = [entry["location"]["path"] for entry in entries]
    # Only the first checkout has actually been visited. The others
    # already have identities if the user opens Manager before their logs.
    manager = dict(version=1, entries=entries, spaces=[], viewing=paths[0])
    store(state / "session.json", dict(space=paths, manager=manager, visits=[visit], target=visit["location"]))
