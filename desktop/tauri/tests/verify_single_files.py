"""Check the standard release's single-row file list against Git on macOS or Windows.

Run python3 -IB tests/verify_single_files.py after installing the locked web
dependencies. The worker oracle has no GUI or access to previous profiles.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice, request
from verify_staged_boundary import FAILED, worker


# Exercise the shipped TypeScript projection against actual Details bytes.
# Git's independent --numstat is only an oracle for these controlled examples.
COUNTS = """
const fs = require('node:fs');
const ts = require('typescript');
const source = ['unified_patch', 'revision', 'patch_counts']
  .map(name => fs.readFileSync('src/' + name + '.ts', 'utf8')).join('\\n');
const {outputText} = ts.transpileModule(source, {
  compilerOptions: {target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None},
});
const count = require('node:vm').runInNewContext(outputText + '\\ndisplayedPatchCounts');
const cases = JSON.parse(fs.readFileSync(0, 'utf8'));
process.stdout.write(JSON.stringify(cases.map(count)));
"""


def reject_protocol(qa, source, operation):
    # A crash or a failed Git command is not evidence of a closed role.
    with tempfile.TemporaryDirectory(dir=qa.root) as tmp:
        env = practice.isolated(tmp)
        env.pop("GIT_CONFIG_GLOBAL")
        env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
                   GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
        run = subprocess.run([qa.binary, "--worker"], input=json.dumps([source, operation]).encode(),
                             cwd=tmp, env=env, capture_output=True, timeout=60)
    assert run.returncode == 1 and not run.stdout and run.stderr.strip() == FAILED.encode()


def oracle(git, sha):
    current, *parents = git("rev-list", "--parents", "-n", "1", sha).split()
    assert current == sha

    # Root compares to the empty tree. For merges only parent 1 is represented.
    def fields(flag):
        flags = [flag, "--no-renames", "--no-ext-diff", "--no-textconv", "-z"]
        if parents:
            raw = git("diff", *flags, parents[0], sha, "--")
        else:
            raw = git("diff-tree", "-r", "--root", "--no-commit-id", *flags, sha, "--")
        assert not raw or raw.endswith("\0")
        return raw[:-1].split("\0") if raw else []

    names = fields("--name-status")
    assert len(names) % 2 == 0
    rows = [dict(status=status, path=path) for status, path in zip(names[::2], names[1::2])]
    counts = []
    for i, item in enumerate(fields("--numstat")):
        added, removed, path = item.split("\t", 2)
        assert path == rows[i]["path"]
        if added == "-":
            assert removed == "-"
            counts.append(dict(added=None, removed=None))
        else:
            counts.append(dict(added=int(added), removed=int(removed)))
    assert len(counts) == len(rows)
    return dict(sha=sha, parents=parents, files=rows), counts


def verify(binary):
    qa = Checks(binary)
    tree = qa.root / "Map 1k"
    practice.history(tree, 1000, qa.env)
    qa.env.update(GIT_AUTHOR_DATE="1701000000 +0000", GIT_COMMITTER_DATE="1701000000 +0000")

    def git(*args):
        return qa.git(tree, "-c", "user.name=Route Keeper", "-c", "user.email=reader@example.invalid",
                      "-c", "core.autocrlf=false", "-c", "core.precomposeUnicode=true", *args)

    def commit(title, *parents):
        git("add", "-A", "--", ".")
        links = [arg for parent in parents for arg in ("-p", parent)]
        return git("commit-tree", git("write-tree"), *links, "-m", title)

    root = git("rev-list", "--max-parents=0", "HEAD")
    tip = git("rev-parse", "HEAD")
    remote = "refs/remotes/origin/main"
    other = git("rev-parse", remote)
    path = "해안 길/map.txt"
    (tree / path).parent.mkdir()
    git("mv", "map.txt", path)
    renamed = commit("Move", tip)
    (tree / path).write_bytes(b"West\r\nBay")
    left = commit("West", renamed)
    (tree / path).write_bytes(b"East\r\nBay")
    (tree / "map.txt").write_bytes(b"New route\n")
    (tree / "image.bin").write_bytes(b"\0binary\xff")
    right = commit("East", renamed)
    (tree / path).write_bytes("서쪽\r\n동쪽\r\nBay".encode())
    head = commit("Resolve", left, right)
    git("update-ref", "HEAD", head, tip)
    (tree / path).write_bytes(b"Index-only\n")
    git("add", "--", path)
    (tree / path).write_bytes(b"Disk-only\n")
    (tree / "Not committed.txt").write_bytes(b"Untracked\n")

    projected, expected, cases, denied = [], [], [], []

    def read(source, anchor, action):
        reply = worker(qa, source, {"Revision": dict(anchor=anchor, action=action)})
        data = reply["Ok"]
        assert data["anchor"] == anchor and data["action"] == action
        assert data["snapshot"] == anchor["snapshot"] and set(data["body"]) == {action}
        return data["body"][action]

    def compare(name, source, page, sha):
        assert sha in [row["sha"] for row in page["commits"]]
        anchor = {key: page[key] for key in ("repo", "identity", "scope", "offset", "snapshot", "head", "branch")}
        anchor["selection"] = sha
        rows, counts = oracle(git, sha)
        # Exact equality excludes extra fields such as a borrowed patch or message.
        assert read(source, anchor, "Paths") == rows, name
        details = read(source, anchor, "Details")
        assert all(details[key] == rows[key] for key in rows)
        assert not any(marker in details["patch"] for marker in ("Disk-only", "Index-only", "Untracked"))
        projected.append(dict(files=details["files"], patch=details["patch"]))
        expected.append(counts)
        cases.append(dict(name=name, rows=rows, counts=counts))
        return anchor

    def refuse(label, source, anchor):
        reply = worker(qa, source, {"Revision": dict(anchor=anchor, action="Paths")})
        assert set(reply) == {"Err"} and 0 < len(reply["Err"]) < 512, label
        assert not any(text in reply["Err"] for text in (qa.root.name, "fatal:", "SG_SENTINEL"))
        denied.append(label)

    folder = {"Folder": str(tree)}

    def member():
        checkout, = worker(qa, folder, {"Family": {"boundary": None}})["Ok"]
        assert checkout["main"] and checkout["member_id"]
        source = {"Member": dict(id=7, checkout=checkout, boundary=None)}
        page = worker(qa, source, {"Read": dict(identity=checkout["identity"],
                      request=dict(repo=7, scope="HEAD", offset=0, mode="page", snapshot=None))})["Ok"]
        assert page["identity"] == checkout["identity"] and page["head"] == head
        return source, page

    with qa.protect(tree, "single-row primary"):
        repo, = qa.probe("grant", tree)
        page = qa.probe("head", tree, request(repo))
        tail = qa.probe("last", tree, request(repo, offset=1000, snapshot=page["snapshot"], mode="window"))
        ref = qa.probe("remote", tree, request(repo, scope=remote))
        assert page["head"] == ref["head"] == head and ref["commits"][0]["sha"] == other
        merge = compare("merge", folder, page, head)
        assert cases[-1]["rows"]["parents"] == [left, right]
        assert len(cases[-1]["rows"]["files"]) == 3
        assert cases[-1]["counts"].count(dict(added=None, removed=None)) == 1
        compare("rename", folder, page, renamed)
        assert sorted(item["status"] for item in cases[-1]["rows"]["files"]) == ["A", "D"]
        compare("root", folder, tail, root)
        assert cases[-1]["rows"]["parents"] == []
        compare("empty tracking commit", folder, ref, other)
        assert cases[-1]["rows"]["files"] == []
        source, registered = member()
        chosen = compare("member", source, registered, head)
        # Manager Practice already owns Details for a bounded member.
        # It must not inherit the new ordinary member projection.
        boundary = Path(source["Member"]["checkout"]["path"]).parent
        bounded = {"Member": dict(source["Member"], boundary=str(boundary))}
        assert read(bounded, chosen, "Details")["sha"] == head
        reject_protocol(qa, bounded, {"Revision": dict(anchor=chosen, action="Paths")})
        denied.append("bounded member")
        for label, update in (
            ("snapshot", dict(snapshot="f" * 64)), ("offset", dict(offset=1)),
            ("outside page", dict(selection=root)), ("outside scope", dict(selection=other)),
            ("wrong scope", dict(scope=remote)), ("short object name", dict(selection=head[:8])),
            ("different checkout", dict(identity="a" * 64)), ("wrong branch", dict(branch="other")),
        ):
            refuse(label, folder, {**merge, **update})
        refuse("wrong member", source, dict(chosen, repo=0))
        for op in [
            {"Statistics": dict(anchor=chosen, parent=1, parents=[left, right])},
            {"Patch": dict(anchor=chosen, nonce="native", ticket="row", row=0, parent=1, format="raw")},
            {"Follow": dict(rows=[chosen], action="Files")},
            {"Revision": dict(anchor=chosen, action={"Paths": {"path": path}})},
        ]:
            reject_protocol(qa, source, op)
            denied.append(next(iter(op)))

    # Identical names, refs, object IDs and working versions in a new directory.
    # Prove the replacement itself works before testing both obsolete grants.
    previous = tree.rename(qa.root / "Previous")
    shutil.copytree(previous, tree)
    with qa.protect(previous, "original"), qa.protect(tree, "replacement"):
        new_source, fresh = member()
        assert fresh["identity"] != chosen["identity"]
        compare("replacement", new_source, fresh, head)
        refuse("same-tip standalone replacement", folder, merge)
        refuse("same-tip member replacement", source, chosen)

    actual = subprocess.run(["node", "-e", COUNTS], cwd=practice.HERE / "web",
                            input=json.dumps(projected).encode(), capture_output=True, check=True, timeout=30)
    assert json.loads(actual.stdout) == expected
    result = dict(binary=hashlib.sha256(binary.read_bytes()).hexdigest(), platform=sys.platform,
                  cases=cases, denied=denied, unchanged=qa.unchanged)
    (qa.root / "single-files.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {len(cases)} single-row comparisons, Git patch counts, {len(denied)} refusals and unchanged files.")


if __name__ == "__main__":
    if not __debug__ or sys.platform not in ("darwin", "win32"):
        raise SystemExit("Use macOS or Windows and enable assertions.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
