"""Launch the separate macOS Fetch Practice app with fresh, private examples."""

from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import signal
import stat
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent / "tests")]
import fetch_fixture
import https_fixture
import organizer
import practice

APP = (HERE.parents[1] / "target/fetch-practice-build/release/bundle/macos"
       / "Super Git Fetch Practice.app/Contents/MacOS/super-git-log")
USAGE = "Usage: FetchPractice.command [--https] [--check]"


def private(path, device):
    info = path.lstat()
    if (not stat.S_ISDIR(info.st_mode) or info.st_dev != device
            or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o700):
        raise ValueError("Expected a private local directory without links.")


def prepare_root(root):
    # BSD find tests MNT_LOCAL on the existing ancestor itself. Never
    # create even the lab directory on an unverified volume.
    practice.external_path(root)
    if ":" in str(root):
        raise ValueError("Use a location without path-list separators.")
    parent = next(p for p in (root, *root.parents) if practice.dogfood.metadata(p))
    for path in (parent, *parent.parents):
        info = path.lstat()
        sticky = info.st_uid == 0 and info.st_mode & stat.S_ISVTX
        if info.st_uid not in (0, os.getuid()) or (info.st_mode & 0o022 and not sticky):
            raise ValueError("Choose an example location without shared write access.")
    probe = subprocess.run(
        ["/usr/bin/find", "-P", parent, "-prune", "-type", "d", "-fstype", "local", "-print0"],
        env={"PATH": "/usr/bin", "LC_ALL": "C"}, stdin=subprocess.DEVNULL,
        capture_output=True, timeout=10)
    if probe.returncode or probe.stderr or probe.stdout != os.fsencode(parent) + b"\0":
        raise ValueError("Choose an external directory on a verified local volume.")
    device = parent.lstat().st_dev
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    private(practice.external_path(root), device)
    return device


@contextmanager
def fixture(root, https):
    # The existing Git and loopback test helpers read PATH for their
    # subprocesses. Keep that lookup fixed for the entire server lifetime.
    if sys.platform != "darwin" or os.environ.get("PATH") != "/usr/bin":
        raise ValueError("Use the isolated macOS Fetch Practice launcher.")
    parent = root / "fetch-lab"
    device = prepare_root(parent)
    if device != root.lstat().st_dev:
        raise ValueError("Keep Fetch Practice on the same volume as the example root.")
    for name in ("organizer", "v1"):
        parent = practice.external_path(parent / name)
        parent.mkdir(mode=0o700, exist_ok=True)
        private(parent, device)
    base = Path(tempfile.mkdtemp(prefix="local-fetch-", dir=parent))
    private(base, device)
    for name in ("profile", "home", "scratch", "state", "repos"):
        folder = base / name
        folder.mkdir(mode=0o700)
        private(folder, device)
    repos = base / "repos"
    with ExitStack() as stack:
        if https:
            # Server owns its own example setup. Its CA and disposable
            # login have no use after the native owner exits.
            server = stack.enter_context(https_fixture.Server(repos))
        else:
            server = None
            fetch_fixture.create(repos)
        for name in fetch_fixture.TABS:
            private(repos / name, device)
        for name in https_fixture.REPOS:
            private(repos / "remotes" / name, device)
        # A failed setup must never be mistaken for a ready example.
        with (base / "fetch-v1").open("xb") as stream:
            stream.write(b"1\n")
        yield base / "profile", server


def environment(profile, server):
    base = profile.parent
    env = practice.isolated(base / "scratch")
    home = str(base / "home")
    env.update(PATH="/usr/bin", HOME=home, XDG_CONFIG_HOME=home,
               SUPER_GIT_DEMO_ROOT=str(base / "repos"), SUPER_GIT_DESKTOP_HOME=str(base / "state"))
    if server is not None:
        env.update(SUPER_GIT_TEST_ORIGIN=server.base, SUPER_GIT_TEST_CA=str(server.ca))
    return env


def broker(child, server, check):
    # Only the owning native process may request the Atlas test login,
    # once, after native confirmation. The renderer never chooses a URL.
    sent = False
    report = None
    while True:
        line = child.stdout.readline(organizer.REPORT_LIMIT + 1)
        if not line:
            break
        if report is not None or len(line) > organizer.REPORT_LIMIT or not line.endswith(b"\n"):
            raise ValueError("Invalid Fetch Practice response.")
        if line == b"SG_FETCH_LOGIN\n" and server is not None and not check and not sent:
            sent = True
            reply = json.dumps({"username": server.username, "token": server.token})
            child.stdin.write(reply.encode("ascii") + b"\n")
            child.stdin.close()
        elif check and line.startswith(b"{"):
            report = json.loads(line)
        else:
            raise ValueError("Unexpected Fetch Practice request.")
    if check:
        primary = report.get("primary") if isinstance(report, dict) else None
        if (not isinstance(primary, dict) or report.get("ok") is not True
                or report.get("secondary") is not None or primary.get("ok") is not True
                or primary.get("fetch") is not True or primary.get("cancelled") is not True
                or primary.get("groups") != 3 or primary.get("checkouts") != 4
                or primary.get("https") is not (server is not None)):
            raise ValueError("Missing or failed Fetch Practice check.")
    return report


def launch(profile, server, check):
    # Never interrupt a confirmed group or remove its HTTPS server while
    # the native owner is alive. Broker failures close the pipe and wait.
    def interrupt(*_):
        os.write(2, b"Quit Fetch Practice in the app. Waiting for it to exit safely.\n")

    args = [APP, *(["--check"] if check else []), "--fetch-practice", profile]
    login = subprocess.PIPE if server is not None and not check else subprocess.DEVNULL
    previous = signal.signal(signal.SIGINT, interrupt)
    try:
        with subprocess.Popen(args, cwd=profile.parent / "scratch", env=environment(profile, server),
                              start_new_session=True, stdin=login, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL) as child:
            try:
                report = broker(child, server, check)
            except (OSError, ValueError):
                if child.stdin:
                    child.stdin.close()
                if not check:
                    print("Login unavailable. Quit Fetch Practice in the app to finish.", file=sys.stderr)
                while child.stdout.read(65536):
                    pass
                raise
    finally:
        signal.signal(signal.SIGINT, previous)
    if child.returncode:
        raise ValueError(f"Fetch Practice exited with status {child.returncode}.")
    return report


def fingerprint(profile):
    # Include mtimes as well as object bytes, file identities, working
    # copies, refs, reflogs and each private index, including Atlas Review.
    repos = profile.parent / "repos"
    return organizer.digest(repos), {p: p.lstat().st_mtime_ns for p in repos.rglob("*")}


def main():
    flags = sys.argv[1:]
    if flags == ["--help"]:
        print(USAGE)
        print("Fresh local examples only. --https serves them on loopback. --check cancels review.")
        return
    if len(flags) != len(set(flags)) or set(flags) - {"--https", "--check"}:
        raise SystemExit(USAGE)
    if sys.platform != "darwin" or not APP.is_file() or not os.access(APP, os.X_OK):
        raise ValueError("Build the separate macOS Fetch Practice release first.")
    check = "--check" in flags
    with fixture(practice.dogfood_root(), "--https" in flags) as (profile, server):
        if check:
            before = fingerprint(profile)
        try:
            report = launch(profile, server, check)
        finally:
            if check and fingerprint(profile) != before:
                raise ValueError("The hidden review changed its Git examples.")
    if check:
        if server is not None and (server.events or server.transfers):
            raise ValueError("The hidden review contacted a test remote.")
        print(json.dumps(report))


if __name__ == "__main__":
    os.umask(0o077)
    os.environ["PATH"] = "/usr/bin"
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        raise SystemExit(f"Cannot complete Fetch Practice. {error} Existing examples kept.") from None
