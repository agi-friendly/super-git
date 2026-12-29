"""One-shot synthetic oracle for the standard Organizer's hidden main-only check."""

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile

import practice


def history(count):
    # Merges, distinct dates and Unicode keep this independent from the
    # sealed linear example. Split the stream across multiple real packs.
    data = bytearray()
    for i in range(1, count + 1):
        side = i % 200 == 100
        merge = i % 200 == 101
        ref = "side" if side else "trunk"
        stamp = 1700000000 + i
        subject = f"Survey {i} · 작은 정원\n".encode()
        data.extend((
            f"commit refs/heads/{ref}\nmark :{i}\n"
            f"author Cartographer <map@example.invalid> {stamp - 60} +0900\n"
            f"committer Builder <build@example.invalid> {stamp} +0000\n"
            f"data {len(subject)}\n"
        ).encode() + subject)
        if i == 1:
            data.extend(b"M 100644 inline guide.txt\ndata 6\nfirst\n")
        else:
            parent = i - (2 if side or merge else 1)
            data.extend(f"from :{parent}\n".encode())
        if merge:
            data.extend(f"merge :{i - 1}\n".encode())
        data.extend(b"\n")
        if i == count // 2:
            data.extend(b"checkpoint\n")
    return data + b"done\n"


def create(root, count):
    tree = root / "repos" / ("Atlas 별빛" if count > 10000 else "Atlas")
    tree.mkdir(mode=0o700)
    env = practice.isolated(root / "home")
    env.update(PATH="/usr/bin", GIT_AUTHOR_NAME="Author", GIT_AUTHOR_EMAIL="author@example.invalid",
               GIT_COMMITTER_NAME="Builder", GIT_COMMITTER_EMAIL="build@example.invalid",
               GIT_AUTHOR_DATE="1700000000 +0000", GIT_COMMITTER_DATE="1700000000 +0000")

    def git(*args, data=b""):
        command = [practice.git_executable(env["PATH"]), "-c", "maintenance.auto=false", "-c", "gc.auto=0",
                   "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", *args]
        return subprocess.run(command, cwd=tree, env=env, input=data, check=True,
                              capture_output=True, timeout=45).stdout.decode().splitlines()

    git("init", "-q", "--initial-branch=trunk", "--object-format=sha1", "--template=")
    git("fast-import", "--quiet", "--done", data=history(count))
    git("read-tree", "-m", "-u", "HEAD")
    admin = tree / ".git"
    if len(list((admin / "objects/pack").glob("*.pack"))) < 2:
        raise ValueError("Expected multiple object packs.")

    paths = {"active": tree.parent / "active", "missing": tree.parent / "missing",
             "offline": root / "other/offline", "opaque": root / "other/opaque"}
    for name, path in paths.items():
        lock = ["--lock", "--reason", "Offline device"] if name == "offline" else []
        git("worktree", "add", "-q", "--detach", *lock, path, "HEAD^")
        if ((admin / "worktrees" / name / "gitdir").read_bytes() != os.fsencode(path / ".git") + b"\n"
                or not (path / ".git").is_file()):
            raise ValueError("Incorrect generated sibling.")

    # Only local data. The tracking tip is unreachable from the selected branch.
    git("config", "remote.origin.url", "https://example.invalid/offline/atlas.git")
    git("config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
    git("config", "branch.trunk.remote", "origin")
    git("config", "branch.trunk.merge", "refs/heads/trunk")
    remote, = git("commit-tree", "HEAD^{tree}", data=b"Offline preview\n")
    git("update-ref", "refs/remotes/origin/trunk", remote)
    git("tag", "landmark", "HEAD")
    git("tag", "-a", "milestone", "-m", "First map", "HEAD^")
    tip, older = git("rev-parse", "HEAD", "HEAD^")
    git("update-ref", "refs/heads/trunk", older, tip)
    git("pack-refs", "--all", "--prune")
    git("update-ref", "refs/heads/trunk", tip, older)
    git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk")
    (tree / "guide.txt").write_bytes(b"indexed\n")
    git("add", "--", "guide.txt")
    (tree / "guide.txt").write_bytes(b"working\n")
    (tree / "note.txt").write_bytes(b"untracked\n")

    # No Git process receives the mixed family after we damage the pointers.
    rows = git("rev-list", "--topo-order", "HEAD", "--")
    if (len(rows) != count or len(set(rows)) != count or rows[0] != tip or remote in rows
            or git("rev-parse", "landmark^{}", "milestone^{}", "refs/remotes/origin/HEAD") != [tip, older, remote]
            or f"{older} refs/heads/trunk" not in (admin / "packed-refs").read_text().splitlines()
            or not (admin / "index").is_file() or not (admin / "worktrees/offline/locked").is_file()):
        raise ValueError("Unexpected primary history or references.")
    for name in ("missing", "offline"):
        paths[name].rename(root / "away" / name)
    (admin / "worktrees/opaque/gitdir").write_bytes(b"invalid\0slot\n")
    return rows


def fingerprint(root):
    digest = hashlib.sha256()
    # The harness owns these exact locations. It can check every index,
    # linked checkout and metadata file without resolving any pointer.
    for name in ("repos", "other", "away"):
        folder = practice.external_path(root / name)
        if practice.dogfood.metadata(folder / practice.MARKER):
            raise ValueError("Unexpected practice marker.")
        digest.update(practice.fingerprint(folder).encode())
        for path in sorted(folder.rglob("*")):
            digest.update(str(path.lstat().st_mtime_ns).encode() + b"\n")
    return digest.hexdigest()


class Fixture:
    # Expected labels come only from the fixture generator, never the app.
    slots = (("active", False), ("missing", False), ("offline", True), ("opaque", False))

    def __init__(self, root, rows):
        self.profile = root / "profile"
        self.tree = root / "repos" / ("Atlas 별빛" if len(rows) > 10000 else "Atlas")
        self.rows = rows
        self.before = fingerprint(root)
        self.saved = None
        self.empty_profile = None

    def check(self):
        self.check_source()
        # Store opens one empty lock file. Through the first read and all
        # cancellations even a create-then-delete would change the directory.
        if self.saved is None:
            profile = practice.external_path(self.profile)
            if {p.name for p in profile.iterdir()} != {"workspace.lock"}:
                raise ValueError("A selection was saved before explicit registration.")
            lock = (profile / "workspace.lock").lstat()
            if (not stat.S_ISREG(lock.st_mode) or lock.st_nlink != 1 or lock.st_uid != os.getuid()
                    or lock.st_mode & 0o077 or lock.st_size != 0):
                raise ValueError("Unexpected workspace lock.")
            current = [(s.st_dev, s.st_ino, s.st_mtime_ns, s.st_ctime_ns) for s in (profile.lstat(), lock)]
            if self.empty_profile is not None and current != self.empty_profile:
                raise ValueError("The temporary read changed the profile.")
            self.empty_profile = current
        elif self.saved_record() != self.saved:
            raise ValueError("Unexpected profile change during review.")

    def check_source(self):
        if fingerprint(self.profile.parent) != self.before:
            raise ValueError("A generated checkout changed.")

    def saved_record(self):
        practice.external_path(self.profile)
        file = self.profile / "workspace.json"
        info = file.lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.getuid()
                or info.st_mode & 0o077 or info.st_size > 64 * 1024):
            raise ValueError("Unsafe check profile.")
        raw = file.read_bytes()
        saved = json.loads(raw)
        record = saved["main_record"]
        slots = [dict(name=name, locked=locked) for name, locked in self.slots]
        # Require exactly one receipt. Surplus fields could hide a stored
        # log, a review token or an unintended membership in a workspace.
        expected = dict(version=1, revision=1, members=[], families=[], roots=[], spaces=[],
                        tabs=[], recent=[], viewing=None, target=None, active=None, path_order=False,
                        main_record=dict(path=str(self.tree), name=self.tree.name, branch="trunk", head=self.rows[0],
                                         slots=slots, digest=record["digest"], profile=record["profile"]))
        if (any(not re.fullmatch(r"v1:[0-9a-f]{64}", record[k]) for k in ("digest", "profile"))
                or json.dumps(saved, sort_keys=True) != json.dumps(expected, sort_keys=True)):
            raise ValueError("Main-only registration did not stay isolated.")
        return hashlib.sha256(raw).hexdigest(), info.st_ino, info.st_mtime_ns

    def verify(self, report, restart):
        self.check_source()
        size = len(self.rows)
        offsets = [0, 100, 0, (size - 1) // 100 * 100, 0]
        pages = [dict(offset=i, shas=self.rows[i:i + 100]) for i in offsets]
        mode = "paged" if size > 10000 else "indexed"
        warnings = len(self.slots)
        locked = sum(flag for _, flag in self.slots)
        history = dict(head=self.rows[0], total=size, warnings=warnings, locked=locked, mode=mode)
        # The unsaved route must show real rows before registration. Compare
        # both reads to Git, never use one renderer reply as the other's oracle.
        temporary = None if restart else dict(history, pages=pages[:3], cancelled=2)
        expected = dict(history, ok=True, saved=restart, pages=pages, temporary=temporary)
        if json.dumps(report, sort_keys=True) != json.dumps(expected, sort_keys=True):
            raise ValueError("The direct primary history disagrees with Git.")
        record = self.saved_record()
        if (restart and record != self.saved) or (not restart and self.saved is not None):
            raise ValueError("Reopening the main checkout changed its saved record.")
        self.saved = record
        temporary_summary = None if restart else dict(
            offsets=offsets[:3], cancelled=2, matches=sum(len(page["shas"]) for page in pages[:3]))
        return dict(ok=True, restart=restart, mode=mode, history=size, warnings=warnings, locked=locked, offsets=offsets,
                    matches=sum(len(page["shas"]) for page in pages), temporary=temporary_summary,
                    unchanged_sha256=self.before,
                    profile_sha256=record[0], oracle_sha256=hashlib.sha256("\n".join(self.rows).encode()).hexdigest())


def prepare(base, large=False):
    base = practice.external_path(base)
    info = base.lstat()
    if info.st_uid != os.getuid() or info.st_mode & 0o077 or base.parts[-2:] != ("organizer", "v1"):
        raise ValueError("Expected a private Organizer test directory.")
    root = Path(tempfile.mkdtemp(prefix="main-check-large-" if large else "main-check-", dir=base))
    for name in ("home", "repos", "profile", "other", "away"):
        (root / name).mkdir(mode=0o700)
    return Fixture(root, create(root, 10001 if large else 1000))
