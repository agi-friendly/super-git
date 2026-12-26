"""Build local histories for comparing author, issue and checkout-specific path cues."""

import argparse
import json
from pathlib import Path

from dogfood import external_path, fixture_path, qa_path
import fixture
from fixture import git
from morning_fixture import TABS, dated_git, track_main, upstream


def add_incoming(tree, parent, hour, author, subject, path, text):
    # Build each upstream tree directly. The draft in the live index must
    # survive, even when both branches add a file at the same path.
    folder, name = path.split("/")
    blob = dated_git(tree, hour, author, "hash-object", "-w", "--stdin", data=text.encode())
    prior = git(tree, "ls-tree", "-z", parent, "--", folder)
    files = git(tree, "ls-tree", "-z", f"{parent}:{folder}") if prior else b""
    files += f"100644 blob {blob}\t{name}\0".encode()
    subtree = dated_git(tree, hour, author, "mktree", "-z", data=files)
    entries = git(tree, "ls-tree", "-z", parent)
    if prior:
        entries = entries.replace(prior, b"")
    entries += f"040000 tree {subtree}\t{folder}\0".encode()
    tree_id = dated_git(tree, hour, author, "mktree", "-z", data=entries)
    return dated_git(tree, hour, author, "commit-tree", tree_id, "-p", parent, "-m", subject)


def add_local(tree, hour, author, subject, path, text):
    file = tree / path
    file.parent.mkdir(exist_ok=True)
    file.write_text(text, encoding="utf-8")
    git(tree, "add", "--", path)
    dated_git(tree, hour, author, "commit", "-q", "--only", "-m", subject, "--", path)


def create(root):
    root = external_path(Path(root))
    fixture.create(root, folders=True, work=True)
    atlas, comet, beacon, review = (root / name for name in TABS)

    # Identical paths, subjects, authors and timestamps in different families
    # must remain separate rows. Their patches identify different products.
    shared = (12, "Evan Cole", "Compatibility across map versions", "shared/format.md")
    first = add_incoming(atlas, "HEAD", 11, "Riley Quinn", "Test the fallback route",
                         "tests/routes.md", "Expect the east pier when the ferry ramp closes.\n")
    second = add_incoming(atlas, first, *shared, "Keep the original harbor coordinates in older maps.\n")
    track_main(atlas, add_incoming(atlas, second, 13, "Mira Park", "MAP-214 Add ferry route labels",
                                   "maps/labels.md", "Label the ferry to the island café.\n"))

    first = add_incoming(comet, "HEAD", 9, "Evan Cole", "SKY-91 Update the star chart",
                         "sky/stars.md", "Label the stars visible in early spring.\n")
    second = add_incoming(comet, first, 10, "Mira Park", "MAP-214 Adjust telescope setup times",
                          "sky/setup.md", "Allow fifteen minutes for the telescope to cool.\n")
    track_main(comet, add_incoming(comet, second, *shared, "Read the earlier star map projection.\n"))

    add_local(atlas, 6, "Riley Quinn", "Test the harbor crossing",
              "tests/routes.md", "Check the night ferry schedule.\n")
    for tree, text in ((atlas, "Keep the old pier identifiers."),
                       (comet, "Keep the old star names."),
                       (review, "Check the previous route format.")):
        add_local(tree, 7, "Evan Cole", "Compatibility with earlier guides",
                  "shared/format.md", text + "\n")
    add_local(atlas, 8, "Mira Park", "MAP-214 Sketch the ferry legend",
              "maps/legend.md", "Use a dotted line for ferry routes.\n")

    # Both extra tabs have a real upstream and no incoming commits.
    track_main(beacon, "HEAD")
    upstream(review, "review")
    dated_git(review, 14, "Atlas Demo", "update-ref", "--create-reflog",
              "-m", "Record cached tracking tip", "refs/remotes/origin/review", "HEAD")

    expected = {name: fixture.expected_log(root / name) for name in fixture.TREES + ("beacon",)}
    (root / "expected.json").write_text(json.dumps(expected, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?")
    arg = parser.parse_args().root
    create(fixture_path(arg) if arg is not None else qa_path(None, "cue_fixture"))
