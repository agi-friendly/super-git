"""Build a local ref browser demo with deliberately ambiguous short names."""

import argparse
from datetime import date
import json
from pathlib import Path

from dogfood import external_path, fixture_path, qa_path
import fixture
from fixture import git
from morning_fixture import incoming, upstream


TABS = ("atlas", "comet", "Atlas Review", "empty")
REMOTE = "refs/remotes/origin/main"


def day(month, number):
    # fixture.git advances the clock in six-hour steps from the start of 2025.
    return (date(2026, month, number) - date(2025, 1, 1)).days * 4


def add_file(tree, step, name, subject, path, text):
    file = tree / path
    file.parent.mkdir(exist_ok=True)
    file.write_text(text + "\n", encoding="utf-8")
    git(tree, "add", "--", path)
    # Leave both versions of the pre-existing draft intact.
    author = name + " <" + name.lower().replace(" ", ".") + "@example.invalid>"
    git(tree, "commit", "-q", "--only", "--author", author, "-m", subject, "--", path, step=step)
    return git(tree, "rev-parse", "HEAD").decode().strip()


def create(root):
    root = external_path(Path(root))
    fixture.create(root, folders=True)
    atlas = root / "atlas"
    git(atlas, "branch", "-m", "develop")
    base = add_file(atlas, day(6, 15), "Atlas Demo", "Plan the summer harbor walks",
                    "summer.md", "Meet at the harbor information desk.")
    git(atlas, "switch", "-q", "-c", "main")
    add_file(atlas, day(12, 25), "Atlas Demo", "Draft the local ferry timetable",
             "local-ferry.md", "Review weekend prices before publication.")

    # Two divergent additions and their merge are visible only on the
    # cached remote branch. The local main keeps its own independent tip.
    today = day(12, 26)
    git(atlas, "switch", "-q", "--detach", base)
    route = add_file(atlas, today - 2, "Evan Cole", "MAP-214 Add the winter ferry route",
                     "winter.md", "Start at the west pier during the winter months.")
    git(atlas, "switch", "-q", "--detach", base)
    maps = add_file(atlas, today - 1, "Mira Park", "Compatibility with earlier harbor maps",
                    "shared/format.md", "Read the old ferry stop identifiers as well as the new ones.")
    merged = git(atlas, "merge-tree", "--write-tree", route, maps).decode().strip()
    tip = git(atlas, "commit-tree", merged, "-p", route, "-p", maps,
              "-m", "Merge the winter route and map updates", step=today).decode().strip()
    git(atlas, "update-ref", "--create-reflog", REMOTE, tip, step=today)
    git(atlas, "switch", "-q", "develop")
    git(atlas, "config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
    upstream(atlas, "main")
    git(atlas, "symbolic-ref", "refs/remotes/origin/HEAD", REMOTE)

    # Short labels collide by design. A selection must resolve the full
    # refname, and the annotated tag must peel to a branch-unreachable commit.
    release = incoming(atlas, base, 8, "Atlas Demo", "Prepare the release checklist",
                       "checklist.md", "Verify the departure times before publishing.\n")
    tagged = incoming(atlas, base, 9, "Mira Park", "Archive the printed winter guide",
                      "print.md", "Use the compact legend in the printed guide.\n")
    git(atlas, "update-ref", "refs/heads/release", release)
    git(atlas, "tag", "-a", "release", "-m", "Printed edition", tagged, step=today - 5)
    git(atlas, "tag", "v1.0", base + "^")
    git(atlas, "tag", "assets", base + ":guide.md")
    local = incoming(atlas, base, 7, "Atlas Demo", "Keep the local harbor labels",
                     "labels.md", "Use shorter labels for the dock map.\n")
    git(atlas, "update-ref", "refs/heads/origin/main", local)

    # An indiscriminate --all walk would include this additional commit.
    hidden = incoming(atlas, base, 10, "Atlas Demo", "Save unfinished layout notes",
                      "unfinished.md", "Try a narrower layout.\n")
    git(atlas, "update-ref", "refs/stash", hidden)

    expected = {name: fixture.expected_log(root / name) for name in fixture.TREES}
    (root / "expected.json").write_text(json.dumps(expected, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?")
    arg = parser.parse_args().root
    create(fixture_path(arg) if arg is not None else qa_path(None, "ref_fixture"))
