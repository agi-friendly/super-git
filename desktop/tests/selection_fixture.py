"""Build duplicate commit histories, linked changes and two private bare senders."""

import json
from pathlib import Path

from dogfood import external_path, qa_output
from fetch_fixture import clone, dirty
import fixture
from fixture import git
from morning_fixture import incoming, track_main, upstream


TABS = ("north/atlas", "south/atlas", "north/Atlas Review", "empty")
SUBJECT = "별빛 여행\t막차 시간 확인"
BODY = "확인할 정류장 두 곳을 표시합니다.\nCheck the last departure before publishing."
MESSAGE = SUBJECT + "\n\n" + BODY


def sender(tree, remote, review=None):
    # The cached tip is visible before approval. Keep the next arrival's
    # objects exclusively on the bare sender until an explicit fetch.
    coast = remote.stem
    cached = incoming(tree, "HEAD", 10, "Mira Park", f"Add the {coast} boardwalk",
                      "boardwalk.md", f"Follow the {coast} boardwalk.\n")
    track_main(tree, cached)
    git(tree, "config", "remote.origin.url", str(remote))
    refs = ["refs/remotes/origin/main"]
    if review:
        upstream(review, "review")
        git(tree, "update-ref", "--create-reflog", "refs/remotes/origin/review", "refs/heads/review")
        refs.append("refs/heads/review")

    # Import only the chosen histories, without references back to the
    # working copy, shared object files or transport-specific config.
    bundle = remote.with_suffix(".bundle")
    git(tree, "bundle", "create", str(bundle), *refs)
    remote.mkdir()
    git(remote, "init", "-q", "--bare", "-b", "main", "--object-format=sha1")
    git(remote, "bundle", "unbundle", str(bundle))
    tip = incoming(remote, cached, 14, "Evan Cole", f"Mark the {coast} pier shuttle stop",
                   "shuttle.md", f"The {coast} pier shuttle leaves at 20:00.\n")
    git(remote, "update-ref", "refs/heads/main", tip)
    if review:
        reviewed = git(review, "rev-parse", "HEAD").decode().strip()
        git(remote, "update-ref", "refs/heads/review", reviewed)


def create(root: Path):
    root = external_path(root)
    root.mkdir(mode=0o700, parents=True, exist_ok=False)
    (root / ".home").mkdir()
    (root / "remotes").mkdir()
    north, south, review, empty = (root / name for name in TABS)
    fixture.create(north.parent)

    # The first row exercises clipboard escaping, the second is a merge.
    # Commit only this new file so the original partial draft stays staged.
    guide = "야간 안내 카드.md"
    (north / guide).write_text("별빛 정원에서 막차 시간을 확인하세요.\n", encoding="utf-8")
    git(north, "add", "--", guide)
    git(north, "commit", "-q", "--only", "-m", MESSAGE, "--", guide, step=130)

    # Both main logs must have byte-identical commits in separate families,
    # even where the combined timeline crosses a page boundary.
    south.parent.mkdir()
    (south.parent / ".home").mkdir()
    clone(north, south, "main")
    dirty(south)
    empty.mkdir()
    git(empty, "init", "-q", "-b", "main", "--object-format=sha1")

    for tree in (north, south):
        sender(tree, root / "remotes" / (tree.parent.name + ".git"), review if tree == north else None)

    expected = {}
    for name in TABS:
        tree = root / name
        row = fixture.expected_log(tree)
        row["path"] = git(tree, "rev-parse", "--show-toplevel").decode().rstrip("\n")
        row["git_dir"] = git(tree, "rev-parse", "--absolute-git-dir").decode().rstrip("\n")
        row["common_dir"] = git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().rstrip("\n")
        row["main"] = row["git_dir"] == row["common_dir"]
        row["head"] = row["commits"][0]["sha"] if row["commits"] else None
        if tree != empty:
            remote = Path(git(tree, "config", "remote.origin.url").decode().rstrip("\n"))
            row["upstream_tip"] = git(tree, "rev-parse", "@{upstream}").decode().strip()
            row["remote_tip"] = git(remote, "rev-parse", "refs/heads/" + row["branch"]).decode().strip()
        expected[name] = row

    with (root / "expected.json").open("x", encoding="utf-8") as stream:
        json.dump(expected, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    return expected


if __name__ == "__main__":
    create(qa_output())
