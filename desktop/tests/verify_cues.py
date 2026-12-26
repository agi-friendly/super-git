"""Compare path cues with independent, local Git walks and first-parent diffs."""

import json
from pathlib import Path
import shutil
import sys

from cue_fixture import TABS, create
from fixture import git
from morning_fixture import dated_git
from verify_commit import BIN, init_repo, invoke
from verify_locate import snapshot


CUES = "desktop-cues"
IDENTITY = ("path", "git_dir", "family", "instance", "head")


def rev(tree, name):
    return git(tree, "rev-parse", "--verify", name).decode().strip()


def walk(tree, revision="HEAD"):
    return git(tree, "rev-list", "--topo-order", revision, "--").decode().splitlines()


def changed(tree, sha):
    parents = git(tree, "show", "-s", "--format=%P", sha).decode().split()
    if parents:
        # An old name must still match after a move. Compare the actual
        # endpoint trees without allowing similarity-based rename pairing.
        raw = git(tree, "diff", "--name-only", "-z", "--no-renames", "--no-ext-diff",
                  "--no-textconv", parents[0], sha, "--")
    else:
        raw = git(tree, "ls-tree", "--name-only", "-rz", sha)
    return [path.decode() for path in raw.split(b"\0") if path]


def add_tree(tree, folder, names):
    # Build raw paths directly. These names need not be representable on the
    # host filesystem, or distinct under its Unicode normalization rules.
    blob = dated_git(tree, 10, "Atlas Demo", "hash-object", "-w", "--stdin", data=b"note\n")
    entries = b"".join(f"100644 blob {blob}\t".encode() + name + b"\0" for name in names)
    child = dated_git(tree, 10, "Atlas Demo", "mktree", "-z", data=entries)
    parent = rev(tree, "HEAD")
    top = git(tree, "ls-tree", "-z", parent) + f"040000 tree {child}\t{folder}\0".encode()
    tree_id = dated_git(tree, 10, "Atlas Demo", "mktree", "-z", data=top)
    sha = dated_git(tree, 10, "Atlas Demo", "commit-tree", tree_id, "-p", parent,
                    "-m", "Add " + folder)
    git(tree, "update-ref", "HEAD", sha, parent)
    return sha


def edge_history(tree):
    init_repo(tree)
    (tree / "old").mkdir()
    (tree / "old/route.md").write_text("Keep this route\n")
    (tree / "old/removed.md").write_text("Out of date\n")
    git(tree, "add", "old")
    git(tree, "commit", "-qm", "Initial guide")
    (tree / "maps").mkdir()
    git(tree, "mv", "old/route.md", "maps/route.md")
    (tree / "old/removed.md").unlink()
    (tree / "maps-extra").mkdir()
    (tree / "maps-extra/route.md").write_text("Different directory\n")
    (tree / "maps/route.md.bak").write_text("Different extension\n")
    git(tree, "add", "-A")
    git(tree, "commit", "-qm", "Move and retire routes", step=1)
    move = rev(tree, "HEAD")

    special = add_tree(tree, "exact", [b"Case.md", b"case.md", "café".encode(),
                                       "cafe\u0301".encode(), b"0\tname", b"1\nlines"])
    bulk = add_tree(tree, "many", [f"stop-{i:04d}.md".encode() for i in range(600)])
    malformed = add_tree(tree, "encoding", [b"before", b"invalid-\xff"])
    too_long = add_tree(tree, "length", [b"x" * 4097])
    too_large = add_tree(tree, "volume", [str(i).encode() + b"y" * 1800 for i in range(600)])
    return move, special, bulk, [malformed, too_long, too_large]


class Checks:
    def __init__(self, root):
        self.root = root
        self.cases = {}

    def read(self, binary, payload):
        before = snapshot(self.root)
        result = invoke(self.root / ".home", binary, payload)
        assert snapshot(self.root) == before, f"{binary} changed the fixture"
        return result

    def checkout(self, tree, incoming=False):
        page = self.read("desktop-reader", {"path": str(tree), "metadata_only": True})["data"]
        assert page["path"] == str(tree) and page["head"] == rev(tree, "HEAD")
        data = {key: page[key] for key in IDENTITY}
        if incoming:
            data["upstream"] = git(tree, "rev-parse", "--symbolic-full-name", "@{upstream}").decode().strip()
            data["upstream_tip"] = rev(tree, "@{upstream}")
        return data

    def reject(self, label, request):
        reply = self.read(CUES, request)
        assert not reply["ok"] and reply["error"]["message"], label
        self.cases[label] = "refused"

    def verify(self, label, request, errors=()):
        reply = self.read(CUES, request)
        assert reply["ok"], label
        rows = reply["data"]["rows"]
        assert [row["sha"] for row in rows] == request["shas"], label
        prefixes = [p.removesuffix("/") for p in request["prefixes"]]
        for row in rows:
            if row["sha"] in errors:
                assert row["error"] and row["matches"] == [] and row["matched_count"] == 0, label
                continue
            files = changed(Path(request["path"]), row["sha"])
            matches = [f for f in files if any(f == p or f.startswith(p + "/") for p in prefixes)]
            assert row["error"] is None, label
            assert row["matched_count"] == len(matches), label
            assert row["matches"] == matches[:4], label
        self.cases[label] = {"rows": len(rows), "unknown": len(errors)}
        return rows


def check_local(qa, atlas, linked, other):
    here = qa.checkout(atlas)
    ids = walk(atlas)
    assert 101 < len(ids) <= 200
    request = dict(here, offset=0, shas=ids[:100][::-1],
                   prefixes=["maps", "tests", "shared", "places.md", "guide.md"])
    qa.verify("first page in reverse order", request)
    qa.verify("second page including root", dict(request, offset=100, shas=ids[100:]))
    merge = rev(atlas, "HEAD~3")
    assert merge == ids[3] and len(git(atlas, "show", "-s", "--format=%P", merge).split()) == 2
    assert changed(atlas, merge) == ["places.md"]
    qa.verify("merge first parent", dict(request, shas=[merge], prefixes=["guide.md", "places.md"]))
    peer = qa.checkout(linked)
    assert peer["family"] == here["family"] and peer["git_dir"] != here["git_dir"]
    qa.verify("linked checkout", dict(peer, offset=0, shas=[peer["head"]], prefixes=["shared"]))

    valid = dict(request, shas=[ids[99]])
    foreign = qa.checkout(other)
    for label, fields in (
        ("mixed membership", {"shas": [ids[0], ids[100]]}),
        ("row 101 on first page", {"shas": [ids[100]]}),
        ("row 100 on second page", {"offset": 100}),
        ("offset misaligned", {"offset": 1}),
        ("over 100 IDs", {"shas": ids[:101]}),
        ("empty IDs", {"shas": []}),
        ("duplicate ID", {"shas": [merge, merge]}),
        ("short ID", {"shas": [merge[:12]]}),
        ("uppercase ID", {"shas": [merge.upper()]}),
        ("foreign ID", {"shas": [rev(other, "HEAD")]}),
        ("wrong admin", {"git_dir": peer["git_dir"]}),
        ("wrong instance", {"instance": foreign["instance"]}),
        ("wrong family", {"family": foreign["family"]}),
    ):
        qa.reject(label, dict(valid, **fields))

    limit = "가" * 85 + "x"
    qa.verify("16 paths and 256 bytes", dict(valid, prefixes=[limit] + [f"p{i}" for i in range(15)]))
    for i, bad in enumerate([[], ["p"] * 17, [limit + "x"], [""], ["/absolute"], ["../file"],
                             ["a//b"], ["a/./b"], ["a//"], ["a\\b"], ["a\nb"], ["x:y"],
                             ["*.md"], ["maps/?"], ["[ab]"], ["{map}"], ["^a$"], ["a|b"]]):
        qa.reject(f"invalid paths {i}", dict(valid, prefixes=bad))


def check_incoming(qa, atlas, comet, beacon):
    prefixes = ["maps", "shared", "tests", "sky"]
    total = 0
    for tree in (atlas, comet):
        source = qa.checkout(tree, incoming=True)
        ids = walk(tree, "HEAD..@{upstream}")
        request = dict(source, offset=0, shas=ids[::-1], prefixes=prefixes)
        rows = qa.verify("incoming " + tree.name, request)
        assert all(row["matched_count"] == 1 for row in rows)
        total += len(rows)
        qa.reject("incoming on local page " + tree.name,
                  dict(qa.checkout(tree), offset=0, shas=[ids[0]], prefixes=prefixes))
    assert total == 6
    git(comet, "update-ref", "refs/heads/alias", source["upstream_tip"])
    qa.reject("alternate ref at same tip", dict(request, upstream="refs/heads/alias"))
    qa.reject("empty comparison", dict(qa.checkout(beacon, incoming=True), offset=0,
              shas=[rev(beacon, "HEAD")], prefixes=prefixes))
    qa.reject("local ID in incoming", dict(request, shas=[source["head"]]))
    qa.reject("incoming offset", dict(request, offset=100))
    for key in ("head", "instance", "upstream", "upstream_tip"):
        qa.reject("missing " + key, {k: v for k, v in request.items() if k != key})

    # Move only the local tracking ref. The same old SHA remains reachable
    # from it, but an earlier comparison no longer authorizes inspection.
    tip = source["upstream_tip"]
    for step in range(48):
        tip = git(comet, "commit-tree", tip + "^{tree}", "-p", tip, "-m", f"Step {step}").decode().strip()
    git(comet, "update-ref", source["upstream"], tip, source["upstream_tip"])
    qa.reject("upstream moved", dict(request, shas=[ids[0]]))
    current = qa.checkout(comet, incoming=True)
    fresh = dict(current, offset=0, shas=[ids[1]], prefixes=prefixes)
    advanced = walk(comet, "HEAD..@{upstream}")
    assert advanced[49:51] == ids[1:3]
    qa.reject("too many incoming IDs", dict(fresh, shas=advanced))
    qa.verify("incoming row 50", fresh)
    qa.reject("incoming row 51", dict(fresh, shas=[ids[2]]))

    previous = current["head"]
    later = git(comet, "commit-tree", previous + "^{tree}", "-p", previous, "-m", "Local work")
    git(comet, "update-ref", "HEAD", later.decode().strip(), previous)
    qa.reject("HEAD moved during comparison", fresh)
    qa.reject("HEAD moved during paging", dict({k: current[k] for k in IDENTITY},
              offset=0, shas=[previous], prefixes=prefixes))


def check_paths(qa):
    tree = qa.root / "path cases"
    move, special, bulk, unknown = edge_history(tree)
    request = dict(qa.checkout(tree), offset=0, shas=[move], prefixes=["old"])
    qa.verify("moved source and deleted file", request)
    qa.verify("directory boundary", dict(request, prefixes=["maps/"]))
    qa.verify("exact file", dict(request, prefixes=["maps/route.md"]))
    qa.verify("miss", dict(request, prefixes=["map", "Maps", "route.md"]))
    qa.verify("case and Unicode", dict(request, shas=[special], prefixes=["exact/Case.md", "exact/café"]))
    qa.verify("NUL-delimited names", dict(request, shas=[special], prefixes=["exact"]))
    repeated = dict(request, shas=[bulk], prefixes=["many", "many/", "many/stop-0123.md"])
    row, = qa.verify("large match with overlap", repeated)
    assert row["matched_count"] == 600 and len(row["matches"]) == 4
    qa.verify("unreadable rows", dict(request, shas=[move, *unknown], prefixes=["encoding", "length", "volume"]),
              errors=unknown)

    # Hide one tree outside the object store without deleting a commit.
    oid = rev(tree, f"{move}^{{tree}}")
    obj = tree / ".git/objects" / oid[:2] / oid[2:]
    held = qa.root / "unavailable-tree"
    obj.rename(held)
    qa.verify("missing tree", request, errors=[move])
    held.rename(obj)
    boundary = tree / ".git/shallow"
    boundary.write_text(move + "\n")
    qa.verify("shallow boundary", request, errors=[move])
    boundary.unlink()

    # Reusing the directory and identical Git objects is still a different
    # repository instance. Preserve the original so its inode stays occupied.
    retired = qa.root / "moved checkout"
    tree.rename(retired)
    qa.reject("missing checkout", request)
    shutil.copytree(retired, tree)
    assert rev(tree, "HEAD") == request["head"]
    qa.reject("checkout replaced at same path", request)


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    create(root)
    qa = Checks(root)
    atlas, comet, beacon, linked = (root / name for name in TABS)
    check_local(qa, atlas, linked, comet)
    check_incoming(qa, atlas, comet, beacon)
    check_paths(qa)
    (output / "results.json").write_text(json.dumps(qa.cases, indent=2) + "\n")
    print(f"Verified {len(qa.cases)} path cue cases. All helper reads preserved the fixture.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_cues.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
