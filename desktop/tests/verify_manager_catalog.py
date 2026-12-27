"""Check the packaged registration helper against independent local Git families."""

import json

from dogfood import qa_output
from fixture import commit, git
from manager_fixture import TABS, build_family, create
from verify_commit import init_repo, invoke
from verify_locate import snapshot


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = output / "repos"
    expected = create(root)
    home = root / ".home"
    checks = {}

    def catalog(case, folder, *, selected=None, refused=False):
        # Replacements, moves and renames below are fixture preparation only.
        # Bound each helper invocation separately, including failed requests.
        before = snapshot(root)
        reply = invoke(home, "desktop-catalog", {"path": str(folder)})
        assert snapshot(root) == before, f"Catalog modified the fixture during {case}"
        if refused:
            assert not reply["ok"], case
            checks[case] = "refused"
            return
        assert reply["ok"], (case, reply)
        data = reply["data"]
        assert data["selected"] == str(selected or folder), case
        entries = data["entries"]
        assert len(entries) == len({row["path"] for row in entries}), case
        assert any(row["path"] == data["selected"] and row["available"] for row in entries), case
        checks[case] = {"entries": len(entries), "available": sum(row["available"] for row in entries)}
        return entries

    # Git supplies the paths, symbolic branches and per-worktree admin
    # directories. Registration from either end must describe the same pair.
    pairs = []
    for parent, child in zip(TABS[::2], TABS[1::2]):
        entries = catalog(parent, root / parent)
        assert catalog(child, root / child) == entries
        main, linked = entries
        assert main["main"] and not linked["main"]
        assert main["family"] == linked["family"] and main["family"]
        assert main["instance"] == linked["instance"] and main["instance"]
        assert main["git_dir"] != linked["git_dir"]
        for name, row in ((parent, main), (child, linked)):
            assert row["available"]
            for field in ("path", "git_dir", "branch", "main"):
                assert row[field] == expected[name][field], (name, field)
            assert row["name"] == (root / parent).name
        pairs.append(entries)

    assert len({pair[0]["family"] for pair in pairs}) == 3
    assert len({pair[0]["instance"] for pair in pairs}) == 3
    assert pairs[0][0]["name"] == pairs[1][0]["name"] == "atlas"
    north, review = root / TABS[0], root / TABS[1]
    alias = root / "Review shortcut"
    alias.symlink_to(review, target_is_directory=True)
    assert catalog("alias", alias, selected=review) == pairs[0]
    subfolder = review / "notes and routes"
    subfolder.mkdir()
    assert catalog("subfolder", subfolder, selected=review) == pairs[0]
    catalog("parent directory", north.parent, refused=True)
    catalog("administrative directory", north / ".git", refused=True)

    # A rename updates the branch label, never the physical identity.
    git(review, "branch", "-m", "feature/updated-route")
    main, linked = catalog("renamed branch", north)
    assert main == pairs[0][0]
    assert linked == dict(pairs[0][1], branch="feature/updated-route")

    # Identical histories in another location are a distinct family. A new
    # copy at the original path retains the family key but changes instance.
    copy = root / "copy"
    twin, twin_review = copy / "atlas", copy / "Atlas Review"
    build_family(twin, twin_review, "feature/coast", "north coast")
    tip = git(north, "rev-parse", "HEAD")
    assert git(twin, "rev-parse", "HEAD") == tip
    old = catalog("same SHA in another repository", twin)
    assert old[0]["family"] != main["family"] and old[0]["instance"] != main["instance"]
    copy.rename(root / "retired copy")
    build_family(twin, twin_review, "feature/coast", "north coast")
    assert git(twin, "rev-parse", "HEAD") == tip
    new = catalog("same SHA at a reused path", twin_review)
    assert len(new) == len(old) == 2
    for previous, current in zip(old, new):
        assert previous["instance"] != current["instance"]
        assert previous["member_id"] != current["member_id"]
        assert dict(previous, instance=current["instance"], member_id=current["member_id"]) == current

    # A stale linked entry must not be silently pruned or adopted when
    # another independent repository occupies its former folder.
    review.rename(root / "offline review")
    catalog("missing selection", review, refused=True)
    unavailable = catalog("missing child", north)
    assert unavailable[0] == main and len(unavailable) == 2
    missing = unavailable[1]
    assert not missing["available"] and not missing["main"] and not missing["git_dir"]
    for field in ("family", "instance", "path"):
        assert missing[field] == linked[field]
    init_repo(review)
    commit(review, "guide.md", "Start an independent route", 0)
    git(review, "branch", "-m", linked["branch"])
    assert catalog("unrelated replacement", north) == unavailable
    replacement, = catalog("explicit replacement selection", review)
    assert replacement["main"] and replacement["branch"] == linked["branch"]
    for field in ("family", "instance", "git_dir"):
        assert replacement[field] != linked[field]

    (output / "results.json").write_text(json.dumps(checks, indent=2) + "\n")
    print(f"Verified {len(checks)} catalog cases. All registration snapshots were unchanged.")


if __name__ == "__main__":
    run(qa_output())
