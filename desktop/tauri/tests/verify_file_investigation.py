"""Check selected lines, their file-history edges and patches in the packaged reader."""

import hashlib
import json
import os
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice, request
from verify_staged_boundary import worker


def verify():
    qa = Checks(practice.APP)
    qa.env.update(GIT_AUTHOR_DATE="1700000000 +0000", GIT_COMMITTER_DATE="1700000000 +0000")
    tree = qa.root / "File investigation"
    tree.mkdir(mode=0o700)

    def git(*args):
        return qa.git(tree, "-c", "user.name=Route Keeper", "-c", "user.email=reader@example.invalid",
                      "-c", "core.autocrlf=false", "-c", "core.precomposeUnicode=true", *args)

    def commit(title, *parents):
        links = [arg for parent in parents for arg in ("-p", parent)]
        return git("commit-tree", git("write-tree"), *links, "-m", title)

    git("init", "--template=", "-q", "--initial-branch=main", "--object-format=sha1")
    old, path = "Route.txt", "해안 경로.txt"
    (tree / old).write_bytes("Start\r\nWest\r\n섬\r\nEast\r\nEnd".encode())
    git("add", "--", old)
    first = commit("Original")
    git("mv", old, path)
    renamed = commit("Rename", first)

    def version(title, lines, *parents):
        (tree / path).write_bytes(("Start\r\n" + lines + "\r\nEnd").encode())
        git("add", "--", path)
        return commit(title, *parents)

    # Each parent owns one selected line. The resolution owns another.
    left = version("Left", "서쪽\r\n섬\r\nEast", renamed)
    right = version("Right", "West\r\n섬\r\n동쪽", renamed)
    merge = version("Resolve", "서쪽\r\n항구\r\n동쪽", left, right)

    # Two identical sources make the later rename inconclusive even if
    # Git attributes the lines to a specific older name.
    (tree / "Twin.txt").write_bytes((tree / path).read_bytes())
    git("add", "--", "Twin.txt")
    twins = commit("Duplicate", merge)
    git("mv", path, "Final.txt")
    git("update-index", "--force-remove", "--", "Twin.txt")
    head = commit("Ambiguous", twins)
    git("update-ref", "HEAD", head)
    (tree / path).write_bytes(b"Staged only\n")
    git("add", "--", path)
    (tree / path).write_bytes(b"Disk only\n")

    with qa.protect(tree, "file investigation"):
        repo, = qa.probe("grant", tree)
        page = qa.probe("page", tree, request(repo))
        assert page["head"] == head and merge in [c["sha"] for c in page["commits"]]

        def read(sha, action, *, reject=False):
            anchor = dict(repo=repo["id"], identity=repo["identity"], scope="HEAD", offset=0,
                          snapshot=page["snapshot"], branch=page["branch"], head=head, selection=sha)
            op = {"Revision": dict(anchor=anchor, action=action)}
            reply = worker(qa, {"Folder": str(tree)}, op)
            if reject:
                assert set(reply) == {"Err"} and qa.root.name not in reply["Err"]
                return
            data = reply["Ok"]
            assert data["anchor"] == anchor and data["action"] == action
            return data["body"]

        entry, = read(merge, {"Tree": ""})["Files"]["entries"]
        token = entry["token"]
        assert bytes.fromhex(token).decode() == path
        blob = read(merge, {"Blob": token})["Files"]
        assert blob["blame_available"] and blob["text"] == git("show", merge + ":" + path)
        bounds = dict(first=2, last=4)
        lines = read(merge, {"Blame": dict(token=token, range=bounds)})["Blame"]["result"]["lines"]
        oracle = git("blame", "--line-porcelain", "--root", "--no-textconv", "-L", "2,4", merge, "--", path)
        headers = re.findall(r"^([0-9a-f]{40}) (\d+) (\d+)", oracle, re.MULTILINE)
        assert [(r["revision"], r["origin_line"], r["line"]) for r in lines] == [
            (sha, int(origin), int(line)) for sha, origin, line in headers]
        assert [r["revision"] for r in lines] == [left, merge, right]
        assert [r["text"] for r in lines] == blob["text"].split("\n")[1:4]

        history = read(merge, {"History": token})["Files"]
        rows = history["history"]
        assert not history["partial"] and len(rows) == 6
        rename, = [r for r in rows if r["revision"] == renamed]
        assert (rename["status"], rename["previous_label"], rename["label"]) == ("R100", old, path)
        edges = []
        for edge in git("rev-list", "--topo-order", "--parents", merge).splitlines():
            sha, *parents = edge.split()
            edges.extend((sha, parent) for parent in parents or [None])
        assert [(r["revision"], r["parent"]) for r in rows] == edges
        assert [(r["parent_number"], r["parent_count"]) for r in rows[:2]] == [(1, 2), (2, 2)]

        patches = []
        origins = {line["revision"] for line in lines}
        for row in rows:
            sha, parent = row["revision"], row["parent"]
            if sha not in origins:
                continue
            action = {"Diff": dict(token=token, revision=sha, parent=parent)}
            patch = read(merge, action)["Files"]["text"]
            assert patch.rstrip("\n") == git("diff", "--full-index", parent, sha, "--", path)
            patches.append(patch)
        assert len(patches) == 4 and patches[0] != patches[1]
        read(merge, {"Diff": dict(token=token, revision=merge, parent=renamed)}, reject=True)

        final, = read(head, {"Tree": ""})["Files"]["entries"]
        partial = read(head, {"History": final["token"]})["Files"]
        assert partial["partial"] and "Ambiguous" in partial["notice"]
        assert [r["revision"] for r in partial["history"]] == [head]
        read(head, {"Diff": dict(token=final["token"], revision=merge, parent=left)}, reject=True)

    evidence = dict(binary=hashlib.sha256(qa.binary.read_bytes()).hexdigest(), selected=merge,
                    lines=headers, edges=len(rows), patches=len(patches), partial=True,
                    refusals=2, unchanged=qa.unchanged)
    (qa.root / "investigation.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print("Verified three line origins, six edges, four patches, partial history and two refusals.")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Use Python with assertions enabled.")
    os.umask(0o077)
    verify()
