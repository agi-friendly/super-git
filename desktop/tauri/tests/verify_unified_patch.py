"""Compare the unified and split patch readers with real Git objects.

Run python3 -IB tests/verify_unified_patch.py from desktop/tauri after npm ci
in web. Add --binary <release executable> to also check the native Files route.
The printed folder can be opened with Workspace.command or Workspace.cmd --folder.
"""

import argparse
import hashlib
from itertools import groupby, zip_longest
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice, request
from verify_staged_boundary import worker


WEB = practice.HERE / "web"
ROUTE = "해안 산책로.txt"
PARSE = """
const fs = require('node:fs');
const ts = require('typescript');
const source = ['unified_patch', 'split_patch']
  .map(name => fs.readFileSync('src/' + name + '.ts', 'utf8')).join('\\n');
const js = ts.transpileModule(source, {
  compilerOptions: {target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None},
}).outputText;
const {parseUnifiedPatch, splitPatch} = require('node:vm').runInNewContext(
  js + '\\n({parseUnifiedPatch, splitPatch})', {});
const patches = JSON.parse(fs.readFileSync(0, 'utf8'));
process.stdout.write(JSON.stringify(patches.map(text => {
  const view = parseUnifiedPatch(text);
  const original = JSON.stringify(view);
  const split = splitPatch(view);
  if (original !== JSON.stringify(view)) throw new Error('Split changed the unified patch.');
  return {...view, split};
})));
"""


def fixture(tree, git):
    git("init", "-q", "--template=", "--initial-branch=main", "--object-format=sha1")

    def commit(title, *parents):
        git("add", "-A", "--", ".")
        links = [arg for parent in parents for arg in ("-p", parent)]
        return git("commit-tree", git("write-tree").strip(), *links, "-m", title).strip()

    lines = [f"Checkpoint {n:02d}" for n in range(1, 33)]
    lines[1], lines[-1] = "-- North gate", "Old pier"
    (tree / "Route.txt").write_bytes("\r\n".join(lines).encode())
    (tree / "map.bin").write_bytes(b"\0West")
    (tree / "previous.txt").write_bytes(b"Turn inland\n")
    root = commit("Start a coastal route")
    git("mv", "Route.txt", ROUTE)
    renamed = commit("Rename the route", root)
    (tree / "map.bin").write_bytes(b"\0East")
    (tree / "previous.txt").unlink()
    (tree / "stations.txt").write_bytes(b"Landing\n" * 9000)
    (tree / "panorama.txt").write_bytes(b"x" * 17000 + b"\n")
    (tree / "trailing.txt").write_bytes(b"source ends in CR\r")
    samples = commit("Replace map and add oversized samples", renamed)

    def revision(title, contents, *parents):
        (tree / ROUTE).write_bytes("\r\n".join(contents).encode())
        return commit(title, *parents)

    west = revision("Change north entrance", lines[:1] + ["++ 북문"] + lines[2:], samples)
    east = revision("Move the pier", lines[:-1] + ["동쪽 선착장"], samples)
    both = ["West quay", "++ 북문", *lines[2:15], "Rest stop", *lines[15:-1], "동쪽 선착장"]
    merged = revision("Merge both trails and add a rest stop", both, west, east)
    final = [both[0], "남문", *both[2:15], *both[16:-1], "Harbor lights"]
    head = revision("Update three stops · 한글 경로", final, merged)
    git("update-ref", "HEAD", head)
    return root, renamed, samples, west, east, merged, head


def check_rows(view, patch, before, after):
    rows = view["lines"]
    assert view["fallback"] is None and "".join(row["text"] for row in rows) == patch
    assert view["files"] == [0] and rows[0]["kind"] == "file"
    assert view["hunks"] == [i for i, row in enumerate(rows) if row["text"].startswith("@@ ")]
    assert view["hunks"] == [i for i, row in enumerate(rows) if row["kind"] == "hunk"]
    assert view["hunks"]

    # Each fixture line is unique, so its position in each actual blob is
    # an independent oracle. No hunk-header accounting is shared with the UI.
    def positions(blob):
        lines = blob.removesuffix("\n").split("\n") if blob else []
        assert len(set(lines)) == len(lines)
        return {line: index for index, line in enumerate(lines, 1)}

    old, new = positions(before), positions(after)
    changes = {"add": [], "remove": []}
    notes = 0
    for i, row in enumerate(rows):
        text = row["text"]
        assert text.endswith("\n")
        if row["kind"] in ("file", "meta", "hunk", "note"):
            assert row["old"] is row["next"] is None
            if row["kind"] == "note":
                assert text == "\\ No newline at end of file\n"
                notes += 1
            elif row["kind"] == "meta":
                assert i < view["hunks"][0]
            continue
        kind = {"-": "remove", "+": "add", " ": "context"}[text[0]]
        assert row["kind"] == kind
        line = text[1:-1]
        assert row["old"] == (None if kind == "add" else old[line])
        assert row["next"] == (None if kind == "remove" else new[line])
        if kind in changes:
            changes[kind].append(line)
    assert changes["remove"] == [line for line in old if line not in new]
    assert changes["add"] == [line for line in new if line not in old]
    return notes


def check_split(view):
    lines, split = view["lines"], view["split"]
    if view["fallback"] or not view["hunks"]:
        assert split is None
        return

    # The numbered rows were checked against the blobs. Compare the exact
    # indices so even identical text at two positions cannot hide a swap.
    def is_edit(index):
        return lines[index]["kind"] in ("remove", "add")

    notes = {i - 1: i for i, line in enumerate(lines) if line["kind"] == "note"}
    indices = (i for i, line in enumerate(lines) if line["kind"] != "note")
    expected = []
    for edits, group in groupby(indices, key=is_edit):
        if not edits:
            for i in group:
                if lines[i]["kind"] == "context":
                    expected.append((None, i, i))
                    if i in notes:
                        expected.append((None, notes[i], notes[i]))
                else:
                    expected.append((i, None, None))
            continue

        # Every context line or header breaks alignment. An absent final LF
        # belongs under its own line, never opposite a numbered cell.
        run = list(group)
        before = [i for i in run if lines[i]["kind"] == "remove"]
        after = [i for i in run if lines[i]["kind"] == "add"]
        assert run == before + after
        for left, right in zip_longest(before, after):
            expected.append((None, left, right))
            if left in notes or right in notes:
                expected.append((None, notes.get(left), notes.get(right)))
    assert [(row["wide"], row["before"], row["after"]) for row in split] == expected


def native_edges(qa, tree, head, comparisons):
    repo, = qa.probe("catalog", tree)
    page = qa.probe("history", tree, request(repo))
    assert page["head"] == head
    anchor = dict(repo=repo["id"], identity=repo["identity"], scope="HEAD", offset=0,
                  snapshot=page["snapshot"], branch=page["branch"], head=head, selection=head)
    for parent, revision, expected in comparisons:
        action = {"Diff": dict(token=ROUTE.encode().hex(), revision=revision, parent=parent)}
        result = worker(qa, {"Folder": str(tree)}, {"Revision": dict(anchor=anchor, action=action)})["Ok"]
        assert result["anchor"] == anchor and result["action"] == action
        assert result["body"]["Files"]["text"] == expected


def verify(binary):
    qa = Checks(binary.resolve(strict=True) if binary else None)
    qa.env.update(LC_ALL="C", GIT_AUTHOR_DATE="1700000000 +0000", GIT_COMMITTER_DATE="1700000000 +0000")
    tree = qa.root / "Coastal routes"
    tree.mkdir(mode=0o700)
    executable = practice.git_executable(qa.env["PATH"])

    def git(*args):
        # Keep CRLF and the last LF intact, including Git's missing-LF marker.
        command = [executable, "-c", "user.name=Cartographer", "-c", "user.email=map@example.invalid",
                   "-c", "core.autocrlf=false", "-c", "core.precomposeUnicode=true", *args]
        return subprocess.check_output(command, cwd=tree, env=qa.env, timeout=30).decode()

    root, renamed, samples, west, east, merged, head = fixture(tree, git)
    with qa.protect(tree, "unified patch"):
        def patch(base, revision, *paths, quote=True, context=3):
            return git("-c", f"core.quotePath={str(quote).lower()}",
                       "diff-tree", "-r", "--no-commit-id", "--no-ext-diff", "--no-textconv",
                       "--no-color", "--full-index", "--find-renames=100%", "-p", f"--unified={context}",
                       base or "--root", revision, "--", *paths)

        edges = {
            "root": (None, root, "Route.txt"),
            "deleted": (renamed, samples, "previous.txt"),
            "header-like": (samples, west, ROUTE),
            "parent-1": (west, merged, ROUTE),
            "parent-2": (east, merged, ROUTE),
            "three-hunks": (merged, head, ROUTE),
            "accumulated": (west, head, ROUTE),
        }
        edges["unquoted"] = edges["three-hunks"]
        patches = {key: patch(*edge, quote=key != "unquoted") for key, edge in edges.items()}
        edges["shared-note"] = edges["header-like"]
        patches["shared-note"] = patch(*edges["shared-note"], context=32)
        assert ROUTE in patches["unquoted"] and ROUTE not in patches["three-hunks"]
        patches["multi"] = patch(None, root)
        patches["mixed"] = patch(root, samples, "Route.txt", ROUTE, "map.bin", "previous.txt")
        assert "rename from " in patches["mixed"] and "Binary files " in patches["mixed"]
        patches.update(rename=patch(root, renamed), binary=patch(renamed, samples, "map.bin"),
                       tall=patch(renamed, samples, "stations.txt"), wide=patch(renamed, samples, "panorama.txt"))
        patches["partial"] = patches["three-hunks"].split("+Harbor lights")[0]
        patches["trailing-cr"] = patch(renamed, samples, "trailing.txt")
        assert "+source ends in CR\r\n\\ No newline at end of file\n" in patches["trailing-cr"]
        assert patches["parent-1"] != patches["parent-2"] and "rename to " in patches["rename"]
        assert "Binary files " in patches["binary"] and patches["partial"] != patches["three-hunks"]
        node = shutil.which("node")
        assert node, "Node.js is required"
        output = subprocess.check_output([node, "-e", PARSE], cwd=WEB, env=qa.env, timeout=30,
                                         input=json.dumps(list(patches.values())).encode())
        views = dict(zip(patches, json.loads(output)))
        assert views.keys() == patches.keys()
        for key, (base, revision, path) in edges.items():
            before = git("cat-file", "blob", f"{base}:{path}") if base else ""
            after = git("cat-file", "blob", f"{revision}:{path}") if key != "deleted" else ""
            notes = check_rows(views[key], patches[key], before, after)
            if key == "three-hunks":
                assert notes == 2 and len(views[key]["hunks"]) == 3 and "\r\n" in patches[key]
            if key == "shared-note":
                assert notes == 1 and views[key]["lines"][-2]["kind"] == "context"
        multi = views["multi"]
        rows = multi["lines"]
        assert multi["fallback"] is None and "".join(row["text"] for row in rows) == patches["multi"]
        assert len(multi["files"]) == 3 and len(multi["hunks"]) == 2
        assert multi["files"] == [i for i, row in enumerate(rows) if row["text"].startswith("diff --git ")]
        # The second text file restarts at line one after a binary-only section.
        assert [r["next"] for r in rows if r["kind"] == "add"] == [*range(1, 33), 1]
        for key in ("rename", "binary"):
            view = views[key]
            assert not view["hunks"] and all(row["old"] is row["next"] is None for row in view["lines"])
            assert view["fallback"] or "".join(row["text"] for row in view["lines"]) == patches[key]
        for key in ("tall", "wide", "partial"):
            assert views[key]["fallback"] and not views[key]["hunks"] and not views[key]["lines"]
        mixed = views["mixed"]
        assert mixed["fallback"] is None and "".join(row["text"] for row in mixed["lines"]) == patches["mixed"]
        assert len(mixed["files"]) == 3 and len(mixed["hunks"]) == 1
        assert [row["old"] for row in mixed["lines"] if row["kind"] == "remove"] == [1]
        for name, view in views.items():
            if name == "trailing-cr":
                assert view["split"] is None and "".join(row["text"] for row in view["lines"]) == patches[name]
            else:
                check_split(view)

        # Use the same current-path ticket even for the initial filename.
        native = [(edges[key][0], edges[key][1], patches[key])
                  for key in ("root", "parent-1", "parent-2", "three-hunks")]
        native.append((root, renamed, patches["rename"]))
        if binary:
            native_edges(qa, tree, head, native)

    report = dict(head=head, merge=merged, native=len(native) if binary else 0, unchanged=qa.unchanged,
                  binary=hashlib.sha256(qa.binary.read_bytes()).hexdigest() if binary else None,
                  parser=hashlib.sha256((WEB / "src/unified_patch.ts").read_bytes()).hexdigest(),
                  splitter=hashlib.sha256((WEB / "src/split_patch.ts").read_bytes()).hexdigest(),
                  patches={key: dict(sha256=hashlib.sha256(text.encode()).hexdigest(),
                                    split_rows=len(views[key]["split"] or []),
                                    hunks=len(views[key]["hunks"]), fallback=views[key]["fallback"])
                           for key, text in patches.items()})
    (qa.root / "unified-patch.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Verified {len(patches)} Git patch cases, {report['native']} native edges. Workspace folder: {tree}")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Use Python with assertions enabled.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    verify(parser.parse_args().binary)
