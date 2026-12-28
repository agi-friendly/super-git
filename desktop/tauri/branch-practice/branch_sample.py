"""Build a disposable family and check its complete report against Git."""

import os
from pathlib import Path
import subprocess
import unicodedata


LINKED = {
    "route/001": "Quiet Pier",
    "route/002": "별빛 정원",
    "route/003": "Locked Dock",
    "route/004": "Missing Jetty",
    "": "Detached Bay",
}


def git(tree, env, *args, data=b""):
    # Never contact the synthetic remote or refresh a live index during verification.
    isolated = dict(env, GIT_ALLOW_PROTOCOL="", GIT_OPTIONAL_LOCKS="0", GIT_NO_LAZY_FETCH="1",
                    GIT_CEILING_DIRECTORIES=str(tree.parent), GIT_TERMINAL_PROMPT="0",
                    GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_ATTR_NOSYSTEM="1")
    command = ["/usr/bin/git", "-c", "maintenance.auto=false", "-c", "gc.auto=0",
               "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", *args]
    return subprocess.run(command, cwd=tree, env=isolated, input=data, check=True,
                          stdout=subprocess.PIPE, timeout=30).stdout.decode("utf-8")


def create(root: Path, env: dict) -> None:
    """The launcher supplies a fresh directory checked by the external data guard."""
    if (not root.is_absolute() or root.is_symlink() or root.stat().st_uid != os.getuid()
            or root.stat().st_mode & 0o077 or any(root.iterdir())):
        raise ValueError("Branch practice needs a new empty private directory.")
    tree = root / "Harbor"
    tree.mkdir(mode=0o700)
    git(tree, env, "init", "-q", "--initial-branch=main", "--object-format=sha1", "--template=")

    # Route 062 is the common ancestor. Dates run in opposite directions and
    # offsets vary, so sorting ISO strings or reusing one timestamp is observable.
    stream = bytearray()
    for number in range(1, 126):
        branch = "main" if number == 125 else f"route/{number:03}"
        parent = 62 if branch == "main" else number - 1
        author_zone, commit_zone = ("+0900", "-0700") if number % 2 else ("-0400", "+0530")
        subject = f"Survey route {number:03}"
        if number == 2:
            subject = "별빛 정원 · <b>North & South</b>"
        elif branch == "main":
            subject = "Publish the harbor map"
        message = f"{subject}\n".encode()
        content = f"Route {number:03}\n".encode()
        stream.extend((
            f"commit refs/heads/{branch}\nmark :{number}\n"
            f"author Guide <guide@example.invalid> {1710000000 - number * 3600} {author_zone}\n"
            f"committer Surveyor <surveyor@example.invalid> {1720000000 + number * 3600} {commit_zone}\n"
            f"data {len(message)}\n"
        ).encode() + message)
        if parent:
            stream.extend(f"from :{parent}\n".encode())
        stream.extend(f"M 100644 inline route.txt\ndata {len(content)}\n".encode() + content + b"\n")
    git(tree, env, "fast-import", "--quiet", "--done", data=stream + b"done\n")
    git(tree, env, "read-tree", "-m", "-u", "HEAD")
    git(tree, env, "remote", "add", "origin", "https://example.invalid/fixture.git")
    git(tree, env, "update-ref", "refs/remotes/origin/main", "route/062")
    git(tree, env, "branch", "--set-upstream-to=origin/main", "main")

    for branch, folder in LINKED.items():
        target = str(root / folder)
        if branch:
            git(tree, env, "worktree", "add", "-q", target, branch)
        else:
            # Duplicate SHA with a local branch must not merge the two rows.
            git(tree, env, "worktree", "add", "-q", "--detach", target, "route/124")
    (root / "별빛 정원" / "route.txt").write_bytes(b"Pending route edit\n")
    git(tree, env, "worktree", "lock", str(root / "Locked Dock"))
    # Keep both the admin entry and all files, with the former location unavailable.
    (root / "Missing Jetty").rename(root / "Parked Jetty")


def worktrees(root, env):
    raw = git(root / "Harbor", env, "worktree", "list", "--porcelain", "-z")
    expected = {"main": "Harbor", **LINKED}
    result = {}
    for record in raw.rstrip("\0").split("\0\0"):
        fields = dict(item.partition(" ")[::2] for item in record.split("\0"))
        branch = "" if "detached" in fields else fields["branch"].removeprefix("refs/heads/")
        path = root / expected[branch]
        # Only known fixture locations can become a Git working directory.
        actual = fields["worktree"]
        if (branch in result or unicodedata.normalize("NFC", actual) != unicodedata.normalize("NFC", str(path))
                or path.is_symlink() or (path / ".git").is_symlink()):
            raise ValueError("Unexpected worktree in the practice family.")
        if not path.exists() and "prunable" in fields:
            status = "unavailable"
        else:
            dirty = git(path, env, "status", "--porcelain=v1", "-z", "--untracked-files=all")
            status = "dirty" if dirty else "clean"
        result[branch] = dict(sha=fields["HEAD"], path=actual, status=status,
                              main=path.name == "Harbor", locked="locked" in fields)
    if (result.keys() != expected.keys() or result["route/002"]["status"] != "dirty"
            or result["route/004"]["status"] != "unavailable" or not result["route/003"]["locked"]):
        raise ValueError("Incomplete branch practice checkout coverage.")
    return result


def verify(root: Path, env: dict, report: dict) -> None:
    """Derive reachability from the whole ancestor set, independently of display order."""
    tree = root / "Harbor"
    if tree.is_symlink() or (tree / ".git").is_symlink() or not (tree / ".git").is_dir():
        raise ValueError("Missing practice checkout.")
    base = git(tree, env, "rev-parse", "refs/heads/main").strip()
    if report["base"] != "main" or report["baseSha"] != base:
        raise ValueError("Unexpected base in branch report.")
    ancestors = set(git(tree, env, "rev-list", base).splitlines())
    metadata = {}
    for line in git(tree, env, "log", "--branches", "--no-walk", "--format=%H%x00%s%x00%aI%x00%cI").splitlines():
        sha, subject, authored, committed = line.split("\0")
        metadata[sha] = dict(subject=subject, authoredAt=authored, committedAt=committed)
    checkouts = worktrees(root, env)
    upstream = git(tree, env, "rev-parse", "--symbolic-full-name", "main@{upstream}").strip()
    expected = {}
    for line in git(tree, env, "show-ref", "--heads").splitlines():
        sha, ref = line.split(" ")
        branch = ref.removeprefix("refs/heads/")
        expected[branch] = dict(branch=branch, sha=sha, merged=sha in ancestors, **metadata[sha],
                                upstream=upstream if branch == "main" else None,
                                path=None, status="none", main=False, locked=False)
    detached = checkouts[""]["sha"]
    expected[""] = dict(branch="", upstream=None, merged=None, **metadata[detached])
    for branch, checkout in checkouts.items():
        if branch and expected[branch]["sha"] != checkout["sha"]:
            raise ValueError("Worktree HEAD disagrees with its branch.")
        expected[branch].update(checkout)

    if len(expected) != 126 or len(metadata) != 125 or len(ancestors) != 63:
        raise ValueError("Incomplete branch practice history.")
    for row in report["rows"]:
        branch = row["branch"]
        if branch not in expected:
            raise ValueError("Duplicate or unexpected branch row.")
        for key, value in expected.pop(branch).items():
            if type(row[key]) is not type(value) or row[key] != value:
                raise ValueError(f"Git disagrees with {branch or 'detached'} field {key}.")
    if expected:
        raise ValueError("Branch report dropped rows.")
