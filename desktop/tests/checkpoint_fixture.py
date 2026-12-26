"""Advance one synthetic tracking branch between local review checkpoints."""

import argparse
import json
import os
from pathlib import Path
import stat
import subprocess

from dogfood import external_path, fixture_path, qa_path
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
    root = external_path(Path(root))
    ref_fixture.create(root)
    with (root / MARKER).open("x") as marker:
        json.dump(identity(root), marker)


def source(root):
    # A later invocation may only update the disposable family created here.
    root = external_path(Path(root))
    marker = root / MARKER
    tree = root / "atlas"
    admin = tree / ".git"
    # A gitfile or commondir pointer can redirect writes outside the
    # fixture even when the supplied root itself is a plain directory.
    if (marker.is_symlink() or not marker.is_file() or marker.stat().st_nlink != 1
            or marker.stat().st_size > 4096 or tree.is_symlink() or admin.is_symlink()
            or not admin.is_dir() or (admin / "commondir").exists() or (root / ".home").is_symlink()
            or (tree / ".idea").exists() or (root / "expected.json").is_symlink()
            or json.loads(marker.read_text()) != identity(root)):
        raise ValueError("Expected a completed checkpoint fixture with its original Git directory")
    for item in tree.rglob("*"):
        info = item.lstat()
        if not (stat.S_ISDIR(info.st_mode) or (stat.S_ISREG(info.st_mode) and info.st_nlink == 1)):
            raise ValueError("Unexpected link or special file inside the fixture")
    if (admin / "hooks").exists():
        raise ValueError("Unexpected Git hooks in the checkpoint fixture")
    keys = git(tree, "config", "--file", ".git/config", "--no-includes", "--name-only", "--list", "-z")
    allowed = {b"core.repositoryformatversion", b"core.filemode", b"core.bare",
               b"core.logallrefupdates", b"core.ignorecase", b"core.precomposeunicode",
               b"core.symlinks", b"user.name", b"user.email", b"remote.origin.fetch",
               b"remote.origin.url"}
    for key in keys.rstrip(b"\0").split(b"\0"):
        if key not in allowed and not (key.startswith(b"branch.") and key.endswith((b".remote", b".merge"))):
            raise ValueError("Unexpected Git settings in the checkpoint fixture")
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
    parser.add_argument("root", nargs="?")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--advance", action="store_true")
    mode.add_argument("--many", type=int)
    args = parser.parse_args()
    if args.root is None and (args.advance or args.many is not None):
        parser.error("Supply the existing checkpoint fixture directory.")
    root = fixture_path(args.root) if args.root is not None else qa_path(None, "checkpoint_fixture")
    try:
        if args.advance:
            print(json.dumps(advance(root)))
        elif args.many is not None:
            print(json.dumps(advance_many(root, args.many)))
        else:
            create(root)
    except (ValueError, OSError) as error:
        parser.error(str(error))
