"""Build a catalog whose first 100 checkout markers have no new worktrees."""

import json
from pathlib import Path

from discovery_fixture import checkout, entry
from dogfood import external_path, qa_output
from fixture import git


# Keep the three groups in literal walk order. Symlink markers would be
# skipped by the walker before they reached the checkout verification limit.
CATALOG = "catalog"
REGISTERED = tuple(f"{CATALOG}/01-registered/route-{i:02}" for i in range(1, 41))
SKIPPED = tuple(f"{CATALOG}/02-skipped/archive-{i:02}" for i in range(1, 61))
NEW = tuple(f"{CATALOG}/03-new/Harbor Guide {i:02}" for i in range(1, 9))


def create(root: Path):
    root = external_path(root)
    root.mkdir(mode=0o700, parents=True, exist_ok=False)
    (root / ".home").mkdir()
    for name in REGISTERED:
        checkout(root / name)
    for name in SKIPPED:
        folder = root / name
        folder.mkdir(parents=True)
        (folder / ".git").write_text("Incomplete Git marker\n")
    for name in NEW:
        checkout(root / name)

    # Neither a pause nor a registration may stage the working version,
    # change the pinned draft or silently add a candidate as an open tab.
    first = root / REGISTERED[0]
    (first / "draft.txt").write_text("Mark the ferry terminal.\n")
    git(first, "add", "--", "draft.txt")
    (first / "draft.txt").write_text("Mark the ferry terminal.\nConfirm the last departure.\n")
    (first / "local.txt").write_text("Untracked route notes.\n")

    expected = {name: entry(root / name) for name in REGISTERED + NEW}
    with (root / "expected.json").open("x") as stream:
        json.dump(expected, stream, indent=2)
        stream.write("\n")
    return expected


if __name__ == "__main__":
    create(qa_output())
