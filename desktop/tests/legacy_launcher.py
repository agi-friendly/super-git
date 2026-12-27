"""Launch one of the original walkthroughs in an owned, external profile."""

from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile

from dogfood import CHECKOUT, dogfood_root, external_path


APP = CHECKOUT / "target/Super Git Organizer.app/Contents/MacOS/SuperGit"
PROBE = CHECKOUT / "target/ui-tests/Probe"
OWNER = ".super-git-demo.json"
TABS = ("atlas", "comet", "beacon", "Atlas Review")
REF_TABS = ("atlas", "comet", "Atlas Review", "empty")
HISTORY_TABS = ("Atlas Review", "comet", "beacon", "atlas")
PROFILES = {
    "practice": "practice-history-v1",
    "demo": "history-demo", "history": "history-walkthrough",
    "overview": "overview-demo", "fetch": "fetch-demo",
    "https": "https-demo", "incremental": "incremental-demo",
    "cues": "cues-demo", "refs": "refs-demo", "checkpoints": "checkpoint-demo",
}


def options(name, args):
    # Preserve the wrappers' original argument order and reject extra paths.
    allowed = []
    if name != "history":
        allowed.append("--fresh")
    if name == "refs":
        allowed.append("--all")
    allowed.append("--check")
    if args != [flag for flag in allowed if flag in args]:
        usage = " ".join(f"[{flag}]" for flag in allowed)
        print(f"Usage: desktop/{name}.command {usage}", file=sys.stderr)
        raise SystemExit(2)
    fresh = "--fresh" in args or name == "incremental"
    return fresh, "--check" in args, "--all" in args


def tabs(name):
    if name == "practice":
        from practice_fixture import SIZES
        return tuple(SIZES)
    if name == "history":
        return HISTORY_TABS
    if name in ("checkpoints", "refs"):
        return REF_TABS
    return TABS


def prepare(name, demo):
    root = demo / "repos"
    if name == "history":
        # Case creates the profile exclusively before running the Probe.
        import history_demo
        history_demo.prepare(demo)
    elif name == "practice":
        import practice_fixture
        print("Preparing three local practice histories…", flush=True, file=sys.stderr)
        practice_fixture.create(demo, APP.parent)
    elif name == "demo":
        import fixture
        fixture.create(root, folders=True, work=True)
    elif name == "overview":
        import morning_fixture
        morning_fixture.create(root)
    elif name == "fetch":
        import fetch_fixture
        fetch_fixture.create(root)
    elif name == "https":
        # Seed once. Server.prepare will verify the same origin and clients
        # before changing their loopback URLs on each start.
        import https_fixture
        https_fixture.prepare(root)
    elif name == "cues":
        import cues_demo
        cues_demo.prepare(demo, APP.parent / "desktop-overview")
    elif name == "refs":
        import ref_fixture
        ref_fixture.create(root)
    elif name == "checkpoints":
        import checkpoint_demo
        checkpoint_demo.prepare(demo, APP.parent)
    # IncrementalServer requires a new, absent repos directory on every run.
    for folder in ("state", "cli"):
        (demo / folder).mkdir(mode=0o700, exist_ok=True)


def identity(path):
    info = path.lstat()
    return [info.st_dev, info.st_ino, getattr(info, "st_birthtime", None)]


def check_files(folder):
    # A redirect inside the state or Git directories could escape the profile
    # even if the owner marker and the top-level directory were unchanged.
    for item in folder.iterdir():
        info = item.lstat()
        if info.st_uid != os.getuid():
            raise ValueError("Unexpected owner in the demo profile.")
        if stat.S_ISDIR(info.st_mode):
            check_files(item)
        elif not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
            raise ValueError("Unexpected link or special file in the demo profile.")


def fingerprint(name, demo):
    check_files(demo)
    root = demo / "repos"
    paths = [demo / "state", demo / "cli"]
    if name != "incremental":
        paths += [root, root / ".home"]
        if name == "practice":
            # The app replaces the session file on save. Require it to
            # remain present without binding the mutable file's inode.
            if not (demo / "state/session.json").is_file():
                raise ValueError("Practice session missing. Existing files were kept.")
        else:
            paths.append(root / "expected.json")
        for tab in tabs(name):
            paths += [root / tab, root / tab / ".git"]
        if name == "history":
            paths.append(demo / "prepared")
        if name in ("fetch", "https"):
            paths += [root / "remotes" / (repo + ".git") for repo in TABS[:3]]
        if name == "https":
            paths.append(root / ".https-fixture.json")
    result = {str(path.relative_to(demo)): identity(path) for path in paths}
    if name not in ("incremental", "practice"):
        # A linked checkout can be redirected merely by editing its gitfile.
        pointer = root / "Atlas Review" / ".git"
        if pointer.stat().st_size > 8192:
            raise ValueError("Invalid linked checkout.")
        result["gitfile"] = hashlib.sha256(pointer.read_bytes()).hexdigest()
    return result


@contextmanager
def owned_profile(name, demo, new):
    info = demo.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError("Expected a private demo directory owned by this account.")
    owner = demo / OWNER
    header = {"version": 1, "name": name, "profile": str(demo), "directory": identity(demo)}
    if new:
        stamp = dict(header, paths=fingerprint(name, demo))
        with owner.open("x") as stream:
            json.dump(stamp, stream)

    # An existing folder is never adopted or repaired. Keep the advisory lock
    # for the whole app lifetime, including HTTPS origin reconfiguration.
    info = owner.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid()
            or info.st_nlink != 1 or info.st_size > 16384):
        raise ValueError("Invalid demo ownership record.")
    with os.fdopen(os.open(owner, os.O_RDONLY | os.O_NOFOLLOW), "rb") as stream:
        try:
            fcntl.flock(stream.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError("This demo is already open.") from None
        saved = json.load(stream)
        if not isinstance(saved, dict) or any(saved.get(k) != v for k, v in header.items()):
            raise ValueError("This profile does not belong to the selected demo.")
        if not new and saved.get("paths") != fingerprint(name, demo):
            raise ValueError("The demo profile was replaced or is incomplete.")
        yield stream


def run(name, args):
    fresh, check, all_refs = options(name, args)
    base = external_path(dogfood_root() / "demos")
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    profile = base / PROFILES[name]
    # A fresh run never inspects or initializes the fixed profile. Creation
    # must be exclusive even on case-insensitive filesystems.
    new = fresh or not external_path(profile).exists()
    tests = name == "history" and new
    if not os.access(APP, os.X_OK) or (tests and not os.access(PROBE, os.X_OK)):
        subprocess.run([CHECKOUT / "desktop/build.sh", *(["--tests"] if tests else [])], check=True)

    if new:
        if fresh:
            profile = Path(tempfile.mkdtemp(prefix=profile.name + ".", dir=base))
        elif name != "history":
            profile.mkdir(mode=0o700)
        prepare(name, profile)

    with owned_profile(name, profile, new) as lock:
        if name in ("https", "incremental"):
            import https_demo
            return https_demo.run(profile, APP, check, incremental=name == "incremental")

        root = profile / "repos"
        home = str(root / ".home")
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_DEMO_ROOT": str(root), "SUPER_GIT_DESKTOP_HOME": str(profile / "state"),
            "SUPER_GIT_HOME": str(profile / "cli"), "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        }
        if name == "practice":
            env["CFFIXED_USER_HOME"] = home
            env["GIT_CEILING_DIRECTORIES"] = str(root)
        flags = ["--check"] if check else []
        if name == "history":
            flags.append("--history")
        elif name in ("overview", "fetch", "cues"):
            flags.append("--overview")
        elif name == "checkpoints" or all_refs:
            flags.append("--all")
        os.set_inheritable(lock.fileno(), True)
        os.execve(APP, [str(APP), *flags, "--tabs", *(str(root / tab) for tab in tabs(name))], env)


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) < 2 or sys.argv[1] not in PROFILES:
        raise SystemExit("Choose an existing desktop walkthrough.")
    os.umask(0o077)
    try:
        raise SystemExit(run(sys.argv[1], sys.argv[2:]))
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        raise SystemExit(f"Cannot open this demo. {exc}") from None
