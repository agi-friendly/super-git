"""Build three independent worktree families for Repo Manager checks."""

import json
from pathlib import Path

from dogfood import external_path, qa_output
from fixture import commit, expected_log, git


# The first two families share both folder names. Neither the short name
# nor a branch label can uniquely identify a tab or the pinned worktree.
TABS = ("north/atlas", "north/Atlas Review", "south/atlas", "south/Atlas Review", "별빛 정원", "야간 검토")


def build_family(main, linked, branch, place):
    main.mkdir(parents=True)
    git(main, "init", "-q", "-b", "main", "--object-format=sha1")
    git(main, "config", "user.name", "Atlas Demo")
    git(main, "config", "user.email", "demo@example.invalid")
    for step, subject in enumerate((
        f"Start the {place} guide",
        "Mark the accessible entrance",
        "Add a transit map",
        "List nearby picnic areas",
    )):
        commit(main, "guide.md", subject, step)
    git(main, "worktree", "add", "-q", "-b", branch, str(linked))
    commit(linked, "guide.md", f"Review the {place} evening walk", 4)


def create(root: Path):
    root = external_path(root)
    root.mkdir(mode=0o700, parents=True, exist_ok=False)
    (root / ".home").mkdir()
    build_family(root / TABS[0], root / TABS[1], "feature/coast", "north coast")
    build_family(root / TABS[2], root / TABS[3], "hotfix/tide", "south inlet")
    build_family(root / TABS[4], root / TABS[5], "review/night-sky", "starlight garden")

    expected = {}
    for name in TABS:
        tree = root / name
        if name == TABS[0] or name in TABS[1::2]:
            # Distinguish wrong-checkout edits from lost staged versions.
            staged = f"Plan the route for {name}.\n"
            (tree / "draft.txt").write_text(staged, encoding="utf-8")
            git(tree, "add", "--", "draft.txt")
            (tree / "draft.txt").write_text(staged + "Confirm the last bus.\n", encoding="utf-8")
            (tree / "local.txt").write_text("Untracked notes\n", encoding="utf-8")

        entry = expected_log(tree)
        entry["head"] = entry["commits"][0]["sha"]
        entry["path"] = git(tree, "rev-parse", "--show-toplevel").decode().rstrip("\n")
        entry["git_dir"] = git(tree, "rev-parse", "--absolute-git-dir").decode().rstrip("\n")
        entry["common_dir"] = git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().rstrip("\n")
        entry["main"] = entry["git_dir"] == entry["common_dir"]
        expected[name] = entry

    with (root / "expected.json").open("x", encoding="utf-8") as stream:
        json.dump(expected, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    return expected


if __name__ == "__main__":
    create(qa_output())
