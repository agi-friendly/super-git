"""Verify the packaged discovery boundary without using broad catalog registration."""

import json
from pathlib import Path

from discovery_fixture import WORKSHOP, checkout, create, snapshot
from dogfood import qa_output
from fixture import git
from verify_commit import invoke


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = output / "repos"
    expected = create(root)
    home = root / ".home"
    workshop = root / "workshop"
    east, review, west, night = (root / name for name in WORKSHOP)
    results = {}

    def read(binary, request):
        # Synthetic moves and ref edits are setup. Check even a refused read
        # against all files, symlinks, administrative directories and indexes.
        before = snapshot(root)
        reply = invoke(home, binary, request)
        assert snapshot(root) == before, (binary, request["path"])
        return reply

    def discover(case, path, scope=workshop, *, refused=False):
        # Always send the scope key, including malformed values. Dropping it
        # would turn an invalid scan into an ordinary family-wide registration.
        request = {"path": str(path), "discovery_root": str(scope) if isinstance(scope, Path) else scope}
        reply = read("desktop-catalog", request)
        assert "offline-origin" not in json.dumps(reply)
        if refused:
            assert not reply["ok"] and not reply.get("data"), case
            results[case] = "refused"
            return
        assert reply["ok"], (case, reply)
        data = reply["data"]
        assert data["selected"] == str(path), case
        assert len(data["entries"]) == 1, case
        row = data["entries"][0]
        assert row["available"] and row["path"] == str(path), case
        assert row["instance"] and row["family"] and row["git_dir"], case
        results[case] = "selected only"
        return row

    # Compare against both Git's actual spelling and the local identity
    # used to reopen a log. The ordinary reader is only an identity oracle.
    rows = []
    for name in WORKSHOP:
        source = expected[name]
        row = discover(name, source["path"])
        page = read("desktop-reader", {"path": source["path"], "metadata_only": True})["data"]
        assert page["head"] == source["head"]
        for key in ("path", "branch", "git_dir", "main"):
            assert row[key] == source[key], (name, key)
        for key in ("family", "instance", "git_dir", "name"):
            assert row[key] == page[key], (name, key)
        assert discover("repeat " + name, source["path"]) == row
        rows.append(row)
    for key in ("family", "instance"):
        assert rows[0][key] == rows[1][key] != rows[2][key] == rows[3][key]
    assert discover("primary as root", east, east) == rows[0]
    assert discover("Korean linked checkout", night, west.parent) == rows[3]

    # Deliberately unusable local origin. Reading the current label must
    # require neither a working remote nor a refresh of tracking refs.
    git(east, "config", "remote.origin.url", str(root / "offline-origin"))
    git(east, "config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
    assert discover("offline primary", east) == rows[0]
    git(review, "branch", "-m", "feature/coastal-route")
    assert discover("renamed branch", review) == dict(rows[1], branch="feature/coastal-route")

    for name in ("alias", "archive.git", "archive.git/child", "broken-file", "broken-dir",
                 "broken-dir/.git/child", "external-pointer", "submodule", "symlink-admin"):
        discover(name, workshop / name, refused=True)
    discover("oversized marker", root / "oversize/large-marker", root / "oversize", refused=True)
    discover("nested repository", east / "nested", refused=True)
    discover("checkout ancestor", east / "nested", east, refused=True)
    discover("Git administrative folder", east / ".git", refused=True)
    child = east / "ordinary folder"
    child.mkdir()
    discover("parent fallback", child, refused=True)
    discover("ordinary directory", east.parent, refused=True)
    discover("missing", workshop / "missing", refused=True)
    discover("outside", root / "outside", refused=True)
    discover("parent traversal", workshop / ".." / "outside", refused=True)
    discover("traversal back into scope", workshop / ".." / WORKSHOP[0], refused=True)
    discover("repeated separator", f"{workshop}//East Bay/atlas", refused=True)
    discover("dot component", f"{workshop}/./East Bay/atlas", refused=True)
    discover("symlink cycle", workshop / "cycle/back/East Bay/atlas", refused=True)
    for label, scope in (("null", None), ("empty", ""), ("relative", "workshop"),
                         ("wrong type", []), ("filesystem", "/"), ("sibling", west.parent),
                         ("parent component", workshop / ".." / "workshop")):
        discover(label + " root", east, scope, refused=True)

    shortcut = workshop / "shortcut"
    shortcut.symlink_to(east.parent, target_is_directory=True)
    discover("symlink ancestor", shortcut / east.name, refused=True)
    discover("symlink root", shortcut / east.name, shortcut, refused=True)
    linked_marker = workshop / "linked marker"
    linked_marker.mkdir()
    (linked_marker / ".git").symlink_to(review / ".git")
    discover("symlink gitfile", linked_marker, refused=True)
    neighbor = root / "workshop-next"
    checkout(neighbor)
    discover("same prefix outside scope", neighbor, refused=True)

    # Git knows about both crossings. The selected in-scope primary must
    # not disclose a sibling outside the walk, or trust an external admin.
    external = root / "outside review"
    git(east, "worktree", "add", "-q", "-b", "review/outside", str(external))
    assert discover("outside sibling omitted", east) == rows[0]
    discover("outside sibling requested", external, refused=True)
    imported = workshop / "inside review"
    git(root / "outside", "worktree", "add", "-q", "-b", "review/inside", str(imported))
    discover("outside common directory", imported, refused=True)
    discover("inside wider explicit root", imported, root)

    # Holding on to the old admin directory prevents inode reuse. Even an
    # identical commit at the exact same path must yield a new instance.
    twin = workshop / "reused"
    checkout(twin)
    previous = discover("before replacement", twin)
    head = git(twin, "rev-parse", "HEAD")
    twin.rename(root / "retired")
    checkout(twin)
    assert git(twin, "rev-parse", "HEAD") == head
    current = discover("after replacement", twin)
    assert previous["instance"] != current["instance"]
    assert previous["member_id"] != current["member_id"]
    assert dict(previous, instance=current["instance"], member_id=current["member_id"]) == current

    # The selected main stays readable when the sibling's pointer breaks.
    admin = Path(rows[1]["git_dir"])
    (admin / "gitdir").write_text(str(root / "outside/.git") + "\n")
    discover("redirected reverse pointer", review, refused=True)
    assert discover("unrelated pointer ignored", east) == rows[0]
    git(twin, "config", "core.worktree", str(root / "outside"))
    discover("worktree redirect", twin, refused=True)

    (output / "results.json").write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n")
    print(f"Verified {len(results)} scoped catalog cases. Every read preserved its fixture.")


if __name__ == "__main__":
    run(qa_output())
