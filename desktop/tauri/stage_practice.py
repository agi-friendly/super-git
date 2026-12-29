"""Stage Practice for two fixed macOS Writer Lab profiles. No path or approval arguments."""

import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import stat
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import writer_lab as lab
import practice

LOCAL = "local-writer-stage-"
CHECK = "workspace-check-writer-stage-"
PARENT = Path("writer-lab/organizer/v1")
SUFFIX = r"[a-z0-9_]{8}"
LOG = "writer-v1.jsonl"
SEALS = "writer-v1.sha256"
HEADER = b'{"version":1}\n'


def require(condition):
    if not condition:
        raise ValueError("Unverified Stage Practice session.")


def directory(path):
    return os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY)


def issue(path, mode, data):
    flags = os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_WRONLY
    with os.fdopen(os.open(path, flags, mode), "wb") as stream:
        stream.write(data())
        stream.flush()
        os.fsync(stream.fileno())


def seal(base, device):
    # The two first-open markers are appended independently. Bind their
    # original identities (including this seal) in the native verifier's order.
    digest = hashlib.sha256(b"writer-stage.v1\0" + os.fsencode(base) + b"\0")
    for name in (".", "home", "xdg", "profile", "peer", "repos",
                 "repos/Atlas", "repos/Atlas/.git", "repos/Garden", "repos/Garden/.git",
                 "writer-v1", "profile-v1", "peer-v1", "pair-v1"):
        info = (base / name).lstat()
        require(info.st_dev == device and info.st_uid == os.getuid())
        if name.endswith("-v1"):
            require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1)
            require(stat.S_IMODE(info.st_mode) == (0o400 if name == "pair-v1" else 0o600))
        else:
            require(stat.S_ISDIR(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o700)
        digest.update(f"{info.st_dev}:{info.st_ino}:{int(info.st_birthtime)}\n".encode("ascii"))
    return digest.digest()


def new_pair(root, device, check):
    # Only a fresh synthetic pair may be enrolled. Never re-run fixture
    # setup against a prior pair, even when a profile is missing.
    # Git setup inherits stderr in the original launcher. Keep even its
    # failures out of the terminal and the machine-readable check result.
    saved = os.dup(2)
    try:
        with open(os.devnull, "wb") as sink:
            os.dup2(sink.fileno(), 2)
            generated = lab.prepare(root, fresh=True, check=check).parent
    finally:
        os.dup2(saved, 2)
        os.close(saved)
    prefix = CHECK if check else LOCAL
    base = Path(tempfile.mkdtemp(prefix=prefix, dir=generated.parent))
    require(re.fullmatch(prefix + SUFFIX, base.name))
    lab.private(base, device)
    generated.rename(base)
    lab.private(base, device)
    peer = base / "peer"
    peer.mkdir(mode=0o700)
    issue(base / "peer-v1", 0o600, lambda: f"{peer.lstat().st_ino}\n".encode("ascii"))
    marker = base / "writer-v1"
    require(lab.private_bytes(marker, 2) == b"1\n")
    with os.fdopen(os.open(marker, os.O_NOFOLLOW | os.O_WRONLY | os.O_NONBLOCK), "wb") as stream:
        stream.write(b"S\n")
        stream.flush()
        os.fsync(stream.fileno())
    issue(base / "pair-v1", 0o400, lambda: seal(base, device))
    fd = directory(base)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)
    return base


def check_files(folder, device, names):
    # An opened profile must not be bootstrapped again. Leave content and
    # recovery validation to its native owner under the workspace lock.
    for name in names:
        info = (folder / name).lstat()
        require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_dev == device)
        require(info.st_uid == os.getuid() and stat.S_IMODE(info.st_mode) == 0o600)
        require(info.st_size == 0 if name == "workspace.lock" else info.st_size > 0)


def opened(base, name, device):
    profile = base / name
    marker = base / (name + "-v1")
    proof = f"{profile.lstat().st_ino}\n".encode("ascii")
    size = marker.lstat().st_size
    require(0 < size <= 64)
    raw = lab.private_bytes(marker, size)
    if raw == proof:
        require(not any(profile.iterdir()))
        return False
    require(raw == proof + b"opened\n")
    check_files(profile, device, ("workspace.lock", "workspace.json", LOG, SEALS))
    return True


def verify(base, device):
    practice.external_path(base)
    for index in range(len(PARENT.parts)):
        lab.private(base.parents[index], device)
    expected = seal(base, device)
    require(lab.private_bytes(base / "writer-v1", 2) == b"S\n")
    fd = os.open(base / "pair-v1", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        require(stream.read(33) == expected)
    primary = opened(base, "profile", device)
    peer = opened(base, "peer", device)
    require(primary or not peer)
    if primary:
        lab.private(base / "shared", device)
        check_files(base / "shared", device, (LOG, SEALS))
    else:
        require(practice.dogfood.metadata(base / "shared") is None)
    return primary, peer


def manual(root, device, peer, fd):
    current = root / "current"
    pending = root / "current.new"
    require(practice.dogfood.metadata(pending) is None)
    if practice.dogfood.metadata(current) is None:
        require(not peer)
        parent = practice.external_path(root / PARENT)
        if practice.dogfood.metadata(parent):
            lab.private(parent, device)
            # Losing the pointer must not silently create a replacement pair.
            require(all(re.fullmatch(CHECK + SUFFIX, item.name) for item in parent.iterdir()))
        base = new_pair(root, device, False)
        require(verify(base, device) == (False, False))
        token = base.name[len(LOCAL):].encode("ascii") + b"\n"
        issue(pending, 0o600, lambda: token)
        # Publish without replacing another session. A partial publication
        # stays unavailable for inspection, never repaired on a retry.
        os.link(pending, current, follow_symlinks=False)
        pending.unlink()
        os.fsync(fd)
    token = lab.private_bytes(current, 9)
    require(re.fullmatch(SUFFIX + "\n", token.decode("ascii")))
    return root / PARENT / (LOCAL + token[:8].decode("ascii"))


def prepare(root: Path, *, check=False, peer=False) -> Path:
    require(sys.platform == "darwin" and root.name == "stage-practice")
    require(type(check) is bool and type(peer) is bool and not (peer and check))
    previous = os.umask(0o077)
    try:
        if peer:
            require(practice.dogfood.metadata(practice.external_path(root)) is not None)
        device = lab.prepare_root(root)
        require(stat.S_IMODE(root.lstat().st_mode) == 0o700)
        # Serialize enrollment only. Each window keeps its own native profile
        # lock, and the native shared ledger arbitrates later stage requests.
        fd = directory(root)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            base = new_pair(root, device, True) if check else manual(root, device, peer, fd)
            primary, _ = verify(base, device)
            require(primary or not peer)
            return base / ("peer" if peer else "profile")
        finally:
            os.close(fd)
    finally:
        os.umask(previous)


def launch(profile, check):
    # Never relay a picker request or consent over stdin. A Terminal
    # interrupt must not kill a native installation already in progress.
    def interrupt(*_):
        os.write(2, b"Quit Stage Practice in the app. Waiting for it to exit safely.\n")

    flags = ["--check"] if check else []
    previous = signal.signal(signal.SIGINT, interrupt)
    try:
        with tempfile.TemporaryDirectory(dir=profile.parent, prefix="run-") as scratch:
            with subprocess.Popen([lab.APP, *flags, "--workspace-writer", profile],
                                  cwd=scratch, env=lab.environment(profile, scratch, check),
                                  start_new_session=True, stdin=subprocess.DEVNULL,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as child:
                raw = child.stdout.read(lab.organizer.REPORT_LIMIT + 1)
                while child.stdout.read(65536):
                    pass
    finally:
        signal.signal(signal.SIGINT, previous)
    require(child.returncode == 0)
    if not check:
        require(not raw)
        return
    require(len(raw) <= lab.organizer.REPORT_LIMIT and raw.endswith(b"\n") and raw.count(b"\n") == 1)
    label = "A" if profile.name == "profile" else "B"
    result = dict(ok=True, writer=True, stageTrial=label, cancelled=2, retained=True, emptyHistory=True)
    expected = dict(ok=True, primary=result, secondary=None)
    require(json.dumps(json.loads(raw), sort_keys=True) == json.dumps(expected, sort_keys=True))
    return result


def seeded(profile):
    state = profile / "workspace.json"
    size = state.lstat().st_size
    require(0 < size <= 1024 * 1024)
    saved = json.loads(lab.private_bytes(state, size))
    require(saved["tabs"] == [0, 1] and saved["target"] == 0 and saved["viewing"] == 1)
    require(saved["roots"] == [] and "drafts" not in saved)
    rows = [entry["checkout"] for entry in saved["members"]]
    require(len(rows) == 2 and rows[0]["member_id"] != rows[1]["member_id"])
    for row, name in zip(rows, lab.NAMES):
        tree = profile.parent / "repos" / name
        require(row["path"] == str(tree) and row["git_dir"] == str(tree / ".git"))
        require(row["main"] is True and row["branch"] == "main" and row["scope"] is None)
    require(lab.private_bytes(profile / LOG, len(HEADER)) == HEADER)
    seed = lab.private_bytes(profile / SEALS, 32)
    require(any(seed))
    return rows, seed


def check_pair(base):
    repos = base / "repos"
    shared = base / "shared"
    owner, peer = base / "profile", base / "peer"
    before = lab.fingerprint(repos)
    device = base.lstat().st_dev
    require(verify(base, device) == (False, False))
    peer_before = lab.organizer.digest(peer)
    try:
        first = launch(owner, True)
        require(verify(base, device) == (True, False))
        require(lab.fingerprint(repos) == before and lab.organizer.digest(peer) == peer_before)
        members, a = seeded(owner)
        # The peer may read A's shared reservation binding. Neither hidden
        # launch may create an operation, even an unresolved one.
        atlas = members[0]
        fields = ["stage-pair.v1", atlas["path"], atlas["git_dir"], atlas["member_id"]]
        key = hashlib.sha256(json.dumps(fields, separators=(",", ":"), ensure_ascii=False).encode()).digest()
        line = json.dumps({"Bound": {"member": list(key)}}, separators=(",", ":")).encode() + b"\n"
        require({p.name for p in shared.iterdir()} == {LOG, SEALS})
        require(lab.private_bytes(shared / LOG, len(HEADER + line)) == HEADER + line)
        chain = lab.private_bytes(shared / SEALS, 64)
        require(any(chain[:32]) and hashlib.sha256(chain[:32] + line).digest() == chain[32:])
        pinned = lab.organizer.digest(owner), lab.organizer.digest(shared)
        second = launch(peer, True)
        require(verify(base, device) == (True, True))
        require(pinned == (lab.organizer.digest(owner), lab.organizer.digest(shared)))
        other, b = seeded(peer)
        require(other == members and len({a, b, chain[:32]}) == 3)
    finally:
        require(lab.fingerprint(repos) == before)
    return dict(ok=True, runs=[first, second], unchanged=True)


def main(args):
    if args not in ([], ["--peer"], ["--check"], ["--setup-only"]):
        print("Usage: StagePractice.command [--peer | --check | --setup-only]", file=sys.stderr)
        return 2
    try:
        require(sys.platform == "darwin")
        if args != ["--setup-only"]:
            require(lab.APP.is_file() and os.access(lab.APP, os.X_OK))
        # An explicit external directory is required even for a double-click.
        override = practice.dogfood.OVERRIDE
        require("SUPER_GIT_DOGFOOD_ROOT" in os.environ or
                (override and practice.dogfood.metadata(override)))
        root = practice.dogfood_root() / "stage-practice"
        check = args == ["--check"]
        profile = prepare(root, check=check, peer=args == ["--peer"])
        if args == ["--setup-only"]:
            print(profile)
        elif check:
            print(json.dumps(check_pair(profile.parent)))
        else:
            launch(profile, False)
        return 0
    except (Exception, SystemExit, KeyboardInterrupt):
        print("Stage Practice could not verify or finish this session. Existing data kept.", file=sys.stderr)
        return 1


if __name__ == "__main__":
    os.umask(0o077)
    os.environ["PATH"] = "/usr/bin"
    sys.exit(main(sys.argv[1:]))
