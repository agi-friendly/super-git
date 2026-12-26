"""Build isolated file-only remotes and clones for the desktop fetch checks."""

import argparse
import json
from pathlib import Path

from dogfood import external_path, fixture_path, qa_path
from fixture import expected_log, git
from morning_fixture import dated_git, incoming


TABS = ("atlas", "comet", "beacon", "Atlas Review")
MAIN = "refs/heads/main"


def seed(remote, title):
    remote.mkdir()
    git(remote, "init", "-q", "--bare", "-b", "main", "--object-format=sha1")
    blob = dated_git(remote, 6, "Atlas Demo", "hash-object", "-w", "--stdin",
                     data=(title + "\n").encode())
    tree = dated_git(remote, 6, "Atlas Demo", "mktree", data=f"100644 blob {blob}\tguide.md\n".encode())
    base = dated_git(remote, 6, "Atlas Demo", "commit-tree", tree, "-m", title)
    git(remote, "update-ref", MAIN, base)
    return base


def clone(remote, tree, branch):
    tree.mkdir()
    # Use the file transport even on a single disk so no object storage is shared.
    git(tree, "-c", "protocol.allow=never", "-c", "protocol.file.allow=always",
        "clone", "-q", "--no-local", "--no-hardlinks", "-b", branch, str(remote), ".")
    git(tree, "config", "user.name", "Atlas Demo")
    git(tree, "config", "user.email", "demo@example.invalid")


def dirty(tree):
    (tree / "draft.txt").write_bytes(b"Check the departure time.\n")
    git(tree, "add", "--", "draft.txt")
    (tree / "draft.txt").write_bytes(b"Check the departure time.\nAsk about the return trip.\n")
    with (tree / "guide.md").open("a", encoding="utf-8") as guide:
        guide.write("Confirm weekend opening hours.\n")
    (tree / "local.txt").write_bytes(b"Keep this local.\n")


def create(root):
    root = external_path(Path(root))
    root.mkdir(parents=True, exist_ok=True)
    if any(root.iterdir()):
        raise SystemExit("Choose a new or empty fixture directory.")
    (root / ".home").mkdir()
    remotes = root / "remotes"
    remotes.mkdir()
    atlas, comet, beacon = (remotes / f"{name}.git" for name in TABS[:3])
    base = seed(atlas, "Start the harbor guide")
    cached = incoming(atlas, base, 7, "Mira Park", "List the morning ferry stops",
                      "ferry.md", "The morning ferry calls at the north pier.\n")
    git(atlas, "update-ref", MAIN, cached)
    for ref in ("refs/heads/review", "refs/heads/unrelated", "refs/tags/preview"):
        git(atlas, "update-ref", ref, base)
    sky = seed(comet, "Start the observatory guide")
    light = seed(beacon, "Publish the lighthouse timetable")

    # Branch from the common ancestor so one incoming commit is already
    # cached before the two new arrivals. Never rewind a checked-out ref.
    local = root / "atlas"
    clone(atlas, local, "review")
    git(local, "switch", "-q", "-c", "main", base)
    git(local, "branch", "-q", "--set-upstream-to=origin/main", "main")
    git(local, "worktree", "add", "-q", str(root / "Atlas Review"), "review")
    (local / "fare.md").write_bytes(b"Weekend day passes cover the ferry.\n")
    git(local, "add", "fare.md")
    dated_git(local, 8, "Atlas Demo", "commit", "-q", "-m", "Note the weekend ferry fare")
    clone(comet, root / "comet", "main")
    clone(beacon, root / "beacon", "main")
    dirty(local)
    dirty(root / "comet")

    route = incoming(atlas, cached, 10, "Evan Cole", "MAP-214 Mark accessible route entrances",
                     "entrances.md", "A ramp connects the boardwalk to the north pier.\n")
    tip = incoming(atlas, route, 13, "Mira Park", "Add the café stop to the harbor route",
                   "cafe.md", "Stop at the café before boarding the ferry.\n")
    git(atlas, "update-ref", MAIN, tip)
    review = incoming(atlas, base, 11, "Mira Park", "Review the last evening departure",
                      "review.md", "The last boat leaves the island at 21:00.\n")
    git(atlas, "update-ref", "refs/heads/review", review)
    # A broad wildcard update or implicit tag following would leak these.
    other = incoming(atlas, base, 12, "Evan Cole", "Update the winter timetable",
                     "winter.md", "Only the west pier opens in winter.\n")
    git(atlas, "update-ref", "refs/heads/unrelated", other)
    git(atlas, "update-ref", "refs/tags/preview", tip)
    git(atlas, "update-ref", "refs/tags/arrival", tip)
    git(comet, "update-ref", MAIN, incoming(
        comet, sky, 9, "Evan Cole", "SKY-91 Add evening tour times",
        "tours.md", "Viewing starts at 20:30 beside the telescope.\n"))
    git(beacon, "update-ref", "-d", MAIN, light)

    expected = {name: expected_log(root / name) for name in TABS}
    (root / "expected.json").write_text(json.dumps(expected, indent=2) + "\n")


def fixture_remote(root, name):
    root = external_path(Path(root))
    remote = root / "remotes" / (name + ".git")
    if not (root / "expected.json").is_file() or remote.resolve() != remote or not remote.is_dir():
        raise ValueError("Expected a completed fetch fixture")
    return remote


def repair(root):
    """Restore the missing branch with one new commit on the original tip."""
    remote = fixture_remote(root, "beacon")
    base = json.loads((Path(root) / "expected.json").read_text())["beacon"]["commits"][0]["sha"]
    tip = incoming(remote, base, 14, "Mira Park", "Extend lighthouse visiting hours",
                   "hours.md", "The lighthouse now closes at 18:00.\n")
    git(remote, "update-ref", MAIN, tip, "0" * 40)
    return tip


def advance(root):
    """Publish another local-only Atlas change after the original comparison."""
    remote = fixture_remote(root, "atlas")
    parent = git(remote, "rev-parse", MAIN).decode().strip()
    number = int(git(remote, "rev-list", "--count", parent)) + 1
    tip = incoming(remote, parent, 15, "Evan Cole", "Update the harbor route notice",
                   f"notice-{number}.md", "Use the temporary pier during repairs.\n")
    git(remote, "update-ref", MAIN, tip, parent)
    return tip


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?")
    arg = parser.parse_args().root
    create(fixture_path(arg) if arg is not None else qa_path(None, "fetch_fixture"))
