"""A selected merge, checkout HEAD, index and disk with four distinct versions."""

from dogfood import external_path
from fixture import git
from verify_commit import init_repo
from verify_cues import rev


GUIDE = "routes/guide.md"
OLD = "evening.txt"
NEW = "별빛 길.txt"
LINK = "shortcut"
TABS = ("atlas", "Atlas Review")


def create(root):
    external_path(root).mkdir()
    (root / ".home").mkdir()
    main, linked = (root / name for name in TABS)
    init_repo(main)
    git(main, "config", "core.precomposeunicode", "true")
    (main / "routes").mkdir()
    guide = main / GUIDE
    guide.write_text("South\n" + "Station\n" * 12 + "North\n")
    (main / OLD).write_text("Follow the stars.\n")
    (main / "removed.txt").write_text("This stop closed.\n")
    (main / "map.bin").write_bytes(b"\x00raster")
    (main / "large.txt").write_bytes(b"L" * (256 * 1024 + 1))
    (main / LINK).symlink_to("../local-only.txt")
    (root / "local-only.txt").write_text("Never resolve a committed link.\n")
    git(main, "add", "--all")
    git(main, "commit", "-qm", "Start the route")
    git(main, "mv", OLD, NEW)
    git(main, "rm", "-q", "removed.txt")
    git(main, "commit", "-qm", "Rename the guide and remove a stop", step=1)

    # Each parent contributes different lines. A generic first-parent
    # detail cannot stand in for the patch against the second parent.
    git(main, "switch", "-qc", "north")
    guide.write_text(guide.read_text().replace("North", "North pier"))
    git(main, "commit", "-qam", "Extend north", step=2)
    git(main, "switch", "-q", "main")
    guide.write_text(guide.read_text().replace("South", "South park"))
    git(main, "commit", "-qam", "Extend south", step=3)
    git(main, "merge", "-q", "--no-ff", "north", "-m", "Join both routes", step=4)
    merge = rev(main, "HEAD")
    parents = git(main, "show", "-s", "--format=%P", merge).decode().split()
    assert len(parents) == 2 and parents[1] == rev(main, "north")
    git(main, "worktree", "add", "-qb", "review", str(linked))
    (linked / GUIDE).write_text("Current checkout schedule\n")
    git(linked, "commit", "-qam", "Publish the timetable", step=5)
    for tree in (main, linked):
        (tree / GUIDE).write_text("Prepared for " + tree.name + "\n")
        git(tree, "add", "--", GUIDE)
        (tree / GUIDE).write_text("Local edits for " + tree.name + "\n")
    assert rev(linked, "HEAD^") == merge
    versions = {git(linked, "show", ref + ":" + GUIDE) for ref in (merge, "HEAD", "")}
    assert len(versions | {(linked / GUIDE).read_bytes()}) == 4
    return main, linked, merge, parents


def patch_lines(tree, revision, parent):
    # Ignore patch headers and hunk placement. The removed and added lines
    # must still come from the exact edge the user selected.
    diff = git(tree, "diff", "--no-ext-diff", "--no-textconv", "--no-color",
               parent, revision, "--", GUIDE).decode()
    lines = [line for line in diff.splitlines() if line.startswith(("+", "-")) and
             not line.startswith(("+++", "---"))]
    assert len(lines) == 2
    return lines
