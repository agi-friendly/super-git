"""Build disposable desktop histories and fingerprint their Git and working state."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess

from dogfood import external_path, fixture_path, qa_path


TREES = ("atlas", "Atlas Review", "Atlas Notes", "comet", "empty")


def git(tree, *args, step=0):
    # Ignore ambient repository selectors, identities, hooks and signing settings.
    home = tree.parent / ".home"
    date = f"{1735689600 + step * 21600} +0000"
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_TEMPLATE_DIR": "",
        "GIT_CEILING_DIRECTORIES": str(tree.parent),
        "GIT_OPTIONAL_LOCKS": "0",
        "GIT_AUTHOR_NAME": "Atlas Demo",
        "GIT_AUTHOR_EMAIL": "demo@example.invalid",
        "GIT_AUTHOR_DATE": date,
        "GIT_COMMITTER_NAME": "Atlas Demo",
        "GIT_COMMITTER_EMAIL": "demo@example.invalid",
        "GIT_COMMITTER_DATE": date,
    }
    # Background repacking can change snapshots and create unsupported indexes during setup.
    return subprocess.check_output(["git", "-c", "maintenance.auto=false", "-c", "gc.auto=0", *args], cwd=tree, env=env)


def commit(tree, file, subject, step):
    with (tree / file).open("a", encoding="utf-8", newline="\n") as stream:
        stream.write(subject + "\n")
    git(tree, "add", "--", file)
    git(tree, "commit", "-q", "-m", subject, step=step)


def build_atlas(root):
    atlas = root / "atlas"
    commit(atlas, "guide.md", "Start the city guide", 0)
    git(atlas, "branch", "places")
    for step, subject in enumerate([
        "Sketch the neighborhood index",
        "Mark accessible routes",
        "Group walks by distance",
        "Show transit connections",
        "Link the station map",
        "Add a printable itinerary",
        "Pin the nearest crossing",
        "Sort walks by starting point",
        "Keep the map scale on small screens",
    ], 1):
        commit(atlas, "guide.md", subject, step)

    # Keep both lanes live across the first 100 rows of the topological walk.
    git(atlas, "switch", "-q", "places")
    step = 9
    for place in (
        "lighthouse", "harbor", "pier", "market", "bridge", "park",
        "gallery", "museum", "library", "station", "café", "observatory",
    ):
        for subject in (
            f"Map the {place} entrance",
            f"Link the nearest bus stop to the {place}",
            f"Check the {place} opening hours",
            f"Add a walking route to the {place}",
            f"Translate the {place} description",
            f"Label bicycle parking near the {place}",
            f"Update the {place} photo credit",
            f"Review step-free access to the {place}",
            f"Publish the {place} visitor guide",
        ):
            step += 1
            commit(atlas, "places.md", subject, step)
    git(atlas, "switch", "-q", "main")
    git(atlas, "merge", "-q", "--no-ff", "places", "-m",
        "Merge visitor guides into the city atlas", step=step + 1)
    for name, branch, subject in (
        ("Atlas Review", "review", "Check the evening routes"),
        ("Atlas Notes", "notes", "Add field notes from the waterfront"),
    ):
        git(atlas, "worktree", "add", "-q", "-b", branch, str(root / name))
        commit(root / name, "guide.md", subject, step + 2)


def expected_log(tree):
    branch = git(tree, "symbolic-ref", "--short", "HEAD").decode().strip()
    commits = []
    if tree.name != "empty":
        log = git(tree, "log", "--topo-order", "--format=%H%x09%P%x09%s", "HEAD")
        for line in log.decode().splitlines():
            sha, parents, subject = line.split("\t", 2)
            commits.append({"sha": sha, "parents": parents.split(), "subject": subject})
    return {"branch": branch, "commits": commits}


def create(root, folders=False, work=False):
    root = external_path(root)
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    if any(root.iterdir()):
        raise SystemExit("Choose a new or empty fixture directory.")
    (root / ".home").mkdir()
    extra = ("beacon",) if work else ()
    for tree in ("atlas", "comet", "empty") + extra:
        (root / tree).mkdir()
        git(root / tree, "init", "-q", "-b", "main", "--object-format=sha1")
        git(root / tree, "config", "user.name", "Atlas Demo")
        git(root / tree, "config", "user.email", "demo@example.invalid")
    if work:
        commit(root / "beacon", "guide.md", "Publish the lighthouse timetable", 112)
    build_atlas(root)
    for step, subject in enumerate([
        "Start the sky calendar",
        "Track the next meteor shower",
        "List dark sky locations",
        "Add stargazing dates for February",
    ]):
        commit(root / "comet", "sky.md", subject, 116 + step)

    (root / "Atlas Review" / "subfolder").mkdir()
    expected = {}
    for name in TREES + extra:
        tree = root / name
        expected[name] = expected_log(tree)
        # The staged and working copies differ even in the unborn repository.
        (tree / "draft.txt").write_bytes(b"Evening walk: start at the station.\n")
        git(tree, "add", "draft.txt")
        (tree / "draft.txt").write_bytes(b"Evening walk: start at the station.\nCheck the last bus before publishing.\n")
        (tree / "local.txt").write_bytes(b"untracked\n")
        if name != "empty":
            # Show why selecting a path cannot imply which version to stage.
            tracked = "sky.md" if name == "comet" else "guide.md"
            with (tree / tracked).open("ab") as file:
                file.write(b"Check the weekend schedule.\n")
            (tree / "route notes.md").write_bytes(b"# Evening route\n\nFollow the lights along the harbor.\n")
            git(tree, "add", "route notes.md")
            if folders:
                (tree / "routes/coast").mkdir(parents=True)
                (tree / "routes/coast/harbor.md").write_text("Start at the harbor entrance.\n")
                (tree / "routes/coast/pier.md").write_text("Follow the boardwalk to the pier.\n")
                (tree / "routes/park.md").write_text("Stop at the park for lunch.\n")
    (root / "expected.json").write_text(json.dumps(expected, indent=2) + "\n")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def snapshot(tree):
    # Each linked worktree has its own HEAD and index in the common Git directory.
    git_dir = Path(os.fsdecode(git(tree, "rev-parse", "--absolute-git-dir").rstrip(b"\n")))
    return {
        "head": (git_dir / "HEAD").read_text().strip(),
        "refs": git(tree, "for-each-ref", "--format=%(refname) %(objectname) %(symref)").decode(),
        "index": digest((git_dir / "index").read_bytes()),
        "staged": digest(git(tree, "ls-files", "--stage", "-z")),
        "files": {
            str(path.relative_to(tree)): digest(path.read_bytes())
            for path in tree.rglob("*")
            if ".git" not in path.relative_to(tree).parts and path.is_file()
        },
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["create", "snapshot"])
    parser.add_argument("root", nargs="?")
    parser.add_argument("--folders", action="store_true")
    parser.add_argument("--work", action="store_true")
    args = parser.parse_args()
    if args.root is None and args.action == "snapshot":
        parser.error("Supply the existing fixture directory.")
    root = fixture_path(args.root) if args.root is not None else qa_path(None, "fixture")
    if args.action == "create":
        create(root, args.folders, args.work)
    else:
        if not (root / "expected.json").is_file():
            parser.error("Expected a directory created by this fixture.")
        names = TREES + (("beacon",) if (root / "beacon").is_dir() else ())
        print(json.dumps({name: snapshot(root / name) for name in names}, sort_keys=True))
