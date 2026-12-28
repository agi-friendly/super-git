"""Exercise the native Changes reader without starting Git or a webview.

Run python3 -I -B tests/verify.py from changes-practice after packaging.
Each case keeps its own new sample. No path or credential is accepted.
"""

from contextlib import contextmanager
import errno
import hashlib
import os
from pathlib import Path
import stat
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import launcher
import sample


def fingerprint(root, *, fresh=False):
    # Include any displaced file or admin directory, without following links.
    pending = [root]
    held = root.parent / "held"
    if os.path.lexists(held):
        assert not fresh
        pending.append(held)
    result = {}
    while pending:
        path = pending.pop()
        info = path.lstat()
        attributes = getattr(info, "st_file_attributes", 0)
        digest = None
        if stat.S_ISLNK(info.st_mode):
            assert not fresh
            digest = os.readlink(path)
        else:
            assert not attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
            if stat.S_ISDIR(info.st_mode):
                pending.extend(path.iterdir())
            else:
                assert stat.S_ISREG(info.st_mode) and info.st_size <= 65536
                assert not fresh or info.st_nlink == 1
                digest = hashlib.sha256(path.read_bytes()).digest()
        result[path.relative_to(root.parent).as_posix()] = (
            info.st_dev, info.st_ino, info.st_mode, info.st_nlink, info.st_size,
            info.st_mtime_ns, attributes, digest,
        )
    return result


@contextmanager
def unchanged(root, label):
    before = fingerprint(root)
    try:
        yield
    finally:
        assert fingerprint(root) == before, (label, "reader changed the sample")


def fresh_sample(seen):
    root, env = launcher.setup()
    assert root.is_absolute() and root.name == "checkout"
    assert root.parent.name.startswith("changes-sample-")
    assert not root.resolve(strict=True).is_relative_to(Path(__file__).resolve().parents[4])
    info = root.parent.lstat()
    assert stat.S_ISDIR(info.st_mode)
    assert not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    if os.name == "posix":
        assert info.st_uid == os.getuid() and not info.st_mode & 0o077
    identity = (info.st_dev, info.st_ino)
    assert identity not in seen, "sample directory reused"
    seen.add(identity)
    before = fingerprint(root, fresh=True)
    expected = {"checkout/" + name: hashlib.sha256(data).digest()
                for name, data in sample.files().items()}
    assert {name: item[-1] for name, item in before.items() if item[-1] is not None} == expected
    proof = launcher.issue(root, env)
    assert isinstance(proof, bytes) and len(proof) == 32
    assert fingerprint(root) == before, "issuing a proof changed the sample"
    return root, env, proof


def check_report(report):
    assert report["branch"] == "main"
    assert report["head"] == sample.files()[".git/refs/heads/main"].decode().strip()
    rows = report["rows"]
    assert len(rows) == 8 and len(report["patches"]) == 9
    assert all(row["conflict"] is False for row in rows)
    mixed, = [i for i, row in enumerate(rows) if row["path"] == "mixed.txt"]
    assert (rows[mixed]["index"], rows[mixed]["worktree"]) == ("M", "M")
    patches = {item["side"]: item["patch"] for item in report["patches"] if item["row"] == mixed}
    staged, working = patches["staged"], patches["unstaged"]
    assert "-A0\n+A1\n" in staged and "A2" not in staged and "B1" not in staged
    assert "-A1\n+A2\n" in working and "-B0\n+B1\n" in working and "A0" not in working


def refused(root, label, operation):
    # A timeout, crash, nonempty response or unrelated failure must fail the test.
    with unchanged(root, label):
        try:
            operation()
        except launcher.NativeRefusal:
            return
        raise AssertionError((label, "native reader accepted an unexpected request"))


def replace_bytes(path, data):
    # Size and timestamp alone cannot distinguish these MM edits.
    info = path.lstat()
    assert len(data) == info.st_size and data != path.read_bytes()
    path.write_bytes(data)
    os.utime(path, ns=(info.st_atime_ns, info.st_mtime_ns))


def change_case(root):
    held = (root / "clean.txt").rename(root.parent / "held")
    held.rename(root / "CLEAN.txt")


def redirect_admin(root):
    # The redirected metadata is real but outside this checkout's authority.
    (root / ".git").rename(root.parent / "held")
    (root / ".git").write_bytes(b"gitdir: ../held\n")


def link_file(root):
    path = root / "mixed.txt"
    path.rename(root.parent / "held")
    try:
        path.symlink_to(Path("..") / "held")
    except OSError as error:
        if getattr(error, "winerror", None) == 1314 or error.errno in (errno.EPERM, errno.ENOTSUP):
            return False
        raise
    return True


def verify():
    if not __debug__ or sys.platform not in ("darwin", "win32"):
        raise SystemExit("Use macOS or Windows with assertions enabled.")
    if sys.version_info < ((3, 13) if sys.platform == "win32" else (3, 9)):
        raise SystemExit("Use Python 3.13+ on Windows or 3.9+ on macOS.")
    seen = set()
    root, env, original = fresh_sample(seen)
    for _ in range(2):
        with unchanged(root, "repeat"):
            check_report(launcher.capture(root, env, original))

    # Identical Git bytes are valid on their own, never under a previous proof.
    root, env, proof = fresh_sample(seen)
    assert original != proof
    refused(root, "different checkout", lambda: launcher.capture(root, env, original))
    with unchanged(root, "second checkout"):
        check_report(launcher.capture(root, env, proof))

    root, env, proof = fresh_sample(seen)
    mixed = root / "mixed.txt"
    info = mixed.lstat()
    held = mixed.rename(root.parent / "held")
    with mixed.open("xb") as stream:
        stream.write(held.read_bytes())
    os.utime(mixed, ns=(info.st_atime_ns, info.st_mtime_ns))
    assert not mixed.samefile(held)
    refused(root, "replaced file", lambda: launcher.capture(root, env, proof))
    with unchanged(root, "new file identity"):
        renewed = launcher.issue(root, env)
        assert renewed != proof
        check_report(launcher.capture(root, env, renewed))

    files = sample.files()
    index = files[".git/index"]
    damaged = index[:-1] + bytes([index[-1] ^ 1])
    cases = (
        ("same MM", lambda r: replace_bytes(r / "mixed.txt", files["mixed.txt"].replace(b"A2", b"A3"))),
        ("ref drift", lambda r: replace_bytes(r / ".git/refs/heads/main", b"1" * 40 + b"\n")),
        ("symbolic HEAD", lambda r: (r / ".git/HEAD").write_bytes(b"ref: refs/heads/other\n")),
        ("index checksum", lambda r: replace_bytes(r / ".git/index", damaged)),
        ("invalid path", lambda r: (r / "notes/한글 문서.txt").rename(r / "notes/other.txt")),
        ("missing tracked file", lambda r: (r / "clean.txt").rename(r.parent / "held")),
        ("extra file", lambda r: (r / "extra.txt").touch(exist_ok=False)),
        ("case alias", change_case),
        ("hard link", lambda r: os.link(r / "mixed.txt", r.parent / "held")),
        ("symbolic link", link_file),
        ("outside gitfile", redirect_admin),
        ("settings", lambda r: (r / ".git/config").write_bytes(sample.CONFIG + b"\tautocrlf = true\n")),
        ("attributes", lambda r: (r / ".gitattributes").write_bytes(b"*.txt text\n")),
    )
    denied = 0
    skipped = 0
    for label, mutate in cases:
        root, env, proof = fresh_sample(seen)
        if mutate(root) is False:
            assert label == "symbolic link"
            skipped += 1
            continue
        refused(root, label + " stale proof", lambda: launcher.capture(root, env, proof))
        refused(root, label + " fresh proof", lambda: launcher.issue(root, env))
        denied += 1
    print(f"{len(seen)} fresh samples, 4 valid captures, {denied + 2} stale refusals, "
          f"{denied} fresh refusals, {skipped} symlink skips, all read fingerprints unchanged.")


if __name__ == "__main__":
    if len(sys.argv) != 1:
        raise SystemExit("This check accepts no arguments.")
    if os.name == "posix":
        os.umask(0o077)
    verify()
