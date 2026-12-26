"""Build a mixed Repo Space using only local Git objects and tracking refs."""

import argparse
import json
import os
from pathlib import Path
import subprocess

from dogfood import external_path, fixture_path, qa_path
import fixture
from fixture import git


TABS = ("atlas", "comet", "beacon", "Atlas Review")


def dated_git(tree, hour, author, *args, data=None):
    # The tracking reflog clock must be independent of both commit dates and
    # the machine running the demo. Keep the same isolation as fixture.git.
    home = tree.parent / ".home"
    date = f"2026-12-24T{hour:02d}:00:00Z"
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CEILING_DIRECTORIES": str(tree.parent),
        "GIT_ALLOW_PROTOCOL": "",
        "GIT_AUTHOR_NAME": author,
        "GIT_AUTHOR_EMAIL": author.lower().replace(" ", ".") + "@example.invalid",
        "GIT_AUTHOR_DATE": date,
        "GIT_COMMITTER_NAME": author,
        "GIT_COMMITTER_EMAIL": author.lower().replace(" ", ".") + "@example.invalid",
        "GIT_COMMITTER_DATE": date,
    }
    return subprocess.check_output(["git", *args], cwd=tree, env=env, input=data).decode().strip()


def incoming(tree, parent, hour, author, subject, filename, text):
    # Make a tree with one new file without checking out the incoming branch
    # or borrowing the live index, which already holds a partial draft.
    blob = dated_git(tree, hour, author, "hash-object", "-w", "--stdin", data=text.encode())
    entries = git(tree, "ls-tree", "-z", parent)
    entries += f"100644 blob {blob}\t{filename}\0".encode()
    tree_id = dated_git(tree, hour, author, "mktree", "-z", data=entries)
    return dated_git(tree, hour, author, "commit-tree", tree_id, "-p", parent, "-m", subject)


def upstream(tree, branch):
    git(tree, "config", f"branch.{branch}.remote", "origin")
    git(tree, "config", f"branch.{branch}.merge", f"refs/heads/{branch}")


def track_main(tree, tip):
    # A refspec alone lets Git resolve the upstream. There is no remote URL.
    git(tree, "config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
    upstream(tree, "main")
    dated_git(tree, 14, "Atlas Demo", "update-ref", "--create-reflog",
              "-m", "Record cached tracking tip", "refs/remotes/origin/main", tip)


def create(root):
    root = external_path(Path(root))
    fixture.create(root, folders=True, work=True)
    atlas, comet, beacon, review = (root / name for name in TABS)

    # The divergence starts at the original merge. Commit a clean path alone
    # so staged and unstaged copies of the guide and draft stay distinct.
    base = git(atlas, "rev-parse", "HEAD").decode().strip()
    with (atlas / "places.md").open("a", encoding="utf-8") as file:
        file.write("The west pier closes at sunset.\n")
    dated_git(atlas, 9, "Atlas Demo", "commit", "-q", "--only", "-m",
              "Note the west pier closing time", "--", "places.md")

    # Equal author, timestamp and subject must still produce separate rows.
    shared = "Add a step-free route to the station"
    first = incoming(atlas, base, 10, "Evan Cole", "MAP-214 Mark accessible route entrances",
                     "entrances.md", "Use the north ramp for an accessible route to the pier.\n")
    second = incoming(atlas, first, 11, "Mira Park", "Update café accessibility notes",
                      "cafe.md", "The café has a level entrance beside the east terrace.\n")
    track_main(atlas, incoming(atlas, second, 12, "Mira Park", shared,
                               "station.md", "From the harbor, take the lift to platform 2.\n"))
    upstream(review, "review")  # The configured origin/review is deliberately absent.

    first = incoming(comet, "HEAD", 8, "Evan Cole", "SKY-91 Add accessibility details for evening tours",
                     "tours.md", "The observatory lift runs until 22:00 on viewing nights.\n")
    track_main(comet, incoming(comet, first, 12, "Mira Park", shared,
                               "station.md", "Follow the lit path from the observatory to the tram.\n"))

    track_main(beacon, "HEAD")
    git(beacon, "add", "-A")
    dated_git(beacon, 9, "Atlas Demo", "commit", "-q", "-m", "Collect evening walk notes")
    (beacon / "ferry.md").write_text("Last ferry to the lighthouse at 19:30.\n")
    git(beacon, "add", "ferry.md")
    dated_git(beacon, 13, "Atlas Demo", "commit", "-q", "-m", "List the last lighthouse ferry")

    # Preserve the ordinary log verifier's contract after the local commits.
    expected = {name: fixture.expected_log(root / name) for name in fixture.TREES + ("beacon",)}
    (root / "expected.json").write_text(json.dumps(expected, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", nargs="?")
    arg = parser.parse_args().root
    create(fixture_path(arg) if arg is not None else qa_path(None, "morning_fixture"))
