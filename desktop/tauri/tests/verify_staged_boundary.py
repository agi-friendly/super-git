"""Check the packaged reader's status boundary with a real, dirty checkout.

Run python3 -I -B tests/verify_staged_boundary.py from desktop/tauri
(py -3 -I -B on Windows). Only fixture setup stages files.

The log probe must reject private index requests on both hosts. The
dedicated macOS worker sees the on-disk edits even with no staged delta.
Windows must refuse until a separate working-status proof exists.
This check never runs or grants access to a staged-only adapter.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice


FAILED = "The isolated history reader could not complete this request."
LIST = {"Changes": {"request": {"kind": "list"}}}


def worker(qa, source, operation, *, workspace=False):
    with tempfile.TemporaryDirectory(dir=qa.root) as tmp:
        env = practice.isolated(tmp)
        env.pop("GIT_CONFIG_GLOBAL")
        env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
                   GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
        if workspace:
            env.update(HOME=str(qa.home), SG_CHANGES_MODE="fixture")
        mode = "--worktree-reader" if workspace else "--worker"
        proc = subprocess.run([qa.binary, mode], input=json.dumps([source, operation]).encode(),
                              cwd=tmp, env=env, capture_output=True, timeout=60)
    if workspace and practice.WINDOWS:
        # Even a valid member is ineligible. A crash, an empty list or an
        # unrelated Git error would not establish that the gate is closed.
        assert proc.returncode == 1 and not proc.stdout and proc.stderr.strip() == FAILED.encode()
        return None
    assert proc.returncode == 0 and not proc.stderr
    return json.loads(proc.stdout)


def native_target(qa, tree):
    checkout, = worker(qa, {"Folder": str(tree)}, {"Family": {"boundary": None}})["Ok"]
    source = {"Member": dict(id=0, checkout=checkout, boundary=None)}
    pin, = worker(qa, source, "Catalog")["Ok"]
    assert checkout["main"] and pin["available"] and pin["identity"] == checkout["identity"]
    assert pin["branch"] == "main" and pin["head"] == qa.git(tree, "rev-parse", "HEAD")
    assert not {"changes", "working", "staged", "clean"}.intersection(pin)
    # Preserve the opened path spelling and member generation. Only the
    # verified catalog supplies the live tip and optional branch.
    target = {key: checkout[key] for key in ("path", "git_dir", "family", "instance", "member_id")}
    assert all(target.values())
    target.update(head=pin["head"], branch=pin["branch"])
    return source, target


def verify(binary):
    qa = Checks(binary)
    tree = qa.root / "Staged boundary"
    tree.mkdir(mode=0o700)
    path = tree / "route.txt"

    def git(*args):
        return qa.git(tree, "-c", "core.autocrlf=false", *args)

    git("init", "-q", "--template=", "--initial-branch=main", "--object-format=sha1")
    path.write_bytes(b"base\n")
    git("add", "--", path.name)
    git("-c", "user.name=Reader", "-c", "user.email=reader@example.invalid", "commit", "-qm", "Base")
    path.write_bytes(b"working only\n")
    evidence = {}
    for label, expected in [("empty index delta", " M"), ("mixed versions", "MM")]:
        if expected == "MM":
            path.write_bytes(b"index only\n")
            git("add", "--", path.name)
            path.write_bytes(b"working only\n")
        with qa.protect(tree, label):
            assert git("status", "--porcelain=v1", "-z") == expected + " route.txt\0"
            old, new = git("rev-parse", "HEAD:route.txt", ":route.txt").splitlines()
            assert (old == new) == (expected == " M")
            source, target = native_target(qa, tree)
            visible, = qa.probe(label + " log catalog", tree)
            assert visible["available"] and visible["head"] == target["head"]
            assert not {"changes", "working", "staged", "clean"}.intersection(visible)
            qa.probe(label + " native list", tree, dict(op="list", target=target), reject=True)
            if old != new:
                row = dict(path=path.name, original=None, old_mode="100644", new_mode="100644",
                           old_oid=old, new_oid=new, code="M")
                # No public operation grants a generation for this private ABI.
                patch = dict(op="patch", target=target, row=row, generation="sha256:" + "0" * 64)
                qa.probe(label + " native patch", tree, patch, reject=True)
            assert worker(qa, source, LIST) == {"Err": FAILED}
            view = worker(qa, source, LIST, workspace=True)
            if not practice.WINDOWS:
                page = view["Ok"]
                assert page["kind"] == "list" and page["head"] == target["head"]
                row, = page["rows"]
                assert row["path"] == path.name and row["index"] + row["worktree"] == expected
            evidence[label] = dict(staged=old != new, git_status=expected,
                                   working="unavailable" if practice.WINDOWS else "verified dirty")
    report = dict(binary=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  platform=sys.platform, cases=evidence, log_probes=qa.cases, unchanged=qa.unchanged)
    (qa.root / "status-boundary.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified empty and mixed index deltas, isolated status grants and unchanged Git files.")


if __name__ == "__main__":
    if not __debug__ or sys.platform not in ("darwin", "win32"):
        raise SystemExit("Use macOS or Windows and enable assertions.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
