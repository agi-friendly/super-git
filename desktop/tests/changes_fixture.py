"""Shared staged and working versions for the Changes bridge and native view."""

import json
import os

from discovery_fixture import snapshot as fingerprint
from dogfood import external_path
from fixture import expected_log, git
from verify_commit import init_repo


TABS = ("Map", "Map Review")
MIXED = "routes/산책 길.md"
OTHER = "unselected.md"
ORIGINAL = "old path.md"
RENAMED = "new path.md"
DELETED = "removed.md"
UNTRACKED = "draft note.md"
BINARY = "map.bin"
LARGE = "large.txt"


def version(first, last):
    # Leave more than two context windows between the independent edits.
    middle = "".join(f"Stop {i}\n" for i in range(1, 13))
    return f"{first}\n{middle}{last}\n".encode()


def create(root, mixed_only=False):
    external_path(root).mkdir(mode=0o700, parents=True, exist_ok=False)
    (root / ".home").mkdir()
    target, sibling = (root / name for name in TABS)
    init_repo(target)
    (target / MIXED).parent.mkdir()
    (target / MIXED).write_bytes(version("A0", "B0"))
    (target / OTHER).write_bytes(b"Unrelated base\n")
    if not mixed_only:
        (target / ORIGINAL).write_bytes(b"Keep this route when renaming it.\n")
        (target / DELETED).write_bytes(b"Closed entrance\n")
        (target / BINARY).write_bytes(b"\x00map0")
        (target / LARGE).write_bytes(b"Original map\n")
    git(target, "add", "-A")
    git(target, "commit", "-qm", "Map the walking route")
    # Same family, HEAD and path. Only the precise pinned checkout has A1.
    git(target, "worktree", "add", "-q", "-b", "review", str(sibling))
    (sibling / MIXED).write_bytes(version("Sibling", "B0"))
    (target / MIXED).write_bytes(version("A1", "B0"))
    # Make all equal-size revisions distinguishable on coarse timestamp filesystems.
    os.utime(target / MIXED, (1700000000, 1700000000))
    (target / OTHER).write_bytes(b"Unrelated staged\n")
    git(target, "add", "--", MIXED, OTHER)
    (target / MIXED).write_bytes(version("A2", "B1"))
    (target / OTHER).write_bytes(b"Unrelated working copy\n")
    if not mixed_only:
        git(target, "mv", "--", ORIGINAL, RENAMED)
        (target / DELETED).unlink()
        (target / UNTRACKED).write_bytes(b"Meet beside the ferry.\n")
        (target / BINARY).write_bytes(b"\x00map version 1")
        (target / LARGE).write_bytes(b"Long route description\n" * 50000)
    expected = {tree.name: expected_log(tree) for tree in (target, sibling)}
    (root / "expected.json").write_text(json.dumps(expected, indent=2) + "\n")
    return target, sibling


def snapshot(root):
    # Include the shared object store, both private indexes, refs and the linked gitfile.
    return {name: {str(path): entry for path, entry in fingerprint(root / name).items()}
            for name in TABS}
