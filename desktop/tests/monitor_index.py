"""Check status against a known synthetic checkout before the guard forwards it."""

import json
import os
from pathlib import Path
import stat
import sys


def record_sources(output, admins):
    # Record trusted coordinates during fixture setup. Never resolve a gitfile
    # or ask Git to locate the index once the monitor preferences are active.
    repos = output / "repos"
    mapping = {}
    for tree, admin in admins.items():
        assert tree.is_relative_to(repos) and admin.is_relative_to(repos)
        assert tree.resolve(strict=True) == tree and admin.resolve(strict=True) == admin
        mapping[str(tree)] = str(admin / "index")
    (output / "status-indexes.json").write_text(json.dumps(mapping), encoding="utf-8")


def stamp(info):
    return (info.st_dev, info.st_ino, info.st_mode, info.st_nlink, info.st_size,
            info.st_ctime_ns, info.st_mtime_ns)


def live_stamps(output):
    indexes = json.loads((output / "status-indexes.json").read_text(encoding="utf-8"))
    return {tree: stamp(Path(index).lstat()) for tree, index in indexes.items()}


def read_index(path):
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as file:
        info = os.fstat(file.fileno())
        assert stat.S_ISREG(info.st_mode) and info.st_nlink == 1
        assert info.st_uid == os.getuid() and 0 < info.st_size <= 8 * 1024 * 1024
        data = file.read(info.st_size + 1)
        assert len(data) == info.st_size
        assert stamp(info) == stamp(os.fstat(file.fileno())) == stamp(path.lstat())
        return info, data


def check(output, checkout, env):
    assert checkout == env["GIT_WORK_TREE"] == env.get("QA_STATUS_TARGET", checkout)
    assert "GIT_COMMON_DIR" not in env
    live = Path(json.loads((output / "status-indexes.json").read_text(encoding="utf-8"))[checkout])
    assert live.is_relative_to(output / "repos") and live.resolve(strict=True) == live
    directory = Path(env["GIT_DIR"])
    assert directory.parent == output / "tmp" and directory.name != ".."
    assert str(directory) == env["GIT_DIR"] and directory.resolve(strict=True) == directory
    info = directory.lstat()
    assert stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid() and stat.S_IMODE(info.st_mode) == 0o700
    copy = directory / "index"
    assert env["GIT_INDEX_FILE"] == str(copy)
    # The index mtime participates in Git's detection of same-size edits.
    # A fresh timestamp or another checkout's copy can yield a false clean.
    source, expected = read_index(live)
    private, actual = read_index(copy)
    assert not os.path.samestat(source, private)
    assert actual == expected and private.st_mtime_ns == source.st_mtime_ns
    assert stamp(source) == stamp(live.lstat())


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 3:
        raise SystemExit(1)
    try:
        check(Path(sys.argv[1]), sys.argv[2], os.environ)
    except (AssertionError, KeyError, OSError, ValueError, RuntimeError):
        raise SystemExit(1) from None
