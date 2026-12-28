"""Check packaged Workspace Changes against damaged SHA-1 and SHA-256 indexes.

Run python3 -I -B desktop/tauri/tests/verify_index_checksum.py --binary <executable>.
All Git data and HOME directories belong to the disposable Workspace fixture.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_workspace_changes import Checks, LIST, diff, member, practice, rows, selection


def fixture(qa, algorithm, staged):
    label = algorithm + (" mixed" if staged else " working")
    tree = qa.repos / label
    tree.mkdir()
    qa.git(tree, "init", "-q", "--initial-branch=main", "--template=",
           "--object-format=" + algorithm)
    path = tree / "file"
    index = tree / ".git/index"
    path.write_bytes(b"old\n" if staged else b"base\n")
    qa.git(tree, "add", "--", "file")
    qa.git(tree, "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
           "commit", "-qm", "Initial")

    # Separate mtimes even on a coarse clock. A racy timestamp would make
    # Git read the blob again and mask the stale stat-cache regression.
    path.write_bytes(b"base\n")
    os.utime(path, (1_600_000_000, 1_600_000_000))
    qa.git(tree, "add", "--", "file")
    qa.git(tree, "update-index", "--index-version=2", "--force-write-index")
    valid = index.read_bytes()
    width = hashlib.new(algorithm).digest_size
    assert valid[:12] == b"DIRC\0\0\0\2\0\0\0\1"
    oid = valid[52:52 + width]
    assert oid.hex() == qa.git(tree, "rev-parse", ":file").decode().strip()
    assert any(valid[-width:])
    assert hashlib.new(algorithm, valid[:-width]).digest() == valid[-width:]

    # Use Git's own encoding of the current stat fields, including the
    # platform-specific timestamp precision. Keep the old blob and trailer.
    path.write_bytes(b"edit\n")
    os.utime(path, (1_600_000_060, 1_600_000_060))
    qa.git(tree, "add", "--", "file")
    edited = index.read_bytes()
    assert edited[:12] == valid[:12] and edited[52:52 + width] != oid
    stale = valid[:12] + edited[12:52] + valid[52:]
    assert stale != valid and stale[52:] == valid[52:]
    index.write_bytes(valid)
    return tree, valid, stale


def verify_format(qa, algorithm, staged):
    tree, valid, stale = fixture(qa, algorithm, staged)
    label = tree.name
    index = tree / ".git/index"
    path = tree / "file"
    checkout = qa.grant(label + " grant", tree)
    pin = member(checkout)
    page = qa.call(label + " list", pin)
    assert rows(page) == [("MM" if staged else " M", "file", None)]
    assert "-base\n+edit\n" in qa.patch(label + " working diff", checkout, page, "file", "unstaged")
    requests = {"list": LIST, "working diff": diff(page, "file", "unstaged")}
    if staged:
        patch = qa.patch(label + " staged diff", checkout, page, "file", "staged")
        assert "-old\n+base\n" in patch
        review = selection(page, [0])
        answer = qa.call(label + " staged review", pin, review)
        assert answer["kind"] == "staged" and answer["patches"] == [patch]
        requests.update({"staged diff": diff(page, "file", "staged"), "staged review": review})

    width = hashlib.new(algorithm).digest_size
    for case, damaged in (
        ("stale stat", stale),
        ("trailer bit", valid[:-1] + bytes([valid[-1] ^ 1])),
        ("skipHash", valid[:-width] + bytes(width)),
    ):
        assert hashlib.new(algorithm, damaged[:-width]).digest() != damaged[-width:]
        index.write_bytes(damaged)
        assert index.stat().st_mtime_ns > path.stat().st_mtime_ns
        assert qa.git(tree, "show", ":file") == b"base\n"
        assert path.read_bytes() == b"edit\n" and index.read_bytes() == damaged
        # A stale diff token alone can be rejected by snapshot comparison.
        # A fresh list has no token and must independently refuse the index.
        for name, operation in requests.items():
            qa.call(f"{label} {case} {name}", pin, operation, reject=True)
    index.write_bytes(valid)
    assert qa.call(label + " restored", pin) == page


def verify(binary):
    qa = Checks(binary, apple=False)
    for algorithm in ("sha1", "sha256"):
        for staged in (False, True):
            verify_format(qa, algorithm, staged)
    report = dict(executable_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  git=qa.git(qa.home, "--version").decode().strip(), cases=qa.cases)
    with (qa.base / "evidence.json").open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2)
    refused = sum(case["rejected"] for case in qa.cases.values())
    print(f"{len(qa.cases)} packaged worker probes, {refused} index refusals, "
          "all fingerprints unchanged.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS and enable assertions to run this check.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
