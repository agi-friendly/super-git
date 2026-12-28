"""Compare the snapshot helper to Git objects and original parent edges."""

import json
import shutil

from discovery_fixture import snapshot
from dogfood import qa_output
from files_fixture import GUIDE, LINK, NEW, OLD, create, patch_lines
from fixture import git
from morning_fixture import dated_git
from verify_commit import init_repo, invoke
from verify_cues import add_tree, rev


def request(action, path="", **kwargs):
    raw = path.encode() if isinstance(path, str) else path
    return dict(action=action, token=raw.hex(), **kwargs)


def add_raw_names(tree, contents):
    # Git can represent names the host cannot check out. Give each raw
    # spelling a different object so normalization is observable.
    parent = rev(tree, "HEAD")
    rows = [f"160000 commit {parent}\tmodule\0".encode()]
    for path, body in contents.items():
        oid = dated_git(tree, 10, "Atlas Demo", "hash-object", "-w", "--stdin", data=body)
        rows.append(f"100644 blob {oid}\t".encode() + path + b"\0")
    child = dated_git(tree, 10, "Atlas Demo", "mktree", "-z", data=b"".join(rows))
    top = git(tree, "ls-tree", "-z", parent) + f"040000 tree {child}\traw\0".encode()
    tree_id = dated_git(tree, 10, "Atlas Demo", "mktree", "-z", data=top)
    tip = dated_git(tree, 10, "Atlas Demo", "commit-tree", tree_id, "-p", parent, "-m", "Store exact names")
    git(tree, "update-ref", "HEAD", tip, parent)
    return tip


def file_and_directory(root, context, verify):
    # A literal path can still match a directory on the opposite side of
    # a rename. Prove Git would include an unrelated sibling in both directions.
    tree = root / "layers"
    init_repo(tree)
    guide = tree / "guide"

    def save(subject):
        git(tree, "add", "--all")
        git(tree, "commit", "-qm", subject)
        return rev(tree, "HEAD")

    guide.write_text("The guide.\n")
    first = save("Add guide")
    guide.rename(tree / "readme")
    guide.mkdir()
    (tree / "readme").rename(guide / "readme")
    (guide / "other").write_text("Not part of readme.\n")
    second = save("Add guide folder")
    guide.rename(root / "kept")
    guide.write_bytes((root / "kept/readme").read_bytes())
    last = save("Return to a file")

    directory = context(tree, second)
    change = request("diff", "guide", revision=second, parent=first)
    folder = verify("directory after file", directory, change)
    expected = git(tree, "diff", "--full-index", "--no-renames", first, second, "--", "guide/")
    assert folder["text"].encode() == expected and b"guide/other" in expected
    for parent, revision, old, new in ((first, second, "guide", "guide/readme"),
                                       (second, last, "guide/readme", "guide")):
        raw = git(tree, "--literal-pathspecs", "diff", "-M100%", "--name-status",
                  parent, revision, "--", old, new).decode().splitlines()
        assert f"R100\t{old}\t{new}" in raw and any(row.endswith("\tguide/other") for row in raw)
        scoped = context(tree, revision)
        row = verify("move to " + new, scoped, request("history", new))["history"][0]
        assert row["status"] == "R100" and row["previous_label"] == old and row["label"] == new
        diff = request("diff", new, revision=revision, parent=parent)
        verify("ambiguous patch to " + new, scoped, diff, refused=True)


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root = output / "repos"
    home = output / ".home"
    home.mkdir()
    main, linked, merge, parents = create(root)
    checks = {}

    def read(helper, payload):
        before = snapshot(root)
        reply = invoke(home, helper, payload)
        assert snapshot(root) == before, f"{helper} modified a checkout, metadata or link"
        return reply

    def context(tree, revision, scope=None):
        where = read("desktop-reader", dict(path=str(tree), metadata_only=True))["data"]
        keys = ("path", "git_dir", "family", "instance", "head", "branch")
        query = {key: where[key] for key in keys}
        query.update(selection=revision, offset=0, scope=scope or dict(kind="head"))
        page = read("desktop-refs", query)["data"]
        assert revision in [row["sha"] for row in page["commits"]]
        query["scope"] = dict(query["scope"], snapshot=page["snapshot"])
        return dict(query=query, member_id=where["member_id"])

    def verify(name, source, action, refused=False):
        assert name not in checks
        reply = read("desktop-files", dict(source, **action))
        if refused:
            assert not reply["ok"] and reply["error"]["message"] and "data" not in reply, name
            checks[name] = "refused"
            return
        assert reply["ok"], (name, reply.get("error"))
        data = reply["data"]
        assert data["selection"] == source["query"]["selection"] and data["token"] == action["token"]
        checks[name] = "verified"
        return data

    def entries(source, directory=""):
        # Compare IDs, modes and raw names directly, without consulting worktree files.
        revision = source["query"]["selection"]
        listing = verify("tree " + (directory or "/"), source, request("tree", directory))
        expected = {}
        for row in git(linked, "ls-tree", "-z", revision + ":" + directory).split(b"\0")[:-1]:
            meta, raw = row.split(b"\t", 1)
            mode, kind, oid = meta.decode().split()
            prefix = (directory + "/").encode() if directory else b""
            expected[(prefix + raw).hex()] = (mode, {"120000": "symlink", "160000": "gitlink"}.get(mode, kind), oid)
        rows = listing["entries"]
        assert len(rows) == len(expected) and not listing["partial"]
        assert {row["token"]: (row["mode"], row["kind"], row["oid"]) for row in rows} == expected

    viewed = context(linked, merge)
    checkout = context(linked, rev(linked, "HEAD"))
    pinned = context(main, merge)
    assert pinned["member_id"] != viewed["member_id"]
    entries(viewed)
    entries(viewed, "routes")
    for label, source, path in (("merge", viewed, GUIDE), ("checkout", checkout, GUIDE),
                                ("Korean", viewed, NEW), ("main", pinned, GUIDE)):
        blob = verify(label, source, request("blob", path))
        content = git(linked, "show", source["query"]["selection"] + ":" + path)
        assert blob["text"].encode() == content and blob["size"] == len(content)
    for path in ("map.bin", "large.txt"):
        blob = verify(path, viewed, request("blob", path))
        assert not blob.get("text") and blob["notice"]
        assert blob["size"] == int(git(linked, "cat-file", "-s", merge + ":" + path))
    link = verify("symlink", viewed, request("blob", LINK))
    assert link["text"].encode() == git(linked, "show", merge + ":" + LINK) and link["notice"]
    assert "Never resolve" not in json.dumps(link)

    history = verify("file history", viewed, request("history", GUIDE))
    assert not history["partial"]
    rows = history["history"]
    assert [row["parent"] for row in rows if row["revision"] == merge] == parents
    assert [(row["parent_number"], row["parent_count"]) for row in rows[:2]] == [(1, 2), (2, 2)]
    base = rev(linked, merge + "~3")
    root_rows = [row for row in rows if row["revision"] == base]
    assert len(root_rows) == 1 and root_rows[0]["status"] == "A" and not root_rows[0].get("parent")
    for index, parent in enumerate(parents):
        patch = verify(f"parent {index + 1}", viewed, request("diff", GUIDE, revision=merge, parent=parent))
        assert patch_lines(linked, merge, parent) == [
            line for line in patch["text"].splitlines() if line.startswith(("+", "-")) and
            not line.startswith(("+++", "---"))
        ]
    first = verify("root patch", viewed, request("diff", GUIDE, revision=base))
    assert "+South" in first["text"] and "+North" in first["text"]
    folder = verify("folder history", viewed, request("history", "routes"))
    assert {(row["revision"], row.get("parent")) for row in folder["history"]} == {
        (row["revision"], row.get("parent")) for row in rows
    }

    moved = rev(linked, merge + "~2")
    evidence = git(linked, "diff", "-M100%", "--name-status", "-z", base, moved).decode().split("\0")
    assert evidence == ["D", "removed.txt", "R100", OLD, NEW, ""]
    rename = verify("rename", viewed, request("history", NEW))["history"]
    change, origin = rename
    assert (change["revision"], change["parent"], change["previous_label"], change["label"]) == (moved, base, OLD, NEW)
    assert change["status"] == "R100" and origin["revision"] == base and origin["label"] == OLD
    renamed = verify("rename patch", viewed, request("diff", NEW, revision=moved, parent=base))
    assert "rename from " + OLD in renamed["text"] and "removed.txt" not in renamed["text"]
    retired = verify("deletion in folder patch", viewed, request("diff", revision=moved, parent=base))
    assert "deleted file mode" in retired["text"] and "-This stop closed." in retired["text"]
    original = verify("before deletion", context(linked, base), request("blob", "removed.txt"))
    assert original["text"].encode() == git(linked, "show", base + ":removed.txt")
    for label, action in (
        ("deleted", request("blob", "removed.txt")), ("old name", request("blob", OLD)),
        ("wrong type", request("blob", "routes")), ("traversal", request("blob", "../local-only.txt")),
        ("bad token", dict(action="tree", token="xx")), ("unsupported", request("write")),
        ("wrong parent", request("diff", GUIDE, revision=merge, parent=base)),
        ("invented root", request("diff", GUIDE, revision=merge)),
        ("unrelated path", request("diff", NEW, revision=merge, parent=parents[0])),
    ):
        verify(label, viewed, action, refused=True)

    for label, field, value in (
        ("wrong page", "offset", 100), ("missing snapshot", "scope", {"kind": "head"}),
        ("wrong branch", "branch", "main"), ("short SHA", "selection", merge[:12]),
        ("revision expression", "selection", "HEAD"), ("wrong instance", "instance", "0" * 64),
        ("other Git directory", "git_dir", pinned["query"]["git_dir"]),
    ):
        bad = dict(viewed, query=dict(viewed["query"], **{field: value}))
        verify(label, bad, request("tree"), refused=True)
    verify("wrong checkout", dict(viewed, member_id=pinned["member_id"]), request("tree"), refused=True)

    # The commit remains present and reachable after this ref moves. The
    # old page loses its authority even though its selected SHA still exists.
    ref = "refs/tags/guide"
    git(main, "update-ref", ref, merge)
    tagged = context(linked, merge, dict(kind="ref", name=ref))
    verify("tag", tagged, request("tree"))
    git(main, "update-ref", ref, rev(linked, "HEAD"), merge)
    verify("changed ref", tagged, request("tree"), refused=True)

    # Keep the Git directory, branch, path and tip unchanged. A new local
    # checkout generation still requires reopening the snapshot.
    old = root / "retired"
    linked.rename(old)
    shutil.copytree(old, linked, symlinks=True)
    verify("replaced checkout", viewed, request("tree"), refused=True)
    reopened = context(linked, merge)
    assert reopened["member_id"] != viewed["member_id"]
    verify("reopened replacement", reopened, request("tree"))

    names = [b":(glob)*", b"a\nb", b"a\tb", b"invalid-\xff", "café".encode(), "cafe\u0301".encode()]
    contents = {name: name.hex().encode() for name in names}
    raw_tip = add_raw_names(linked, contents)
    raw = context(linked, raw_tip)
    entries(raw, "raw")
    for name, body in contents.items():
        result = verify("raw " + name.hex(), raw, request("blob", b"raw/" + name))
        assert result["text"].encode() == body
    module = verify("gitlink", raw, request("blob", "raw/module"))
    assert not module["text"] and rev(linked, raw_tip + "^") in module["notice"]
    verify("changed head", reopened, request("history", GUIDE), refused=True)
    bulk_tip = add_tree(linked, "bulk", [f"note-{i:04d}".encode() for i in range(2001)])
    bulk = context(linked, bulk_tip)
    limited = verify("bounded folder", bulk, request("tree", "bulk"))
    assert limited["partial"] and limited["notice"] and len(limited["entries"]) == 2000
    (main / ".git/shallow").write_text(merge + "\n")
    verify("changed depth", bulk, request("tree"), refused=True)
    shallow = verify("incomplete walk", context(linked, merge), request("history", GUIDE))
    assert shallow["partial"] and shallow["notice"] and not shallow["history"]
    file_and_directory(root, context, verify)

    report = dict(cases=checks, merge=merge, parents=parents, fingerprints=True)
    (output / "verified.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified {len(checks)} Files cases against Git. Checkout and metadata fingerprints unchanged.")


if __name__ == "__main__":
    run(qa_output())
