"""Check the packaged revision worker against Git, with no GUI or live folders."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from verify_reader import Checks, practice, request


def verify():
    qa = Checks(practice.APP)
    tree = qa.root / "Line origins"
    tree.mkdir(mode=0o700)

    def git(*args):
        return qa.git(tree, "-c", "user.name=Route Keeper", "-c", "user.email=reader@example.invalid",
                      "-c", "core.autocrlf=false", *args)

    git("init", "--template=", "-q", "--initial-branch=main", "--object-format=sha1")
    old = "안내 기록.txt"
    new = "Coast route.txt"
    (tree / old).write_bytes("North\r\n길\r\nrepeat\r\nrepeat\r\nSouth".encode())
    git("add", "--", old)
    git("commit", "-qm", "First route")
    first = git("rev-parse", "HEAD")
    git("mv", old, new)
    git("commit", "-qm", "Rename")
    renamed = git("rev-parse", "HEAD")
    (tree / new).write_bytes("North\r\n길\r\nChange\r\nrepeat\r\nSouth".encode())
    git("add", "--", new)
    git("commit", "-qm", "Update route")
    latest = git("rev-parse", "HEAD")
    (tree / new).write_bytes(b"index only\n")
    git("add", "--", new)
    (tree / new).write_bytes(b"disk only\n")
    # A private pipe fixture exercises the installed binary. Only the GUI
    # tests establish that a renderer cannot provide a path, anchor or token.
    evidence = {}
    traces = {}

    with qa.protect(tree, "committed blame"):
        repo, = qa.probe("grant", tree)
        page = qa.probe("first page", tree, request(repo))
        assert [c["sha"] for c in page["commits"]] == [latest, renamed, first]
        anchor = dict(repo=0, identity=repo["identity"], scope="HEAD", offset=0,
                      snapshot=page["snapshot"], branch=page["branch"], head=page["head"])

        def worker(source, operation):
            with tempfile.TemporaryDirectory(dir=qa.root) as tmp:
                env = practice.isolated(tmp)
                env.pop("GIT_CONFIG_GLOBAL")
                env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
                           GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
                process = subprocess.run([qa.binary, "--worker"], input=json.dumps([source, operation]).encode(),
                                         cwd=tmp, env=env, capture_output=True, timeout=60)
            assert process.returncode == 0 and not process.stderr
            return json.loads(process.stdout)

        def read(sha, action, reject=False, **changes):
            ref = dict(anchor, selection=sha, **changes)
            reply = worker({"Folder": str(tree)}, {"Revision": {"anchor": ref, "action": action}})
            if reject:
                assert set(reply) == {"Err"} and qa.root.name not in reply["Err"]
                return None
            assert set(reply) == {"Ok"}, reply.get("Err")
            data = reply["Ok"]
            assert data["anchor"] == ref and data["action"] == action
            return data["body"]

        for sha in [first, renamed, latest]:
            entry, = read(sha, {"Tree": ""})["Files"]["entries"]
            token = entry["token"]
            path = bytes.fromhex(token).decode()
            blob = read(sha, {"Blob": token})["Files"]
            assert blob["blame_available"] is True
            actual = blob["text"].split("\n")
            assert len(actual) == 5
            oracle = git("blame", "--line-porcelain", "--root", "--no-textconv", sha, "--", path)
            headers = [record.split() for record in oracle.split("\n")
                       if len(record.split(" ", 1)[0]) == 40 and record[:40].isalnum()]
            assert len(headers) == len(actual)
            for first_line, last in [(1, 5), (2, 4)]:
                bounds = None if first_line == 1 else dict(first=first_line, last=last)
                action = {"Blame": {"token": token, "range": bounds}}
                result = read(sha, action)["Blame"]["result"]
                rows = result["lines"]
                assert len(rows) == last - first_line + 1
                for number, row in enumerate(rows, first_line):
                    revision, source, destination = headers[number - 1][:3]
                    assert row["line"] == int(destination) == number
                    assert row["revision"] == revision and row["origin_line"] == int(source)
                    assert row["text"] == actual[number - 1] and row["author"] == "Route Keeper"
                evidence[sha[:12] + "-" + str(first_line)] = len(rows)

        read(latest, {"Blame": {"token": token, "range": dict(first=1, last=6)}}, reject=True)
        read(latest, action, reject=True, snapshot="d" * 64)
        read(latest, action, reject=True, identity="e" * 64)
        read("0" * 40, action, reject=True)
        read(latest, {"Blame": {"token": old.encode().hex(), "range": None}}, reject=True)

        # A private example library reproduces the bounded Manager Practice
        # grant. The same folder without that grant must remain ineligible.
        source = {"Folder": str(tree)}
        bound = str(qa.root)
        member, = worker(source, {"Family": {"boundary": bound}})["Ok"]
        sample = {"Member": dict(id=0, checkout=member, boundary=bound)}
        observed, = worker(sample, "Catalog")["Ok"]
        history = worker(sample, {"Read": dict(identity=observed["identity"],
            request=dict(repo=0, scope="HEAD", snapshot=None, offset=0, mode="page"))})["Ok"]
        scope = dict(anchor, identity=observed["identity"], snapshot=history["snapshot"])
        for sha in (first, renamed, latest):
            ref = dict(scope, selection=sha)
            entry, = read(sha, {"Tree": ""})["Files"]["entries"]
            code = entry["token"]
            path = bytes.fromhex(code).decode()
            text = git("show", sha + ":" + path)
            preview = worker(sample, {"Revision": dict(anchor=ref, action={"Blob": code})})
            assert preview["Ok"]["body"]["Files"]["trace_available"] is True
            assert read(sha, {"Blob": code})["Files"]["trace_available"] is False
            for start, end in [(2, 4), (3, 3)]:
                bounds = dict(first=start, last=end)
                trace = {"Trace": dict(token=code, range=bounds)}
                op = {"Revision": dict(anchor=ref, action=trace)}
                result = worker(sample, op)["Ok"]["body"]["Trace"]
                assert result["available"] and result["selection"] == sha and result["range"] == bounds
                assert result["total_lines"] == 5 and bytes(result["text_sha256"]) == hashlib.sha256(text.encode()).digest()
                assert result["boundary"] == ("root_commit" if sha == first else "path_introduction")
                oracle = git("log", "--no-patch", "--no-renames", "--format=%H %P",
                             "-L", f"{start},{end}:{path}", sha)
                rows = [line.split() for line in oracle.splitlines()]
                assert result["changes"] == [dict(revision=row[0], parent=row[1] if len(row) > 1 else None)
                                             for row in rows]
                traces[f"{sha[:12]}-{start}"] = rows
        read(latest, trace, reject=True)
        ordinary = {"Member": dict(id=0, checkout=member, boundary=None)}
        assert set(worker(ordinary, op)) == {"Err"}
        for invalid in [dict(ref, snapshot="d" * 64), dict(ref, identity="e" * 64), dict(ref, selection="0" * 40)]:
            assert set(worker(sample, {"Revision": dict(anchor=invalid, action=trace)})) == {"Err"}
        for incorrect in [dict(token=code, range=dict(first=1, last=6)), dict(token=old.encode().hex(), range=bounds)]:
            assert set(worker(sample, {"Revision": dict(anchor=ref, action={"Trace": incorrect})})) == {"Err"}
    # A linked checkout still has Files. It must not get a control that
    # will fail and replace an otherwise readable committed preview.
    linked = qa.root / "Linked route"
    git("worktree", "add", "-q", "-b", "review", str(linked))
    with qa.protect(tree, "primary admin"), qa.protect(linked, "linked checkout"):
        entries = worker({"Folder": str(tree)}, {"Family": {"boundary": None}})["Ok"]
        checkout, = [item for item in entries if not item["main"]]
        grant = {"Member": dict(id=7, checkout=checkout, boundary=None)}
        observed, = worker(grant, "Catalog")["Ok"]
        current = worker(grant, {"Read": dict(identity=observed["identity"],
            request=dict(repo=7, scope="HEAD", snapshot=None, offset=0, mode="page"))})["Ok"]
        ref = dict(repo=7, identity=observed["identity"], scope="HEAD", offset=0,
                   snapshot=current["snapshot"], branch=current["branch"], head=latest, selection=latest)
        preview = worker(grant, {"Revision": dict(anchor=ref, action={"Blob": token})})
        blob = preview["Ok"]["body"]["Files"]
        assert blob["blame_available"] is False and "Change" in blob["text"]
        assert set(worker(grant, {"Revision": dict(anchor=ref, action=action)})) == {"Err"}
        bounded_link = {"Member": dict(id=7, checkout=checkout, boundary=str(qa.root))}
        assert set(worker(bounded_link, {"Revision": dict(anchor=ref, action=trace)})) == {"Err"}
    result = dict(binary=hashlib.sha256(qa.binary.read_bytes()).hexdigest(), positive=evidence,
                  refusals=6, trace=traces, trace_refusals=8, linkedBlocked=True, unchanged=qa.unchanged)
    (qa.root / "attribution.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified three revisions, six attribution reads, six traces, 14 refusals and unchanged Git state.")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Use Python with assertions enabled.")
    os.umask(0o077)
    verify()
