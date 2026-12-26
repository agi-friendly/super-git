"""Create an isolated folder tree with known discovery boundaries and decoys."""

import json
import os
from pathlib import Path
import stat

from dogfood import external_path, qa_output
from fixture import commit, digest, expected_log, git
from manager_fixture import TABS, build_family, create as create_manager


WORKSHOP = ("workshop/East Bay/atlas", "workshop/East Bay/Atlas Review",
            "workshop/서쪽 항구/atlas", "workshop/서쪽 항구/야간 검토")
NEW_ARRIVAL = "workshop/new-arrival"
DEPTH_LIMIT = "depth/one/two/three/four/at-limit"
DEPTH_HIDDEN = "depth/beyond/" + "level/" * 14 + "hidden"
IGNORED = (".hidden", ".cache", "tools/.idea", "cache", "target", "node_modules", "build", "DerivedData")
MARKER = ".discovery-fixture.json"


def snapshot(root):
    """Fingerprint every entry including Git internals without following a link."""
    result = {}

    def visit(path):
        info = path.lstat()
        content = None
        if stat.S_ISLNK(info.st_mode):
            content = os.readlink(path)
        elif stat.S_ISREG(info.st_mode):
            content = digest(path.read_bytes())
        elif stat.S_ISDIR(info.st_mode):
            for child in path.iterdir():
                visit(child)
        if path != root:
            result[path.relative_to(root)] = (info.st_ino, info.st_mode, info.st_mtime_ns, content)

    visit(root)
    return result


def checkout(tree):
    tree.mkdir(parents=True)
    git(tree, "init", "-q", "-b", "main", "--object-format=sha1")
    commit(tree, "guide.md", f"Map the {tree.parent.name} route", 1)


def entry(tree):
    row = expected_log(tree)
    row["head"] = row["commits"][0]["sha"]
    row["path"] = git(tree, "rev-parse", "--show-toplevel").decode().rstrip("\n")
    row["git_dir"] = git(tree, "rev-parse", "--absolute-git-dir").decode().rstrip("\n")
    row["common_dir"] = git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().rstrip("\n")
    row["main"] = row["git_dir"] == row["common_dir"]
    return row


def decoys(root):
    workshop = root / "workshop"
    primary = root / WORKSHOP[0]
    # A mistaken descent must find a real repository, not just an empty folder.
    checkout(primary / "nested")
    for name in IGNORED:
        checkout(workshop / name / "child")
    bare = workshop / "archive.git"
    bare.mkdir()
    git(bare, "init", "-q", "--bare", "-b", "main", "--object-format=sha1")
    checkout(bare / "child")

    outside = root / "outside"
    checkout(outside)
    (workshop / "alias").symlink_to(outside, target_is_directory=True)
    (workshop / "cycle").mkdir()
    (workshop / "cycle/back").symlink_to("..", target_is_directory=True)

    # Both a checkout root and its administrative pointer can be redirected.
    # Every destination is owned by this fixture, including the outside tree.
    for name in ("symlink-admin", "broken-file", "broken-dir", "submodule", "external-pointer"):
        (workshop / name).mkdir()
    (workshop / "symlink-admin/.git").symlink_to(outside / ".git", target_is_directory=True)
    (workshop / "external-pointer/.git").write_text(f"gitdir: {outside}/.git\n")
    (workshop / "broken-file/.git").write_text("invalid pointer\n")
    checkout(workshop / "broken-dir/.git/child")
    module = primary / ".git/modules/footpath"
    module.mkdir(parents=True)
    git(module, "init", "-q", "--bare", "-b", "main", "--object-format=sha1")
    (workshop / "submodule/.git").write_text("gitdir: ../East Bay/atlas/.git/modules/footpath\n")

    # Keep deliberate limit violations out of the standard workshop walk.
    checkout(root / DEPTH_LIMIT)
    checkout(root / DEPTH_HIDDEN)
    large = root / "oversize/large-marker"
    large.mkdir(parents=True)
    (large / ".git").write_bytes(b"x" * 65537)


def identity(root):
    paths = (root, root / "workshop", root / "expected.json")
    return [[path.lstat().st_dev, path.lstat().st_ino] for path in paths]


def create(root: Path):
    expected = create_manager(root)
    assert tuple(expected) == TABS
    build_family(root / WORKSHOP[0], root / WORKSHOP[1], "feature/boardwalk", "east bay")
    build_family(root / WORKSHOP[2], root / WORKSHOP[3], "hotfix/lantern", "west harbor")
    decoys(root)
    for name in WORKSHOP:
        expected[name] = entry(root / name)
    # The manager creates its six-checkout manifest in an exclusively new root.
    updated = root / "extended.json"
    with updated.open("x", encoding="utf-8") as stream:
        json.dump(expected, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    updated.replace(root / "expected.json")
    with (root / MARKER).open("x") as stream:
        json.dump(identity(root), stream)
    return expected


def add_new(root: Path):
    # A rescan setup must never initialize an arbitrary existing user folder.
    root = external_path(root)
    tree = external_path(root / NEW_ARRIVAL)
    marker = root / MARKER
    if (marker.is_symlink() or not marker.is_file() or marker.stat().st_size > 4096
            or marker.stat().st_nlink != 1 or json.loads(marker.read_text()) != identity(root)):
        raise ValueError("Expected the original discovery fixture.")
    checkout(tree)
    return entry(tree)


if __name__ == "__main__":
    create(qa_output())
