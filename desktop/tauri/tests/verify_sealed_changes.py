"""Check the packaged Work Changes reader on two fresh, independent checkouts.

Run python3 -I -B tests/verify_sealed_changes.py from desktop/tauri.
Only the independent oracle runs Git, and only on the original sealed pair.
"""

import errno
import hashlib
import json
import os
from pathlib import Path
import stat
import sys

TAURI = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TAURI))
import practice
import sealed_changes as app

# Keep the standalone example's Git oracle and byte-level checks identical.
SAMPLE = TAURI / "changes-practice"
sys.path[:0] = [str(SAMPLE / "tests"), str(SAMPLE)]
import oracle
import sample
import verify as controls


NAMES = ("Harbor", "Meadow")


def fresh_pair(seen):
    root, env = app.setup()
    run = root.parent
    assert root.name == "checkout-root" and run.name.startswith("work-changes-")
    assert practice.external_path(root) == root and root.is_relative_to(practice.dogfood_root())
    assert Path(env["HOME"]) == run / "home"
    for folder in (run, root, run / "home", *(root / name for name in NAMES)):
        info = folder.lstat()
        assert stat.S_ISDIR(info.st_mode) and not practice.redirected(info)
        if os.name == "posix":
            assert info.st_uid == os.getuid() and not info.st_mode & 0o077
        identity = (info.st_dev, info.st_ino)
        assert identity not in seen, "sample directory reused"
        seen.add(identity)

    before = controls.fingerprint(root, fresh=True)
    expected = {f"checkout-root/{name}/{path}": hashlib.sha256(data).digest()
                for path, data in sample.files().items() for name in NAMES}
    assert {path: data[-1] for path, data in before.items() if data[-1] is not None} == expected
    proof = app.issue(root, env)
    assert isinstance(proof, bytes) and len(proof) == 64 and proof[:32] != proof[32:]
    assert controls.fingerprint(root) == before, "issuing a proof changed a checkout"
    return root, env, proof


def refused(root, label, operation):
    # A crash, timeout, invalid CLI invocation or partial result cannot count as refusal.
    with controls.unchanged(root, label):
        try:
            operation()
        except app.NativeRefusal:
            return
        raise AssertionError((label, "accepted invalid Work Changes evidence"))


def check_git(root, env, proof):
    git = practice.git_executable(os.environ.get("PATH", "") if practice.WINDOWS else "/usr/bin")
    isolated = dict(env, PATH=str(git.parent) + os.pathsep + env["PATH"])
    with controls.unchanged(root, "two captures and Git oracle"):
        pair = app.capture(root, env, proof)
        assert set(pair) == set(NAMES) and pair == app.capture(root, env, proof)
        assert pair["Harbor"]["head"] == pair["Meadow"]["head"] == oracle.HEAD
        for name in NAMES:
            controls.check_report(pair[name])
            assert oracle.verify(root / name, isolated, git, pair[name]) == {"rows": 8, "patches": 9}
        assert proof == app.issue(root, env)


def same_bytes(root, relative):
    path = root / relative
    info = path.lstat()
    held = path.rename(root.parent / "held")
    if stat.S_ISREG(info.st_mode):
        with path.open("xb") as stream:
            stream.write(held.read_bytes())
        os.utime(path, ns=(info.st_atime_ns, info.st_mtime_ns))
    else:
        assert stat.S_ISDIR(info.st_mode)
        path.mkdir(mode=0o700)
        sample.materialize(path)
    assert not path.samefile(held)


def outside_admin(tree):
    (tree / ".git").rename(tree.parents[1] / "held")
    (tree / ".git").write_bytes(b"gitdir: ../../held\n")


def outside_link(tree):
    path = tree / "mixed.txt"
    path.rename(tree.parents[1] / "held")
    try:
        path.symlink_to(Path("../..") / "held")
    except OSError as error:
        if getattr(error, "winerror", None) == 1314 or error.errno in (errno.EPERM, errno.ENOTSUP):
            return False
        raise
    return True


def verify():
    seen = set()
    stale = []

    def stale_proof(root, env, proof, label):
        refused(root, label, lambda: app.capture(root, env, proof))
        stale.append(label)

    root, env, original = fresh_pair(seen)
    check_git(root, env, original)
    # Same HEAD, same index and same files cannot authorize the other slot or run.
    stale_proof(root, env, original[32:] + original[:32], "swapped")
    stale_proof(root, env, original[:32] * 2, "duplicate")
    root, env, proof = fresh_pair(seen)
    assert original != proof
    stale_proof(root, env, original, "other launch")

    for relative in ("Harbor/mixed.txt", "Meadow"):
        root, env, proof = fresh_pair(seen)
        same_bytes(root, relative)
        stale_proof(root, env, proof, "same bytes " + relative)
        with controls.unchanged(root, "new identity"):
            renewed = app.issue(root, env)
            assert renewed != proof
            pair = app.capture(root, env, renewed)
            for name in NAMES:
                controls.check_report(pair[name])

    files = sample.files()
    mixed = files["mixed.txt"].replace(b"A2", b"A3")
    index = files[".git/index"]
    damaged = index[:-1] + bytes([index[-1] ^ 1])
    cases = (
        ("same-size MM", lambda t: controls.replace_bytes(t / "mixed.txt", mixed)),
        ("index checksum", lambda t: controls.replace_bytes(t / ".git/index", damaged)),
        ("ref drift", lambda t: controls.replace_bytes(t / ".git/refs/heads/main", b"1" * 40 + b"\n")),
        ("symbolic HEAD", lambda t: (t / ".git/HEAD").write_bytes(b"ref: refs/heads/other\n")),
        ("config", lambda t: (t / ".git/config").write_bytes(sample.CONFIG + b"\tautocrlf = true\n")),
        ("untracked", lambda t: (t / oracle.NOTE).write_bytes(b"different\n")),
        ("missing", lambda t: (t / "clean.txt").rename(t.parents[1] / "held")),
        ("unexpected", lambda t: (t / "extra.txt").touch(exist_ok=False)),
        ("hardlink", lambda t: os.link(t / "mixed.txt", t.parents[1] / "held")),
        ("outside gitfile", outside_admin),
        ("symlink", outside_link),
    )
    skipped = []
    for i, (label, change) in enumerate(cases):
        root, env, proof = fresh_pair(seen)
        if change(root / NAMES[i % 2]) is False:
            assert label == "symlink"
            skipped.append(label)
            continue
        stale_proof(root, env, proof, label)
        refused(root, label + " new proof", lambda: app.issue(root, env))

    denied = len(cases) - len(skipped)
    print(json.dumps(dict(git_checkouts=2, rows_per_checkout=8, patches_per_checkout=9,
                          stale_refused=len(stale), issue_refused=denied, skipped=skipped,
                          fingerprints_unchanged=True)))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 1 or sys.platform not in ("darwin", "win32"):
        raise SystemExit("Run on macOS or Windows with assertions enabled and no arguments.")
    if sys.version_info < ((3, 13) if practice.WINDOWS else (3, 9)):
        raise SystemExit("Use Python 3.13+ on Windows or 3.9+ on macOS.")
    if os.name == "posix":
        os.umask(0o077)
    verify()
