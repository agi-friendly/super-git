"""Compare the private Changes example with an independent, read-only Git CLI."""

import hashlib
import os
from pathlib import Path
import subprocess


HEAD = "a5dae07d61a6fd785f246fdfa8f7639ddca8dc51"
INDEX = "71feac30bbd77906592459d355ad90280d42ad3a"
NOTE = "notes/한글 문서.txt"
STATUS = {
    "after.txt": ("R ", "before.txt"),
    "binary.bin": (" M", None),
    "crlf.txt": (" M", None),
    "delete.txt": (" D", None),
    "mixed.txt": ("MM", None),
    "staged.txt": ("M ", None),
    "unstaged.txt": (" M", None),
    NOTE: ("??", None),
}


def _check(result, what):
    if not result:
        raise AssertionError(f"Changes practice mismatch: {what}")


def _status(raw):
    # Porcelain v1 -z puts the destination first, then a separate source token.
    entries = iter(raw.decode().removesuffix("\0").split("\0"))
    result = {}
    for entry in entries:
        xy, path = entry[:2], entry[3:]
        _check(entry[2:3] == " " and path and path not in result, "Git status record")
        result[path] = (xy, next(entries) if xy[0] == "R" else None)
    return result


def _edits(patch):
    # Keep CRLF, unlike splitlines(). Hunk sizes and context need not match Git.
    return [line for line in patch.split(b"\n")
            if line.startswith((b"+", b"-")) and not line.startswith((b"+++ ", b"--- "))]


def _compare(run, root, path, side, patch):
    if path == NOTE:
        # Git status lists this file, but ordinary git diff intentionally omits it.
        data = (root / NOTE).read_bytes()
        _check(data == "새 문서\n".encode() and NOTE.encode() in patch
               and _edits(patch) == [b"+" + data[:-1]], "raw untracked text")
        return

    flags = ["--cached", "HEAD"] if side == "staged" else []
    old = STATUS[path][1]
    paths = [old, path] if old else [path]
    expected = run("diff", "--no-ext-diff", "--no-textconv", "--no-color",
                   "--find-renames=100%", *flags, "--", *paths)
    if old:
        marker = b"similarity index 100%\nrename from before.txt\nrename to after.txt\n"
        _check(marker in expected and marker in patch and not _edits(patch), "exact rename")
    elif path == "binary.bin":
        marker = b"Binary files a/binary.bin and b/binary.bin differ"
        _check(marker in expected and marker in patch and not _edits(patch), "binary comparison")
    else:
        _check(_edits(expected) and _edits(expected) == _edits(patch), f"{path} {side} edits")


def verify(root: Path, env: dict, git: Path, report: dict) -> dict:
    """Run only after the launcher proves its own fresh fixture and trusted Git."""
    root, git = Path(root), Path(git)
    _check(root.is_absolute() and git.is_absolute(), "absolute fixture and Git")
    if os.name == "nt":
        _check(all(len(path.drive) == 2 and path.drive.endswith(":") for path in (root, git)),
               "local DOS paths")
    admin = root / ".git"
    _check((admin / "HEAD").read_bytes() == b"ref: refs/heads/main\n"
           and (admin / "refs/heads/main").read_bytes() == (HEAD + "\n").encode()
           and (admin / "config").read_bytes() == (
               b"[core]\n\trepositoryformatversion = 0\n\tbare = false\n"
               b"\tfilemode = false\n\tautocrlf = false\n"), "fixed practice metadata")
    index = (admin / "index").read_bytes()
    _check(hashlib.sha1(index[:-20]).hexdigest() == index[-20:].hex() == INDEX, "fixed index")

    isolated = {key: value for key, value in env.items() if not key.upper().startswith("GIT_")}
    isolated.update(LC_ALL="C", LANG="C", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
                    GIT_ATTR_NOSYSTEM="1", GIT_ALLOW_PROTOCOL="", GIT_NO_LAZY_FETCH="1",
                    GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0", GIT_NO_REPLACE_OBJECTS="1")

    def run(*args):
        command = [git, "--no-pager", "--git-dir=.git", "--work-tree=.",
                   "-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false",
                   "-c", "maintenance.auto=false", *args]
        result = subprocess.run(command, cwd=root, env=isolated, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=20)
        _check(result.returncode == 0 and not result.stderr, f"Git {args[0]}")
        return result.stdout

    _check(run("rev-parse", "--verify", "HEAD").decode().strip() == report["head"] == HEAD,
           "HEAD commit")
    _check(run("symbolic-ref", "--short", "HEAD").decode().strip() == report["branch"] == "main",
           "HEAD branch")
    tracked = sorted((set(STATUS) - {NOTE}) | {"clean.txt"})
    _check(run("ls-files", "-z") == b"".join(path.encode() + b"\0" for path in tracked),
           "index membership")
    _check(_status(run("status", "--porcelain=v1", "-z", "--renames",
                       "--untracked-files=all")) == STATUS, "Git status and rename source")

    rows = report["rows"]
    _check(len(rows) == len(STATUS) and all(row["conflict"] is False for row in rows)
           and {row["path"]: (row["index"] + row["worktree"], row["original"])
                for row in rows} == STATUS, "application status")
    pending = {(path, side) for path, (xy, _) in STATUS.items()
               for side, code in zip(("staged", "unstaged"), xy)
               if code != " " and not (side == "staged" and code == "?")}
    for comparison in report["patches"]:
        row, side = comparison["row"], comparison["side"]
        _check(type(row) is int and 0 <= row < len(rows), "comparison row")
        path = rows[row]["path"]
        _check((path, side) in pending, "duplicate or unexpected comparison")
        pending.remove((path, side))
        _compare(run, root, path, side, comparison["patch"].encode())
    _check(not pending, "missing comparisons")
    _check((admin / "index").read_bytes() == index, "unchanged index")
    return {"rows": len(rows), "patches": len(report["patches"])}
