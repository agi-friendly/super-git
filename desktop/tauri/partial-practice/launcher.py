"""Launch only the native-generated partial-family example on macOS."""

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import select
import signal
import stat
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import practice
import writer_lab

APP = (HERE.parents[2] / "target/partial-build/release/bundle/macos"
       / "Super Git Partial Practice.app/Contents/MacOS/super-git-partial-practice")
ADMIN = "main-parent/main/.git/"
DIR = os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY | os.O_NONBLOCK
READ = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK


def require(condition):
    if not condition:
        raise ValueError("Unverified partial-family example.")


def setup():
    require(sys.platform == "darwin" and APP.is_file() and APP.resolve(strict=True) == APP)
    override = practice.dogfood.OVERRIDE
    require("SUPER_GIT_DOGFOOD_ROOT" in os.environ or (override and practice.dogfood.metadata(override)))
    folder = practice.dogfood_root() / "partial-practice"
    device = writer_lab.prepare_root(folder)
    run = Path(tempfile.mkdtemp(prefix="partial-run-", dir=folder))
    home, tmp = run / "home", run / "tmp"
    home.mkdir(mode=0o700)
    tmp.mkdir(mode=0o700)
    for path in (run, home, tmp):
        writer_lab.private(path, device)
    env = practice.isolated(home)
    env.update(PATH="/usr/bin", TMPDIR=str(tmp), TMP=str(tmp), TEMP=str(tmp),
               GIT_CONFIG_SYSTEM=os.devnull, GIT_NO_REPLACE_OBJECTS="1", GIT_PAGER="cat",
               GIT_TRACE2="0", GIT_TRACE2_EVENT="0", GIT_TRACE2_PERF="0")
    return run, env


def remaining(deadline):
    if deadline is None:
        return None
    seconds = deadline - time.monotonic()
    if seconds <= 0:
        raise TimeoutError
    return seconds


@contextmanager
def process(command, cwd, env, *, manual=False):
    with subprocess.Popen(command, cwd=cwd, env=env, start_new_session=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE if manual else subprocess.DEVNULL) as child:
        try:
            yield child
            require(child.returncode == 0)
        except BaseException:
            # Only signal our private group while its leader is unreaped.
            if child.returncode is None:
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            raise


def manual_watch(child, deadline):
    # Starting the example is the first busy interval. Neither OS messages
    # nor user think time may reset a running operation's deadline.
    pending = b""
    streams = [child.stdout, child.stderr]
    while streams:
        ready, _, _ = select.select(streams, [], [], remaining(deadline))
        if not ready:
            raise TimeoutError
        for stream in ready:
            data = os.read(stream.fileno(), 8192)
            if not data:
                streams.remove(stream)
                if stream is child.stderr and deadline is None:
                    deadline = time.monotonic() + 45
                continue
            require(stream is child.stderr)
            *lines, pending = (pending + data).split(b"\n")
            require(len(pending) <= 8192)
            for line in lines:
                require(len(line) <= 8192)
                if line == b"SG_PARTIAL_IDLE":
                    require(deadline is not None)
                    remaining(deadline)
                    deadline = None
                elif line == b"SG_PARTIAL_BUSY":
                    require(deadline is None)
                    deadline = time.monotonic() + 45
                else:
                    require(not line.startswith(b"SG_PARTIAL_"))
    require(not pending.startswith(b"SG_PARTIAL_"))
    child.wait(timeout=remaining(deadline))


def lines(stream, deadline):
    budget = 128 * 1024
    pending = b""
    while True:
        if not select.select([stream], [], [], remaining(deadline))[0]:
            raise TimeoutError
        data = os.read(stream.fileno(), min(8192, budget + 1))
        if not data:
            require(not pending)
            return
        budget -= len(data)
        require(budget >= 0)
        *complete, pending = (pending + data).split(b"\n")
        yield from complete


def fixtures(tmp):
    # OS caches can appear alongside the disposable tree. Never visit them.
    names = []
    # Start the final scan at offset zero even if the first one reached EOF.
    scan = os.open(".", DIR, dir_fd=tmp)
    try:
        with os.scandir(scan) as entries:
            for i, entry in enumerate(entries):
                require(i < 1024)
                if entry.name.startswith(".tmp"):
                    require(re.fullmatch(r"\.tmp[A-Za-z0-9_-]{6,24}", entry.name))
                    names.append(entry.name)
    finally:
        os.close(scan)
    return names


def stamp(info):
    return (info.st_dev, info.st_ino, info.st_mode, info.st_uid, info.st_nlink,
            info.st_size, info.st_mtime_ns, info.st_ctime_ns)


def fingerprint(tmp, name, deadline, capture=None):
    # Only the hidden oracle may enumerate the generated tree. Walk held
    # directories, never Git pointers, aliases, links or other volumes.
    device = os.fstat(tmp).st_dev
    records = {}
    size = 0

    def visit(parent, part, path, depth):
        nonlocal size
        remaining(deadline)
        require(depth <= 12 and len(records) < 4096)
        info = os.stat(part, dir_fd=parent, follow_symlinks=False)
        require(info.st_dev == device and info.st_uid == os.getuid() and not info.st_mode & 0o022)
        directory = stat.S_ISDIR(info.st_mode)
        if not depth:
            require(directory and stat.S_IMODE(info.st_mode) == 0o700)
        require(directory or (stat.S_ISREG(info.st_mode) and info.st_nlink == 1))
        fd = os.open(part, DIR if directory else READ, dir_fd=parent)
        try:
            require(stamp(os.fstat(fd)) == stamp(info))
            records[path] = stamp(info)
            if directory:
                with os.scandir(fd) as entries:
                    for entry in entries:
                        relative = path + "/" + entry.name if path else entry.name
                        visit(fd, entry.name, relative, depth + 1)
            else:
                size += info.st_size
                require(size <= 32 * 1024 * 1024)
                with os.fdopen(fd, "rb", closefd=False) as source:
                    data = source.read(info.st_size + 1)
                require(len(data) == info.st_size)
                records[path] += (hashlib.sha256(data).digest(),)
                if capture is not None and path.startswith(ADMIN):
                    relative = path[len(ADMIN):]
                    if relative.startswith("objects/") or relative in ("HEAD", "packed-refs", "worktrees/linked/HEAD"):
                        capture[relative] = data
            require(stamp(os.fstat(fd)) == stamp(info))
            require(stamp(os.stat(part, dir_fd=parent, follow_symlinks=False)) == stamp(info))
        finally:
            os.close(fd)

    visit(tmp, name, "", 0)
    return records


def oracle(directory, files, deadline):
    require(files["HEAD"] == b"ref: refs/heads/main\n")
    require(files["worktrees/linked/HEAD"] == b"ref: refs/heads/topic\n")
    refs = {}
    for line in files["packed-refs"].splitlines():
        if line.startswith(b"# pack-refs "):
            continue
        match = re.fullmatch(rb"([0-9a-f]{40}) refs/heads/(main|topic|side|relocated)", line)
        require(match and match[2] not in refs)
        refs[match[2]] = match[1].decode("ascii")
    require(set(refs) == {b"main", b"topic", b"side", b"relocated"} and refs[b"main"] != refs[b"topic"])

    # No config, refs, worktree records, alternate stores or hooks can
    # reach the independent Git process. Only sealed object bytes cross.
    with tempfile.TemporaryDirectory(dir=directory, prefix="partial-oracle-") as scratch:
        bare = Path(scratch)
        (bare / "refs").mkdir(mode=0o700)
        (bare / "objects/pack").mkdir(mode=0o700, parents=True)
        with (bare / "HEAD").open("xb") as head:
            head.write(b"ref: refs/heads/main\n")
        for path, data in files.items():
            if not path.startswith("objects/") or path == "objects/info/packs":
                continue
            require(re.fullmatch(r"objects/(pack/pack-[a-f0-9]{40}\.(pack|idx|rev)|[a-f0-9]{2}/[a-f0-9]{38})", path))
            target = bare / path
            target.parent.mkdir(mode=0o700, exist_ok=True)
            with target.open("xb") as out:
                out.write(data)
        env = practice.isolated(bare)
        env.update(GIT_NO_REPLACE_OBJECTS="1", GIT_CONFIG_SYSTEM=os.devnull, LC_ALL="C")

        def history(tip, count):
            command = ["/usr/bin/git", "--no-pager", "--no-lazy-fetch", "--no-replace-objects",
                       "--git-dir=.", "rev-list", "--topo-order", "--parents", "--max-count=213", tip, "--"]
            with process(command, bare, env) as git:
                git.stdin.close()
                rows = [line.decode("ascii").split() for line in lines(git.stdout, deadline)]
                git.wait(timeout=remaining(deadline))
            require(len(rows) == count and rows[0][0] == tip and len(rows[100]) == 3 and len(rows[-1]) == 1)
            return rows

        main = history(refs[b"main"], 208)
        linked = history(refs[b"topic"], 212)
        require(main[4:] == linked[8:])
        return main, linked


def report_fields(pairs):
    fields = dict(pairs)
    require(len(pairs) == len(fields) == 4)
    return fields


def check(child, run, tmp, deadline):
    messages = lines(child.stdout, deadline)
    require(next(messages) == b"READY")
    require(os.path.samestat(os.fstat(tmp), (run / "tmp").lstat()))
    name, = fixtures(tmp)
    files = {}
    before = fingerprint(tmp, name, deadline, files)
    require(all(ADMIN + "refs/heads/" + branch not in before for branch in ("main", "topic")))
    child.stdin.write(b"G")
    child.stdin.flush()
    main, linked = oracle(run.parent, files, deadline)
    reply = json.loads(next(messages), object_pairs_hook=report_fields)
    require(reply == dict(ok=True, main=main, linked=linked, cancelled=1))
    require(reply["ok"] is True and type(reply["cancelled"]) is int)
    require(fingerprint(tmp, name, deadline) == before)
    child.stdin.write(b"X")
    child.stdin.close()
    require(next(messages, None) is None)
    child.wait(timeout=remaining(deadline))
    require(os.path.samestat(os.fstat(tmp), (run / "tmp").lstat()))
    require(not fixtures(tmp))
    remaining(deadline)
    return dict(ok=True, main=len(main), linked=len(linked), cancelled=1,
                items=len(before), unchanged=True, removed=True)


def main(check_only):
    deadline = time.monotonic() + (120 if check_only else 45)
    run, env = setup()
    tmp = os.open(run / "tmp", DIR)
    try:
        remaining(deadline)
        command = [APP, "--check" if check_only else "--practice"]
        with process(command, run, env, manual=not check_only) as child:
            child.stdin.write(secrets.token_bytes(32))
            child.stdin.flush()
            if check_only:
                report = check(child, run, tmp, deadline)
            else:
                child.stdin.close()
                manual_watch(child, deadline)
        if check_only:
            print(json.dumps(report, sort_keys=True))
    finally:
        os.close(tmp)


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--check"]):
        raise SystemExit("Usage: PartialFamilyPractice.command [--check]")
    os.umask(0o077)
    os.environ["PATH"] = "/usr/bin"
    try:
        main(len(sys.argv) == 2)
    except (Exception, KeyboardInterrupt, SystemExit):
        raise SystemExit("Partial Family Practice could not verify its isolated example.") from None
