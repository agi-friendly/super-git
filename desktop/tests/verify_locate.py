"""Resolve recorded commit endpoints against isolated, mutable Git fixtures."""

import json
from pathlib import Path
import sys

from fixture import commit, digest, git
from verify_commit import init_repo, invoke


TITLE = "Review the evening route"


def create(tree):
    init_repo(tree)
    commit(tree, "route.md", "Start the route", 1)
    return git(tree, "rev-parse", "HEAD").decode().strip()


def snapshot(root):
    # Include worktree pointers, raw indexes, refs, reflogs, objects and config.
    # A rewrite or path move below is test setup, never part of a helper call.
    files = {}
    for path in root.rglob("*"):
        stat = path.lstat()
        content = digest(path.read_bytes()) if path.is_file() else None
        files[path.relative_to(root)] = (stat.st_ino, stat.st_mode, stat.st_mtime_ns, content)
    return files


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    home = output / ".home"
    home.mkdir()
    root = output / "repos"
    root.mkdir()
    (root / ".home").mkdir()
    results = {}

    def read(binary, request):
        before = snapshot(root)
        reply = invoke(home, binary, request)
        assert snapshot(root) == before, f"{binary} modified the fixture"
        return reply

    def endpoint(tree, sha):
        reply = read("desktop-reader", {"path": str(tree), "metadata_only": True})
        assert reply["ok"]
        page = reply["data"]
        assert page["path"] == str(tree) and page["instance"]
        return {key: page[key] for key in ("path", "git_dir", "family", "instance")} | {"sha": sha}

    def check(case, request, expected):
        reply = read("desktop-locate", request)
        assert reply["ok"], case
        data = reply["data"]
        assert data["state"] == expected, (case, data["state"])
        if expected == "available":
            tree = Path(request["path"])
            assert data["head"] == git(tree, "rev-parse", "HEAD").decode().strip(), case
            assert data["branch"] == git(tree, "symbolic-ref", "--short", "HEAD").decode().strip(), case
            assert data["subject"] == git(tree, "show", "-s", "--format=%s", request["sha"]).decode().strip(), case
        results[case] = expected

    main, linked, twin = (root / name for name in ("city", "City Review", "other"))
    base = create(main)
    assert create(twin) == base
    git(main, "worktree", "add", "-q", "-b", "review", str(linked))
    commit(linked, "route.md", TITLE, 2)
    original = git(linked, "rev-parse", "HEAD").decode().strip()
    # Leave both versions and an untracked path behind during all initial reads.
    (main / "route.md").write_text("Indexed route\n")
    git(main, "add", "--", "route.md")
    (main / "route.md").write_text("Working route\n")
    (main / "notes.txt").write_text("Untracked\n")

    city = endpoint(main, base)
    review = endpoint(linked, original)
    independent = endpoint(twin, base)
    assert city["family"] == review["family"] != independent["family"]
    assert city["instance"] == review["instance"] != independent["instance"]
    assert city["git_dir"] != review["git_dir"]

    check("main tip", city, "available")
    check("linked tip", review, "available")
    check("linked ancestor", dict(review, sha=base), "available")
    check("same SHA in independent repository", independent, "available")
    check("linked commit outside main HEAD", dict(city, sha=original), "outside_history")
    check("linked commit absent in independent repository", dict(independent, sha=original), "missing_commit")
    check("same family but wrong checkout", dict(city, git_dir=review["git_dir"]), "identity_changed")
    check("other family", dict(city, family=independent["family"]), "identity_changed")
    check("other instance", dict(city, instance=independent["instance"]), "identity_changed")
    check("abbreviation", dict(city, sha=base[:12]), "invalid_id")
    check("option", dict(city, sha="--help"), "invalid_id")
    check("nonhex", dict(city, sha="z" * len(base)), "invalid_id")
    incomplete = city.copy()
    del incomplete["instance"]
    assert not read("desktop-locate", incomplete)["ok"]
    results["missing identity field"] = "error"

    # Same subject, author date, committer date and parent, different bytes.
    # Rewriting cannot authorize an inferred replacement for the original ID.
    (linked / "route.md").write_text("Use a different crossing\n")
    git(linked, "add", "--", "route.md")
    git(linked, "commit", "--amend", "-q", "-m", TITLE, step=2)
    replacement = git(linked, "rev-parse", "HEAD").decode().strip()
    assert replacement != original
    fields = ("show", "-s", "--format=%s %at %ct %P")
    assert git(linked, *fields, replacement) == git(linked, *fields, original)
    check("rewritten original still stored", review, "outside_history")
    current = dict(review, sha=replacement)
    check("rewritten tip", current, "available")

    # Isolate the one unreachable loose object. Do not expire reflogs or run GC.
    loose = main / ".git" / "objects" / original[:2] / original[2:]
    loose.rename(root / "retired-object")
    objects = git(main, "cat-file", "--batch-all-objects", "--batch-check=%(objectname)").decode().splitlines()
    assert original not in objects and replacement in objects
    check("original object no longer stored", review, "missing_commit")
    check("remaining tip after object loss", current, "available")

    linked.rename(root / "moved-review")
    check("linked folder moved away", current, "missing_checkout")

    # Preserve the old directory so its inode cannot be reused. Even the new
    # repository's full SHA and absolute paths match the old record.
    twin.rename(root / "retired-other")
    assert create(twin) == base
    fresh = endpoint(twin, base)
    assert fresh["instance"] != independent["instance"]
    assert dict(fresh, instance=independent["instance"]) == independent
    check("original identity at a reused path", independent, "identity_changed")
    check("newly recorded identity at that path", fresh, "available")

    (output / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    print(f"Verified {len(results)} endpoint cases. Reader and locator left every snapshot unchanged.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_locate.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
