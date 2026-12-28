"""One fresh, local example per launch. No folder picker or saved profile."""

import hashlib
import json
import os
from pathlib import Path
import signal
import stat
import struct
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import branch_sample as fixture
import fetch_practice
import practice

APP = (HERE.parents[2] / "target/branch-build/release/bundle/macos"
       / "Super Git Branch Practice.app/Contents/MacOS/super-git-branch-practice")


class NativeRefusal(ValueError):
    """A rejected native request is distinct from a crash or a failed oracle."""


def setup():
    if sys.platform != "darwin" or not APP.is_file() or APP.resolve(strict=True) != APP:
        raise ValueError("Build the separate macOS practice app first.")
    os.environ["PATH"] = "/usr/bin"
    folder = practice.dogfood_root() / "branch-practice"
    device = fetch_practice.prepare_root(folder)
    run = Path(tempfile.mkdtemp(prefix="branch-sample-", dir=folder))
    root, home = run / "family", run / "home"
    root.mkdir(mode=0o700)
    home.mkdir(mode=0o700)
    for path in (run, root, home):
        fetch_practice.private(path, device)
    env = practice.isolated(home)
    env.update(PATH="/usr/bin", GIT_NO_REPLACE_OBJECTS="1", GIT_TRACE2="0",
               GIT_TRACE2_EVENT="0", GIT_TRACE2_PERF="0", GIT_PAGER="cat")
    fixture.create(root, env)
    return root, env


def seal(root):
    # Match the native descriptor walk. Include the directory generations
    # so a new checkout at a familiar path cannot reuse an old snapshot.
    digest = hashlib.sha256()
    device = root.lstat().st_dev
    items = size = 0

    def visit(path, depth):
        nonlocal items, size
        info = path.lstat()
        if (info.st_dev != device or info.st_uid != os.getuid() or depth > 12
                or items > 4096):
            raise ValueError("Unexpected practice boundary.")
        seconds, nanos = divmod(info.st_mtime_ns, 1_000_000_000)
        digest.update(struct.pack(">QQQQ", info.st_ino, info.st_mode, seconds, nanos))
        if stat.S_ISDIR(info.st_mode):
            children = sorted(path.iterdir(), key=lambda p: os.fsencode(p.name))
            items += len(children)
            digest.update(struct.pack(">Q", len(children)))
            for child in children:
                digest.update(os.fsencode(child.name) + b"\0")
                visit(child, depth + 1)
        elif stat.S_ISREG(info.st_mode) and info.st_nlink == 1:
            size += info.st_size
            if size > 32 * 1024 * 1024:
                raise ValueError("Practice files exceed the sample budget.")
            digest.update(struct.pack(">Q", info.st_size))
            with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as src:
                if not os.path.samestat(info, os.fstat(src.fileno())):
                    raise ValueError("A practice entry changed.")
                digest.update(src.read(info.st_size + 1))
        else:
            raise ValueError("Unexpected practice entry.")

    visit(root, 0)
    return digest.digest()


def run(root, env, expected, mode):
    # The worker receives a fingerprint, never a user-provided location.
    # Bound unattended checks and retire Git descendants on cancellation.
    with subprocess.Popen([APP, mode], cwd=root, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          start_new_session=True) as child:
        try:
            output, _ = child.communicate(expected, timeout=None if mode == "--practice" else 45)
        except (KeyboardInterrupt, subprocess.TimeoutExpired):
            if child.poll() is None:
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            child.wait()
            raise
        if child.returncode == 2 and not output:
            raise NativeRefusal("The native branch reader rejected its input.")
        if child.returncode != 0 or seal(root) != expected:
            raise ValueError("Branch Practice could not verify its local snapshot.")
    if mode == "--practice":
        if output:
            raise ValueError("Unexpected practice output.")
        return None
    if not output or len(output) > 2 * 1024 * 1024:
        raise ValueError("Missing or oversized report.")
    report = json.loads(output)
    if report["check"] is not (mode == "--check"):
        raise ValueError("Unexpected verification role.")
    return report


def capture(root, env, expected):
    return run(root, env, expected, "--capture")


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        raise SystemExit("Usage: BranchPractice.command [--check]")
    check = len(sys.argv) == 2
    root, env = setup()
    expected = seal(root)
    if check:
        report = run(root, env, expected, "--check")
        fixture.verify(root, env, report)
        if seal(root) != expected:
            raise ValueError("The fixture changed during verification.")
        rows = report["rows"]
        print(json.dumps(dict(rows=len(rows), branches=sum(bool(r["branch"]) for r in rows),
                              worktrees=sum(bool(r["path"]) for r in rows),
                              reachable=sum(r["merged"] is True for r in rows),
                              locked=sum(r["locked"] for r in rows),
                              states={s: sum(r["status"] == s for r in rows)
                                      for s in ("clean", "dirty", "unknown", "none", "unavailable")},
                              unchanged=expected.hex())))
    else:
        run(root, env, expected, "--practice")


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except (Exception, KeyboardInterrupt):
        raise SystemExit("Cannot open the isolated branch example. Check the build and practice root.") from None
