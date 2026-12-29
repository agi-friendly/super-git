"""Run a macOS primary-only example with mixed refs and four quarantined linked records."""

import argparse
import hashlib
from itertools import islice
import json
import os
from pathlib import Path
import signal
import stat
import subprocess
import sys
import tempfile
import time
from typing import NamedTuple

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import organizer
import practice
from fetch_practice import prepare_root

APP = (HERE.parents[1] / "target/primary-logs-build/release/bundle/macos"
       / "Super Git Primary Refs.app/Contents/MacOS/super-git-log")
REMOTE = "55cca8320c68f3f1d31de03527d69fe237abc40b"
HEAD = "d495503433db9477516a7a0fa83de722e4e5ec73"
SECOND = "bb8c16d72cda42738e526fbe2686bc9510fbdfdc"
TAG = "628080d679fa0860de84241da1bbb4b1a29aaa80"
ORACLE = "f9ee7a4d0d7c688528b9e06b7730cb978640eaca0f90bd5ee707cffd8a5150d2"
LARGE_HEAD = "f39815fc6880ee37c6930b3ccdf299630a339ab8"
LARGE_SECOND = "05dcacfc65ae122d30f8c4607f55714aedd3d47e"
LARGE_TAG = "207f062895905eb89c6c5ee6dde237e4f9f2ee26"
LARGE_ORACLE = "611c7cb91f8b5a740c6b7c4a1af35c1b4abb7929491e6d7a5f4dcc17ad3c617b"
SLOTS = [dict(name=name, locked=name == "offline")
         for name in ("absent", "active", "offline", "opaque")]


class Example(NamedTuple):
    folder: str
    count: int
    head: str
    second: str
    tag: str
    oracle: str
    mode: str


STANDARD = Example("primary-refs", 1000, HEAD, SECOND, TAG, ORACLE, "indexed")
LARGE = Example("primary-refs-large", 10100, LARGE_HEAD, LARGE_SECOND, LARGE_TAG, LARGE_ORACLE, "paged")


def example_for(profile):
    for example in (STANDARD, LARGE):
        if profile.parent.parent.parts[-3:] == (example.folder, "organizer", "v1"):
            return example
    raise ValueError("Unexpected Primary Refs profile location.")


def environment(profile):
    home = profile.parent / "home"
    organizer.private(home)
    if any(practice.dogfood.metadata(home / part) for part in (".gitconfig", "git", ".config")):
        raise ValueError("Unexpected settings in the example home.")
    env = practice.isolated(home)
    env["PATH"] = "/usr/bin"
    return env


def create(profile):
    root = profile.parent
    example = example_for(profile)
    if any(profile.iterdir()):
        raise ValueError("Expected a new Primary Refs example.")
    tree = root / "repos/Atlas"
    tree.mkdir(mode=0o700)
    env = environment(profile)
    env.update(GIT_AUTHOR_NAME="Atlas Demo", GIT_AUTHOR_EMAIL="author@example.invalid",
               GIT_COMMITTER_NAME="Atlas Builder", GIT_COMMITTER_EMAIL="builder@example.invalid",
               GIT_AUTHOR_DATE="1700001000 +0000", GIT_COMMITTER_DATE="1700001000 +0000")

    def git(*args, data=b"", cwd=tree, **extra):
        command = [practice.git_executable(env["PATH"]), "-c", "maintenance.auto=false",
                   "-c", "gc.auto=0", "-c", "core.logAllRefUpdates=false",
                   "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", *args]
        return subprocess.run(command, cwd=cwd, env=dict(env, **extra), input=data,
                              check=True, capture_output=True, timeout=45).stdout

    init = ["init", "-q", "--initial-branch=main", "--object-format=sha1", "--template="]
    git(*init)
    admin = tree / ".git"
    stream = bytearray()
    for number in range(1, example.count + 1):
        stamp = 1700000000 + number
        subject = f"Atlas route {number:04d}\n"
        stream.extend((
            f"commit refs/heads/main\nmark :{number}\n"
            f"author Atlas Demo <author@example.invalid> {stamp} +0000\n"
            f"committer Atlas Builder <builder@example.invalid> {stamp} +0000\n"
            f"data {len(subject)}\n{subject}"
        ).encode("ascii"))
        if number == 1:
            stream.extend(b"M 100644 inline map.txt\ndata 8\njourney\n")
        else:
            stream.extend(f"from :{number - 1}\n".encode("ascii"))
        stream.extend(b"\n")

    # Collect the independent history before any linked records exist.
    # Use a separate ref namespace so only explicit heads appear in Atlas.
    with tempfile.TemporaryDirectory(dir=root / "home") as scratch:
        git(*init, "--bare", cwd=scratch)
        git("fast-import", "--quiet", "--done", data=stream + b"done\n", cwd=scratch,
            GIT_OBJECT_DIRECTORY=str(admin / "objects"))
        oracle = git("rev-list", "refs/heads/main", cwd=scratch,
                     GIT_OBJECT_DIRECTORY=str(admin / "objects"))
    if (hashlib.sha256(oracle).hexdigest() != example.oracle
            or oracle[:82] != f"{example.head}\n{example.second}\n".encode("ascii")):
        raise ValueError("Unexpected primary history.")
    git("update-ref", "refs/heads/main", example.head)
    git("read-tree", "-m", "-u", "HEAD")
    paths = {"absent": tree.parent / "absent", "active": tree.parent / "active",
             "offline": root / "other/offline", "opaque": root / "other/opaque"}
    git("worktree", "add", "-q", "-b", "absent", paths["absent"], "HEAD^")
    git("worktree", "add", "-q", "--detach", paths["active"], "HEAD^")
    git("worktree", "add", "-q", "--detach", "--lock", "--reason", "Offline storage",
        paths["offline"], "HEAD^")
    git("worktree", "add", "-q", "--detach", paths["opaque"], "HEAD^")

    # Use only local refs. The independent root commit must survive the
    # object checks but must never become part of the HEAD history.
    remote = git("commit-tree", "HEAD^{tree}", data=b"Atlas remote\n")
    if remote != f"{REMOTE}\n".encode("ascii") or remote in oracle:
        raise ValueError("Unexpected remote-tracking example.")
    git("update-ref", "refs/remotes/origin/main", REMOTE)
    git("tag", "atlas-light", example.head)
    git("tag", "-a", "atlas-annotated", "-m", "Atlas milestone", example.second)
    # Simulate a main branch advancing after packing. Neither update
    # changes the index, the checked-out files or the linked worktrees.
    git("update-ref", "refs/heads/main", example.second, example.head)
    git("pack-refs", "--all", "--prune")
    git("update-ref", "refs/heads/main", example.head, example.second)
    git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main")
    if git("rev-list", "HEAD", "--") != oracle:
        raise ValueError("The mixed refs changed primary history.")

    # The fixture creator alone checks both pointers while they are valid.
    # Neither the manual broker nor the reader needs endpoint access.
    for name, path in paths.items():
        record = admin / "worktrees" / name
        if ((record / "gitdir").read_bytes() != os.fsencode(path / ".git") + b"\n"
                or (path / ".git").read_bytes() != b"gitdir: " + os.fsencode(record) + b"\n"):
            raise ValueError("Unexpected linked record.")
    packed = [line for line in (admin / "packed-refs").read_text(encoding="ascii").splitlines()
              if not line.startswith("#")]
    if ((admin / "HEAD").read_bytes() != b"ref: refs/heads/main\n"
            or (admin / "refs/heads/main").read_bytes() != oracle[:41]
            or (admin / "refs/remotes/origin/HEAD").read_bytes() != b"ref: refs/remotes/origin/main\n"
            or packed != [f"{example.second} refs/heads/absent", f"{example.second} refs/heads/main",
                          f"{REMOTE} refs/remotes/origin/main", f"{example.tag} refs/tags/atlas-annotated",
                          f"^{example.second}", f"{example.head} refs/tags/atlas-light"]
            or (admin / "worktrees/offline/locked").read_bytes().splitlines() != [b"Offline storage"]
            or any(practice.dogfood.metadata(admin / name) for name in (
                "refs/heads/absent", "refs/remotes/origin/main", "refs/tags/atlas-annotated",
                "refs/tags/atlas-light", "hooks",
                "objects/info/alternates", "objects/info/commit-graph",
                "objects/info/commit-graphs", "objects/pack/multi-pack-index"))):
        raise ValueError("Unexpected primary layout.")

    # No Git command runs on this live family after setup. Keep both moved
    # trees intact for the independent check and never follow the bad record.
    for name in ("absent", "offline"):
        paths[name].rename(root / "quarantine" / name)
    (admin / "worktrees/opaque/gitdir").write_bytes(b"invalid\0slot\n")
    with (root / "heads.txt").open("xb") as stream_file:
        stream_file.write(oracle)


def private_file(path, limit):
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_nlink != 1
            or info.st_mode & 0o077 or info.st_size > limit):
        raise ValueError("Expected a bounded private example file.")
    with path.open("rb") as source:
        return source.read(limit + 1)


def fingerprint(profile, *, check=False):
    root = profile.parent
    tree = root / "repos/Atlas"
    slots = tree / ".git/worktrees"
    organizer.private(tree.parent)
    digest = hashlib.sha256()
    device = root.lstat().st_dev

    def bind(path):
        info = path.lstat()
        if info.st_dev != device or info.st_uid != os.getuid() or not stat.S_ISDIR(info.st_mode):
            raise ValueError("Unexpected example directory.")
        digest.update(json.dumps([str(path.relative_to(root)), info.st_dev, info.st_ino,
                                  info.st_mode, info.st_mtime_ns]).encode())

    def include(path):
        info = path.lstat()
        if info.st_dev != device:
            raise ValueError("The example changed volumes.")
        # The shared digest rejects links and bounds entries and bytes.
        # Also detect mtime refreshes of byte-identical files.
        digest.update(str(path.relative_to(root)).encode() + b"\0")
        directory = stat.S_ISDIR(info.st_mode)
        if directory and practice.dogfood.metadata(path / practice.MARKER) is not None:
            raise ValueError("Unexpected practice marker.")
        digest.update(practice.fingerprint(path).encode("ascii"))
        entries = sorted(path.rglob("*")) if directory else []
        for item in [path, *entries]:
            digest.update(str(item.lstat().st_mtime_ns).encode("ascii") + b"\n")

    # Never enumerate Atlas's parent or resolve a linked target. In the
    # manual broker even a slot's pointer and lock reason remain opaque.
    bind(tree)
    if sorted(islice(tree.iterdir(), 3)) != [tree / ".git", tree / "map.txt"]:
        raise ValueError("Unexpected primary files.")
    include(tree / "map.txt")
    bind(tree / ".git")
    entries = sorted(islice((tree / ".git").iterdir(), 33))
    if len(entries) > 32 or slots not in entries:
        raise ValueError("Unexpected primary metadata.")
    for entry in entries:
        if entry != slots:
            include(entry)
    bind(slots)
    if sorted(islice(slots.iterdir(), 5)) != [slots / s["name"] for s in SLOTS]:
        raise ValueError("Unexpected linked record names.")
    for slot in SLOTS:
        record = slots / slot["name"]
        bind(record)
        lock = practice.dogfood.metadata(record / "locked")
        if ((lock is not None) != slot["locked"]
                or lock and (lock.st_dev != device or lock.st_uid != os.getuid()
                             or not stat.S_ISREG(lock.st_mode) or lock.st_nlink != 1)):
            raise ValueError("Unexpected lock metadata.")
        if lock:
            digest.update(json.dumps([lock.st_ino, lock.st_mode, lock.st_mtime_ns]).encode())

    if check:
        # Only the hidden QA oracle fingerprints the generated slot files
        # and exact sibling trees. These paths never come from Git records.
        organizer.private(root / "other")
        organizer.private(root / "quarantine")
        include(slots)
        for name in ("repos/active", "other/opaque", "quarantine/absent", "quarantine/offline"):
            include(root / name)
    return digest.hexdigest()


def verify(profile, seal):
    root = profile.parent
    example = example_for(profile)
    organizer.private(root)
    organizer.private(profile)
    if (private_file(root / "examples.sha256", 64) != seal.encode("ascii")
            or fingerprint(profile) != seal):
        raise ValueError("The examples changed.")
    oracle = private_file(root / "heads.txt", example.count * 41)
    if hashlib.sha256(oracle).hexdigest() != example.oracle:
        raise ValueError("The Git oracle changed.")
    return oracle.decode("ascii").splitlines()


def prepare(check, fresh, large=False):
    if sys.platform != "darwin":
        raise ValueError("This separate example requires macOS.")
    override = practice.dogfood.OVERRIDE
    if ("SUPER_GIT_DOGFOOD_ROOT" not in os.environ
            and (override is None or practice.dogfood.metadata(override) is None)):
        raise ValueError("Set an external example directory.")
    example = LARGE if large else STANDARD
    base = practice.dogfood_root() / example.folder / "organizer/v1"
    prepare_root(base)
    name = "practice-check" if check else "practice-v1"
    if check or fresh:
        root = Path(tempfile.mkdtemp(prefix=name + "-", dir=base))
        new = True
    else:
        root = practice.external_path(base / name)
        new = practice.dogfood.metadata(root) is None
        if new:
            root.mkdir(mode=0o700)
    organizer.private(root)
    profile = root / "profile"
    if new:
        for directory in ("profile", "home", "repos", "other", "quarantine"):
            (root / directory).mkdir(mode=0o700)
        create(profile)
        with (root / "examples.sha256").open("x", encoding="ascii") as stamp:
            stamp.write(fingerprint(profile))
    seal = private_file(root / "examples.sha256", 64).decode("ascii")
    oracle = verify(profile, seal)
    if not new:
        # A cancelled first visit can leave a lock but no grant. Never
        # silently replace an existing restricted profile with a new one.
        if private_file(profile / "workspace.lock", 0):
            raise ValueError("Unexpected workspace lock.")
        if practice.dogfood.metadata(profile / "workspace.json") is not None:
            saved_grant(profile, oracle)
    return profile, seal


def broker(child, profile, seal, check, restart):
    report = None
    picks = 0
    while True:
        line = child.stdout.readline(organizer.REPORT_LIMIT + 1)
        if not line:
            break
        if report is not None or len(line) > organizer.REPORT_LIMIT or not line.endswith(b"\n"):
            raise ValueError("Invalid launcher response.")
        if line == b"SG_PICK folder\n":
            picks += 1
            if check and (restart or picks > 2):
                raise ValueError("Unexpected picker request.")
            verify(profile, seal)
            reply = json.dumps({"path": str(profile.parent / "repos/Atlas")})
            child.stdin.write(reply.encode("ascii") + b"\n")
            child.stdin.flush()
        elif check and line.startswith(b"{"):
            report = json.loads(line)
        else:
            raise ValueError("Unsupported launcher request.")
    if check and (report is None or picks != (0 if restart else 2)):
        raise ValueError("Missing picker or report.")
    return report


def saved_grant(profile, oracle):
    example = example_for(profile)
    raw = private_file(profile / "workspace.json", 8 * 1024 * 1024)
    saved = json.loads(raw)
    row, = saved["primary_logs"]
    tree = profile.parent / "repos/Atlas"
    tags = sorted([dict(oid=example.tag, peeled=example.second, packed=True),
                   dict(oid=example.head, peeled=None, packed=True)], key=lambda item: item["oid"])
    if (saved["revision"] != 1 or row["name"] != "Atlas" or not row["proof"].startswith("v3:")
            or row["refs"] != sorted([*oracle[:2], REMOTE])
            or json.dumps(row["tags"], sort_keys=True) != json.dumps(tags, sort_keys=True)
            or any(saved[k] != [] for k in ("members", "families", "tabs", "spaces", "roots", "recent"))
            or any(saved[k] is not None for k in ("target", "viewing", "active"))
            or any(k in saved for k in ("drafts", "bookmarks", "linked", "checkpoints", "copy_id"))
            or row["path"] != str(tree) or row["git_dir"] != str(tree / ".git")
            or row["head"] != example.head or row["branch"] != "main"
            or json.dumps(row["slots"], sort_keys=True) != json.dumps(SLOTS, sort_keys=True)
            or not all(row[k] for k in ("family", "instance", "member_id", "proof"))):
        raise ValueError("The profile is missing, incorrect or granted ordinary access.")
    # Only the registration may survive restart. A page, index seed or
    # manifest witness must never be part of the profile.
    if any(item in raw for item in (b'Atlas route ', b'"checksum"', b'"manifest"', b'"raw"', b'"ticket"')):
        raise ValueError("Unexpected persisted history.")
    return hashlib.sha256(raw).hexdigest()


def interrupt(*_):
    raise InterruptedError("Primary Refs stopped.")


def launch(profile, seal, check, restart=False):
    args = [APP, *(["--check"] if check else []), "--primary-logs", profile]
    example = example_for(profile)
    oracle = verify(profile, seal)
    env = environment(profile)
    start = time.monotonic()
    try:
        with subprocess.Popen(args, cwd=env["HOME"], env=env, start_new_session=True,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL) as child:
            # The native check owns its 120 s deadline. Also bound partial
            # launcher messages and wait for the owner on interruption.
            previous = signal.signal(signal.SIGALRM, interrupt)
            try:
                if check:
                    signal.alarm(150)
                report = broker(child, profile, seal, check, restart)
                if child.wait() != 0:
                    raise ValueError("Primary Refs failed.")
            except BaseException:
                child.kill()
                raise
            finally:
                signal.alarm(0)
                signal.signal(signal.SIGALRM, previous)
        elapsed = round((time.monotonic() - start) * 1000)
    finally:
        verify(profile, seal)
    if not check:
        return None

    offsets = (0, 100, 0, example.count - 100, 0)
    expected = dict(restart=restart, head=example.head, branch="main", warnings=4, locked=1,
                    mode=example.mode, pages=[dict(offset=i, shas=oracle[i:i + 100]) for i in offsets])
    primary = report["primary"]
    if (report["ok"] is not True or primary["ok"] is not True or report.get("secondary") is not None
            or json.dumps(primary["observations"], sort_keys=True) != json.dumps(expected, sort_keys=True)):
        raise ValueError("The primary log disagrees with Git.")
    timings = primary["elapsedMs"]
    names = ("open", "next", "previous", "oldest", "first", "reopen")
    if len(timings) != len(names) or any(type(ms) is not int or not 0 <= ms <= 120_000 for ms in timings):
        raise ValueError("Invalid primary timing report.")
    return dict(restart=restart, elapsed_ms=elapsed, mode=example.mode, offsets=offsets,
                matches=500, warnings=4, locked=1,
                page_ms=dict(zip(names, timings)), profile_sha256=saved_grant(profile, oracle))


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--check", action="store_true", help="Check first registration and restart out of view")
    parser.add_argument("--fresh", action="store_true", help="Leave earlier examples untouched and start separately")
    parser.add_argument("--large", action="store_true", help="Use the separate 10,100-commit paged example")
    args = parser.parse_args()
    if not APP.is_file() or not os.access(APP, os.X_OK) or APP.resolve(strict=True) != APP:
        raise ValueError("Build Primary Refs first.")
    profile, seal = prepare(args.check, args.fresh, args.large)
    if not args.check:
        launch(profile, seal, False)
        return
    all_trees = fingerprint(profile, check=True)
    runs = []
    for restart in (False, True):
        runs.append(launch(profile, seal, True, restart))
        if fingerprint(profile, check=True) != all_trees:
            raise ValueError("Changed synthetic checkout or linked record.")
    if runs[0]["profile_sha256"] != runs[1]["profile_sha256"]:
        raise ValueError("Restart changed the primary grant.")
    example = example_for(profile)
    result = dict(ok=True, evidence=profile.parent.name, history=example.count, oracle_sha256=example.oracle,
                  unchanged_sha256=seal, all_trees_sha256=all_trees, runs=runs)
    with (profile.parent / "check.json").open("x", encoding="ascii") as out:
        json.dump(result, out)
    print(json.dumps(result))


if __name__ == "__main__":
    os.umask(0o077)
    signal.signal(signal.SIGTERM, interrupt)
    signal.signal(signal.SIGHUP, interrupt)
    try:
        main()
    except (KeyboardInterrupt, Exception):
        raise SystemExit("Cannot verify Primary Refs. Existing data kept. "
                         "Check the isolated build and example root or try --fresh.") from None
