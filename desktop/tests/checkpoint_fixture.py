"""Advance one synthetic tracking branch between local review checkpoints."""

import argparse
import json
import os
from pathlib import Path
import subprocess

import ref_fixture
from cue_fixture import add_incoming
from fixture import git
from morning_fixture import incoming
from ref_fixture import REMOTE, TABS


MARKER = ".checkpoint-fixture.json"


def identity(root):
    paths = (root, root / "expected.json", root / "atlas", root / "atlas/.git")
    return [[p.stat().st_dev, p.stat().st_ino] for p in paths]


def create(root):
    root = Path(root).resolve()
    ref_fixture.create(root)
    (root / MARKER).write_text(json.dumps(identity(root)))


def source(root):
    # A later invocation may only update the disposable family created here.
    root = Path(root).resolve()
    marker = root / MARKER
    if not marker.is_file() or marker.is_symlink() or json.loads(marker.read_text()) != identity(root):
        raise ValueError("Expected a completed checkpoint fixture")
    tree = root / "atlas"
    if (tree / ".git/commondir").exists() or any(p.is_symlink() for p in tree.rglob("*")):
        raise ValueError("Unexpected link inside the fixture")
    ref = git(tree, "for-each-ref", "--format=%(refname) %(objectname) %(symref)", REMOTE)
    name, oid, alias = ref.decode().rstrip("\n").split(" ", 2)
    if name != REMOTE or alias:
        raise ValueError("Expected the synthetic tracking branch")
    return tree, oid, int(git(tree, "rev-list", "--count", oid)) + 1


def publish(tree, old, tip):
    git(tree, "update-ref", "--no-deref", REMOTE, tip, old, step=ref_fixture.day(12, 26) + 1)
    return git(tree, "rev-list", "--topo-order", old + ".." + tip, "--").decode().splitlines()


def advance(root):
    tree, old, number = source(root)
    # The backdated subject also occurs before the checkpoint. Neither the
    # date nor a repeated ticket should hide any of these distinct objects.
    base = add_incoming(tree, old, 7, "Mira Park", "Compatibility with earlier harbor maps",
                        f"maps/legend-{number}.md", "Preserve the old legend on printed routes.\n")
    subject = "MAP-214 Check the winter departures"
    first = add_incoming(tree, base, 8, "Mira Park", subject, f"guides/ferry-{number}.md",
                         "Confirm the last sailing from the west pier.\n")
    second = add_incoming(tree, base, 8, "Mira Park", subject, f"shared/departures-{number}.md",
                          "Keep the departure times consistent across all guides.\n")
    merged = git(tree, "merge-tree", "--write-tree", first, second).decode().strip()

    # Only the merge is newer by clock time than the old tip. Its first-parent
    # comparison exposes the shared file without changing the checkout.
    home = str(tree.parent / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "",
        "GIT_CEILING_DIRECTORIES": str(tree.parent),
    }
    for role in ("AUTHOR", "COMMITTER"):
        env[f"GIT_{role}_NAME"] = "Mira Park"
        env[f"GIT_{role}_EMAIL"] = "mira.park@example.invalid"
        env[f"GIT_{role}_DATE"] = "2026-12-26T01:00:00Z"
    tip = subprocess.check_output(
        ["git", "commit-tree", merged, "-p", first, "-p", second,
         "-m", "Merge the winter departure checks"],
        cwd=tree, env=env,
    ).decode().strip()
    return publish(tree, old, tip)


def advance_many(root, count=105):
    """Produce a linear range that crosses the first page of the new list."""
    if count < 0:
        raise ValueError("Expected a non-negative commit count")
    tree, old, number = source(root)
    tip = old
    for index in range(number, number + count):
        tip = incoming(tree, tip, 9, "Evan Cole", f"Record harbor notice {index}",
                       f"notice-{index}.md", f"Stop {index} uses the winter schedule.\n")
    return publish(tree, old, tip) if count else []


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--advance", action="store_true")
    mode.add_argument("--many", type=int)
    args = parser.parse_args()
    if args.advance:
        print(json.dumps(advance(args.root)))
    elif args.many is not None:
        print(json.dumps(advance_many(args.root, args.many)))
    else:
        create(args.root)
