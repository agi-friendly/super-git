"""Run the macOS Writer Lab against two local examples. No folder argument or approval."""

import argparse
import json
import os
from pathlib import Path
import signal
import stat
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import organizer
import practice

APP = (HERE.parents[1] / "target/workspace-writer-build/release/bundle/macos"
       / "Super Git Writer Lab.app/Contents/MacOS/super-git-log")
NAMES = ("Atlas", "Garden")


def private(folder, device):
    info = folder.lstat()
    if (not stat.S_ISDIR(info.st_mode) or info.st_dev != device
            or info.st_uid != os.getuid() or info.st_mode & 0o077):
        raise ValueError("Expected a private local directory without links.")


def prepare_root(root):
    # On Darwin statvfs doesn't expose MNT_LOCAL. BSD find can test the
    # existing directory itself, without traversing it or following links.
    practice.external_path(root)
    parent = next(p for p in (root, *root.parents) if practice.dogfood.metadata(p))
    for ancestor in (parent, *parent.parents):
        info = ancestor.lstat()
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
    practice.external_path(root)
    private(root, device)
    return device


def private_bytes(path, count):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(fd)
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.getuid()
                or stat.S_IMODE(info.st_mode) != 0o600 or info.st_size != count):
            raise ValueError(f"Invalid Writer Lab file {path.name}.")
        data = stream.read(count + 1)
        if len(data) != count:
            raise ValueError(f"Writer Lab file {path.name} changed.")
        return data


def examples(base):
    # This is the launcher's only Git setup. Never run it against a
    # previously opened session, even if a checkout or marker is missing.
    env = practice.isolated(base / "home")
    env.update(PATH="/usr/bin", GIT_AUTHOR_DATE="1700100000 +0000",
               GIT_COMMITTER_DATE="1700100000 +0000")
    for name in NAMES:
        tree = base / "repos" / name
        tree.mkdir(mode=0o700)

        def git(*args):
            subprocess.run(["/usr/bin/git", *args], cwd=tree, env=env, stdin=subprocess.DEVNULL,
                           stdout=subprocess.DEVNULL, timeout=30, check=True)

        git("init", "-q", "-b", "main", "--template=")
        git("config", "--local", "user.name", "Builder")
        git("config", "--local", "user.email", "build@example.invalid")
        (tree / "map.txt").write_bytes(b"base\n")
        (tree / "extra.txt").write_bytes(b"old\n")
        git("add", "--", "map.txt", "extra.txt")
        git("commit", "-q", "-m", "Start " + name)
        (tree / "map.txt").write_bytes(b"staged\n")
        (tree / "guide.md").write_bytes(b"guide\n")
        git("add", "--", "map.txt", "guide.md")
        (tree / "map.txt").write_bytes(b"working\n")
        (tree / "extra.txt").write_bytes(b"new\n")
        (tree / "메모.txt").write_bytes(b"note\n")


def prepare(root, *, check=False, fresh=False):
    parent = root / "writer-lab/organizer/v1"
    device = prepare_root(parent)
    if fresh or check:
        prefix = "workspace-check-writer-" if check else "local-writer-"
        base = Path(tempfile.mkdtemp(prefix=prefix, dir=parent))
        new = True
    else:
        base = practice.external_path(parent / "local-writer")
        new = practice.dogfood.metadata(base) is None
        if new:
            base.mkdir(mode=0o700)
    private(base, device)
    for name in ("profile", "home", "xdg", "repos"):
        path = practice.external_path(base / name)
        if new:
            path.mkdir(mode=0o700)
        private(path, device)
    marker = base / "writer-v1"
    if new:
        examples(base)
        # A complete profile loss must not look like a first launch.
        # Only the creator can issue this single-use initialization record.
        with (base / "profile-v1").open("xb") as stream:
            stream.write(f"{(base / 'profile').lstat().st_ino}\n".encode("ascii"))
            stream.flush()
            os.fsync(stream.fileno())
        # A partial setup remains unavailable. --fresh allocates another
        # directory instead of inferring permission to rebuild the old one.
        with marker.open("xb") as stream:
            stream.write(b"1\n")
    if private_bytes(marker, 2) != b"1\n":
        raise ValueError("Not a Writer Lab example.")
    for name in NAMES:
        tree = base / "repos" / name
        private(tree, device)
        private(tree / ".git", device)
    return base / "profile"


def environment(profile, scratch, check):
    env = practice.isolated(scratch)
    home, xdg = str(profile.parent / "home"), str(profile.parent / "xdg")
    env.update(PATH="/usr/bin", HOME=home, XDG_CONFIG_HOME=xdg,
               SG_CHANGES_HOME=home, SG_CHANGES_XDG=xdg,
               SG_CHANGES_MODE="fixture" if check else "native")
    return env


def fingerprint(repos):
    # Include index mtimes. Git's cached stat checks depend on them even
    # when every byte of both checkouts and their metadata stayed identical.
    return organizer.digest(repos), [(repos / name / ".git/index").lstat().st_mtime_ns for name in NAMES]


def choose(scratch):
    answer = subprocess.check_output(
        ["/usr/bin/osascript", "-e", organizer.MAC_PICKER, "Choose a Writer Lab example", *NAMES],
        env=practice.isolated(scratch), cwd=scratch, stdin=subprocess.DEVNULL)
    if answer == b"\n":
        return None
    for number, name in enumerate(NAMES, 1):
        if answer == f"{number}\n".encode("ascii"):
            return name
    raise ValueError("Unexpected example selection.")


def broker(child, profile, scratch, check):
    choices = iter(NAMES)
    report = None
    while True:
        line = child.stdout.readline(organizer.REPORT_LIMIT + 1)
        if not line:
            break
        if report is not None or len(line) > organizer.REPORT_LIMIT or not line.endswith(b"\n"):
            raise ValueError("Invalid Writer Lab response.")
        if line == b"SG_PICK folder\n":
            name = next(choices, None) if check else choose(scratch)
            if check and name is None:
                raise ValueError("Unexpected extra example request.")
            path = profile.parent / "repos" / name if name else None
            reply = json.dumps({"path": str(path) if path else None}, ensure_ascii=True)
            if len(reply) >= 65536:
                raise ValueError("Example path exceeds the picker limit.")
            child.stdin.write(reply.encode("ascii") + b"\n")
            child.stdin.flush()
        elif check and line.startswith(b"{"):
            report = json.loads(line)
        else:
            raise ValueError("Unknown Writer Lab request.")
    if check:
        primary = report.get("primary") if isinstance(report, dict) else None
        if (next(choices, None) is not None or not isinstance(primary, dict)
                or report.get("ok") is not True or primary.get("ok") is not True
                or primary.get("writer") is not True):
            phase = primary.get("reason") if isinstance(primary, dict) else None
            if isinstance(phase, str) and len(phase) < 64 and phase.replace(" ", "").isalpha():
                raise ValueError(f"Hidden Writer Lab check failed during {phase}.")
            raise ValueError("Missing or failed hidden Writer Lab check.")
    return report


def launch(profile, scratch, check):
    # Terminal interrupts and broker errors must not abort an approved Git
    # operation. Wait for the native owner to exit before removing scratch.
    def interrupt(*_):
        os.write(2, b"Quit Writer Lab in the app. Waiting for it to exit safely.\n")

    flags = ["--check"] if check else []
    previous = signal.signal(signal.SIGINT, interrupt)
    try:
        with subprocess.Popen([APP, *flags, "--workspace-writer", profile], cwd=scratch,
                              env=environment(profile, scratch, check), start_new_session=True,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
            try:
                report = broker(child, profile, scratch, check)
            except (OSError, ValueError, subprocess.SubprocessError):
                if not check:
                    print("Folder broker stopped. Quit Writer Lab in the app to finish.", file=sys.stderr)
                child.stdin.close()
                while child.stdout.read(65536):
                    pass
                raise
    finally:
        signal.signal(signal.SIGINT, previous)
    if child.returncode:
        raise ValueError(f"Writer Lab exited with status {child.returncode}.")
    return report


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--fresh", action="store_true", help="Start a separate pair of examples")
    parser.add_argument("--setup-only", action="store_true", help="Print the profile and exit")
    parser.add_argument("--check", action="store_true", help="Check a fresh pair without approving writes")
    args = parser.parse_args()
    if args.check and (args.fresh or args.setup_only):
        parser.error("--check always uses its own new profile.")
    if sys.platform != "darwin":
        parser.error("Writer Lab requires macOS.")
    if not args.setup_only and (not APP.is_file() or not os.access(APP, os.X_OK)):
        raise SystemExit("Build the separate macOS Writer Lab release first.")
    os.environ["PATH"] = "/usr/bin"
    profile = prepare(practice.dogfood_root(), check=args.check, fresh=args.fresh)
    if args.setup_only:
        print(profile)
        return
    repos = profile.parent / "repos"
    if args.check:
        before = fingerprint(repos)
    try:
        with tempfile.TemporaryDirectory(dir=profile.parent, prefix="run-") as scratch:
            report = launch(profile, scratch, args.check)
    finally:
        if args.check and fingerprint(repos) != before:
            raise ValueError("The hidden check changed its Git examples.")
    if args.check:
        # Only a sealed version header is allowed. Even an unresolved
        # operation would leave a second line and a second 32-byte seal.
        header = b'{"version":1}\n'
        if private_bytes(profile / "writer-v1.jsonl", len(header)) != header:
            raise ValueError("Unexpected hidden check operation record.")
        private_bytes(profile / "writer-v1.sha256", 32)
        print(json.dumps(report))


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        raise SystemExit(f"Writer Lab could not finish. {error} Existing data kept. "
                         "Use --fresh for a separate pair.") from None
