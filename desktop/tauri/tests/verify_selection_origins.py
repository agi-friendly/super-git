"""Compare committed selection origins with Git using only the packaged Folder reader.

Run python3 -I -B tests/verify_selection_origins.py [--binary <release executable>].
The webview tests separately cover grouping and viewer ticket ownership.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice, request
from verify_staged_boundary import worker


def verify(binary):
    qa = Checks(binary)
    qa.env.update(GIT_AUTHOR_DATE="1700000000 +0000", GIT_COMMITTER_DATE="1700000000 +0000")
    tree = qa.root / "Origins"
    tree.mkdir(mode=0o700)
    path = "여행 경로.txt"

    def git(*args):
        return qa.git(tree, "-c", "user.name=Route Keeper", "-c", "user.email=reader@example.invalid",
                      "-c", "core.autocrlf=false", "-c", "core.precomposeUnicode=true", *args)

    def version(title, north, middle, south):
        (tree / path).write_bytes("\r\n".join(["Start", north, middle, south, "End"]).encode())
        git("add", "--", path)
        git("commit", "-qm", title)
        return git("rev-parse", "HEAD")

    git("init", "--template=", "-q", "--initial-branch=main", "--object-format=sha1")
    first = version("Route", "북쪽", "섬", "남쪽")
    earlier = version("Detour", "East", "섬", "West")
    # Same author, timestamp and subject. Only the full IDs distinguish
    # the middle line's origin from the two nonadjacent reverted lines.
    middle = version("Update route", "East", "항구", "West")
    selected = version("Update route", "북쪽", "항구", "남쪽")
    head = version("Later", "Next", "Harbor", "Stop")
    (tree / path).write_bytes(b"Index only\n")
    git("add", "--", path)
    (tree / path).write_bytes(b"Working only\n")

    def reader(folder, label, shallow):
        repo, = qa.probe(label + " grant", folder)
        page = qa.probe(label + " page", folder, request(repo))
        assert page["shallow"] is shallow and page["head"] == head
        assert [c["sha"] for c in page["commits"]][:2] == [head, selected]
        anchor = dict(repo=repo["id"], identity=repo["identity"], scope="HEAD", offset=0,
                      snapshot=page["snapshot"], branch=page["branch"], head=head, selection=selected)

        def read(action, *, denial=None):
            op = {"Revision": dict(anchor=anchor, action=action)}
            reply = worker(qa, {"Folder": str(folder)}, op)
            if denial:
                assert reply == {"Err": denial}, reply
                return
            data = reply["Ok"]
            assert data["anchor"] == anchor and data["action"] == action
            return data["body"]

        return read

    bounds = dict(first=2, last=4)
    with qa.protect(tree, "selection origins"):
        read = reader(tree, "full", False)
        entry, = read({"Tree": ""})["Files"]["entries"]
        token = entry["token"]
        assert bytes.fromhex(token).decode() == path
        blob = read({"Blob": token})["Files"]
        assert blob["blame_available"] and not blob["trace_available"]
        assert blob["text"] == git("show", selected + ":" + path) == "Start\r\n북쪽\r\n항구\r\n남쪽\r\nEnd"

        span = dict(token=token, range=bounds)
        result = read({"Blame": span})["Blame"]["result"]
        assert result["selection"] == selected and result["token"] == token
        assert result["range"] == bounds and result["total_lines"] == 5 and not result["notice"]
        lines = result["lines"]
        oracle = git("blame", "--line-porcelain", "--root", "--no-textconv", "-L", "2,4", selected, "--", path)
        headers = re.findall(r"^([0-9a-f]{40}) (\d+) (\d+)", oracle, re.MULTILINE)
        assert [(r["revision"], r["origin_line"], r["line"]) for r in lines] == [
            (sha, int(origin), int(line)) for sha, origin, line in headers]
        assert [r["text"] for r in lines] == blob["text"].split("\n")[1:4]
        origins = {}
        for row in lines:
            origins.setdefault(row["revision"], []).append(row["line"])
        assert origins == {selected: [2, 4], middle: [3]}

        # Git line-log is an independent fixture oracle. An older change to
        # the same lines survives in history but owns no line in this range.
        edits = git("log", "--no-patch", "--no-renames", "--format=%H",
                    "-L", "2,4:" + path, selected).splitlines()
        assert earlier in edits and earlier not in origins
        read({"Trace": span}, denial="Reopen the selected commit from a current log.")
        history = read({"History": token})["Files"]
        edges = [(r["revision"], r["parent"]) for r in history["history"]]
        oracle = git("rev-list", "--parents", selected).splitlines()
        assert not history["partial"] and edges == [(r.split()[0], r.split()[1] if " " in r else None)
                                                    for r in oracle]
        assert edges == [(selected, middle), (middle, earlier), (earlier, first), (first, None)]
        for revision, parent in edges[:2]:
            action = {"Diff": dict(token=token, revision=revision, parent=parent)}
            patch = read(action)["Files"]["text"]
            assert patch.rstrip("\n") == git("diff", "--full-index", parent, revision, "--", path)

    # Keep the original history available for manual inspection. A visible
    # shallow boundary must never appear as a root owning all selected lines.
    limited = shutil.copytree(tree, qa.root / "Shallow")
    (limited / ".git/shallow").write_bytes((selected + "\n").encode("ascii"))
    with qa.protect(limited, "shallow selection"):
        read = reader(limited, "shallow", True)
        entry, = read({"Tree": ""})["Files"]["entries"]
        assert entry["token"] == token
        unknown = read({"Blame": span})["Blame"]["result"]
        assert unknown["range"] is None and unknown["lines"] == [] and "shallow" in unknown["notice"].lower()
        partial = read({"History": token})["Files"]
        assert partial["partial"] and partial["history"] == [] and "shallow" in partial["notice"].lower()

    evidence = dict(binary=hashlib.sha256(binary.read_bytes()).hexdigest(), selected=selected,
                    origins=origins, earlier=earlier, edits=edits, edges=edges, patches=2,
                    trace_denied=True, shallow_unknown=True, unchanged=qa.unchanged)
    (qa.root / "selection-origins.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print("Verified two origins across three lines, earlier edit, two patches, Trace denial and shallow stop.")


if __name__ == "__main__":
    if not __debug__ or sys.platform not in ("darwin", "win32"):
        raise SystemExit("Use macOS or Windows and enable assertions.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
