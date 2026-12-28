"""Compare packaged patch bytes and line counts with Git in private local checkouts.

The native chooser never runs. The webview control and one-shot cancellation
are exercised separately by verify_organizer.py.
"""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice


def verify():
    qa = Checks(practice.APP)
    git = practice.git_executable(qa.env["PATH"])
    identity = ["-c", "user.name=Patch Example", "-c", "user.email=patch@example.invalid"]

    def base(name, directory=qa.root):
        folder = directory / name
        folder.mkdir(mode=0o700)
        qa.git(folder, "init", "-q", "--template=", "-b", "main", "--object-format=sha1")
        (folder / "map").write_bytes(b"first\n")
        qa.git(folder, "add", "map")
        qa.git(folder, *identity, "commit", "-qm", "Start")
        return folder

    def worker(source, operation, denied=False, bad_grant=False):
        with tempfile.TemporaryDirectory(dir=qa.root) as tmp:
            env = practice.isolated(tmp)
            env.pop("GIT_CONFIG_GLOBAL")
            env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
                       GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
            proc = subprocess.run([qa.binary, "--worker"], input=json.dumps([source, operation]).encode(),
                                  cwd=tmp, env=env, timeout=60, capture_output=True)
        if bad_grant:
            # An inconsistent native envelope is rejected before opening
            # any reader, so the child has no response object to emit.
            assert proc.returncode == 1 and not proc.stdout
            assert proc.stderr == b"The isolated history reader could not complete this request.\n"
            return
        assert proc.returncode == 0 and not proc.stderr
        reply = json.loads(proc.stdout)
        if denied:
            assert set(reply) == {"Err"} and qa.root.name not in reply["Err"]
        else:
            assert set(reply) == {"Ok"}, reply.get("Err")
            return reply["Ok"]

    boundary = qa.root / "organizer" / "v1" / "practice-check-patch" / "repos"
    boundary.mkdir(mode=0o700, parents=True)
    tree = base("Patch source", boundary)
    parent = qa.git(tree, "rev-parse", "HEAD")
    (tree / "map").write_bytes("한글 route\n".encode())
    (tree / "binary").write_bytes(b"\0\xff\x01")
    qa.git(tree, "add", "map", "binary")
    qa.git(tree, *identity, "commit", "-qm", "Route <one>")
    head = qa.git(tree, "rev-parse", "HEAD")
    expected = qa.git(tree, "rev-parse", "HEAD^{tree}")
    (tree / "map").write_bytes(b"staged\n")
    qa.git(tree, "add", "map")
    (tree / "map").write_bytes(b"working\n")
    proofs = {}
    with qa.protect(tree, "export"):
        checkout, = worker({"Folder": str(tree)}, {"Family": {"boundary": str(boundary)}})
        grant = {"Member": dict(id=5, checkout=checkout, boundary=str(boundary))}
        identity_key = checkout["identity"]
        page = worker(grant, {"Read": dict(identity=identity_key,
                      request=dict(repo=5, scope="HEAD", snapshot=None, offset=0, mode="page"))})
        anchor = dict(repo=5, identity=identity_key, scope="HEAD", offset=0, selection=head,
                      snapshot=page["snapshot"], branch="main", head=head)
        plan = dict(anchor=anchor, nonce="native", ticket="row", row=0, parent=None)
        stats = dict(anchor=anchor, parents=[parent], parent=None)
        # Keep the same valid row and checkout. An ordinary grant, arbitrary
        # containing folder or sibling practice area cannot request a patch.
        for rejected in [None, str(qa.root), str(boundary.parents[1] / "practice-v1" / "repos")]:
            other = {"Member": dict(grant["Member"], boundary=rejected)}
            worker(other, {"Patch": dict(plan, format="raw")}, bad_grant=True)
            worker(other, {"Statistics": stats}, bad_grant=True)

        table = worker(grant, {"Statistics": stats})["result"]
        assert (table["commit"], table["parent"], table["parent_count"]) == (head, parent, 1)
        assert [(row["label"], row["added"], row["removed"]) for row in table["rows"]] == [
            ("binary", None, None), ("map", 1, 1)]
        for wrong in [dict(parent=1), dict(parents=[]), dict(parents=[head])]:
            worker(grant, {"Statistics": {**stats, **wrong}}, denied=True)
        for mode in ["raw", "email"]:
            body = worker(grant, {"Patch": dict(plan, format=mode)})
            artifact = body["artifact"]
            data = bytes(artifact["bytes"])
            assert artifact["commit"] == head and artifact["parent"] == parent and artifact["format"] == mode
            assert artifact["sha256"] == hashlib.sha256(data).hexdigest()
            assert b"+staged" not in data and b"+working" not in data
            target = base(mode)
            apply = [git, *identity, "apply", "--index"]
            subprocess.run([*apply, "--check", "-"], input=data, cwd=target, env=qa.env, check=True, timeout=60)
            command = apply if mode == "raw" else [git, *identity, "am", "-q"]
            subprocess.run([*command, "-"], input=data, cwd=target, env=qa.env, check=True, timeout=60)
            assert qa.git(target, "write-tree") == expected
            if mode == "email":
                assert qa.git(target, "show", "-s", "--format=%s", "HEAD") == "Route <one>"
            proofs[mode] = dict(sha256=artifact["sha256"], size=len(data), tree=expected)

        for changed in [dict(snapshot="f" * 64), dict(selection="a" * 40)]:
            worker(grant, {"Patch": dict(plan, format="raw", anchor={**anchor, **changed})}, denied=True)
            worker(grant, {"Statistics": dict(stats, anchor={**anchor, **changed})}, denied=True)
        fake = {**anchor, "identity": "0" * 64}
        worker(grant, {"Patch": dict(plan, format="raw", anchor=fake)}, bad_grant=True)
        worker(grant, {"Statistics": dict(stats, anchor=fake)}, bad_grant=True)
        worker(grant, {"Patch": dict(plan, format="raw", parent=2)}, denied=True)
    qa.git(tree, *identity, "commit", "-qm", "Move the branch")
    with qa.protect(tree, "head moved"):
        worker(grant, {"Patch": dict(plan, format="raw")}, denied=True)
        worker(grant, {"Statistics": stats}, denied=True)
    result = dict(binary=hashlib.sha256(qa.binary.read_bytes()).hexdigest(),
                  patches=proofs, refusals=8, statistics=table, statistics_refusals=10, unchanged=qa.unchanged)
    (qa.root / "patch.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified raw and email patches, exact trees, eight export and ten statistics refusals, and unchanged Git state.")


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__:
        raise SystemExit("Use macOS with Python assertions enabled.")
    os.umask(0o077)
    verify()
