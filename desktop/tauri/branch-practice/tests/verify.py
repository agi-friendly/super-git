"""Offline Branch Practice controls. Every case owns a fresh disposable family."""

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import launcher
import branch_sample as fixture


def fingerprint(root):
    # Check time and identity as well as content, including an out-of-scope
    # synthetic checkout the application must never use.
    records = {}
    for path in (root, *root.rglob("*")):
        info = path.lstat()
        data = None
        if stat.S_ISREG(info.st_mode):
            data = hashlib.sha256(path.read_bytes()).digest()
        elif stat.S_ISLNK(info.st_mode):
            data = os.readlink(path)
        records[path] = (info.st_dev, info.st_ino, info.st_mode, info.st_nlink, info.st_size,
                         info.st_mtime_ns, data)
    return records


@contextmanager
def unchanged(*roots):
    before = [fingerprint(root) for root in roots]
    try:
        yield
    finally:
        if before != [fingerprint(root) for root in roots]:
            raise AssertionError("A Branch Practice read changed its fixture.")


def verified(root, env, seal):
    report = launcher.capture(root, env, seal)
    fixture.verify(root, env, report)
    return len(report["rows"])


def refuse(root, env, seal, case):
    try:
        launcher.capture(root, env, seal)
    except launcher.NativeRefusal:
        return
    raise AssertionError(f"Unexpected acceptance of {case}.")


def sibling(root):
    return Path(tempfile.mkdtemp(dir=root.parent, prefix="branch-control-"))


def linked_admin(root, env):
    path = Path(fixture.git(root / "Quiet Pier", env, "rev-parse", "--absolute-git-dir").strip())
    if path.parent != root / "Harbor/.git/worktrees" or path.is_symlink():
        raise AssertionError("Unexpected linked admin directory.")
    return path


def stale(case):
    root, env = launcher.setup()
    original = launcher.seal(root)
    tree = root / "Harbor"
    extra = []
    if case == "ref":
        fixture.git(tree, env, "update-ref", "refs/remotes/origin/main", "refs/heads/route/061")
    elif case == "config":
        with (tree / ".git/config").open("ab") as config:
            config.write(b"\n# Another valid configuration snapshot\n")
    elif case == "worktree":
        (tree / "route.txt").write_bytes(b"New local route\n")
    elif case == "identity":
        # Keep identical bytes and timestamps at the original location.
        # Retain the old checkout so its inode cannot be reused.
        parked = sibling(root)
        extra.append(parked)
        checkout = root / "Quiet Pier"
        checkout.rename(parked / checkout.name)
        shutil.copytree(parked / checkout.name, checkout, symlinks=True)
    else:
        raise AssertionError("Unknown drift case.")
    with unchanged(root, *extra):
        current = launcher.seal(root)
        if original == current:
            raise AssertionError(f"Seal missed {case} drift.")
        refuse(root, env, original, case)
        # Valid data must still work after a fresh proof. A blanket refusal
        # would otherwise pass the stale request test.
        return verified(root, env, current)


def unsupported(case):
    root, env = launcher.setup()
    tree = root / "Harbor"
    extra = []
    if case == "shallow":
        cut = fixture.git(tree, env, "rev-parse", "refs/heads/route/062")
        (tree / ".git/shallow").write_text(cut, encoding="ascii")
    elif case == "include":
        (tree / ".git/practice.inc").write_bytes(b"[user]\n\tname = Guide\n")
        with (tree / ".git/config").open("ab") as config:
            config.write(b"\n[include]\n\tpath = practice.inc\n")
    elif case == "outside":
        # Both pointers still agree. The sole difference is that a real
        # synthetic checkout now lies beyond the approved root.
        admin = linked_admin(root, env)
        parked = sibling(root)
        extra.append(parked)
        moved = parked / "Quiet Pier"
        (root / "Quiet Pier").rename(moved)
        (admin / "gitdir").write_bytes(os.fsencode(moved / ".git") + b"\n")
    else:
        raise AssertionError("Unknown exclusion case.")
    with unchanged(root, *extra):
        # A current seal must not authorize a layout the reader cannot prove.
        refuse(root, env, launcher.seal(root), case)


def damaged_index():
    root, env = launcher.setup()
    index = linked_admin(root, env) / "index"
    contents = bytearray(index.read_bytes())
    contents[-1] ^= 1
    index.write_bytes(contents)
    with unchanged(root):
        current = launcher.seal(root)
        try:
            report = launcher.capture(root, env, current)
        except launcher.NativeRefusal:
            return "refused"
        rows = [row for row in report["rows"] if row["branch"] == "route/001"]
        if (len(rows) != 1 or rows[0]["path"] != str(root / "Quiet Pier")
                or rows[0]["status"] != "unknown"):
            raise AssertionError("An unreadable linked index needs an explicit unknown status.")
        return "unknown"


def reject_link():
    root, _ = launcher.setup()
    (root / "Alias").symlink_to("Harbor", target_is_directory=True)
    with unchanged(root):
        try:
            launcher.seal(root)
        except ValueError:
            return
        raise AssertionError("Branch Practice sealed a symbolic link.")


def main():
    root, env = launcher.setup()
    with unchanged(root):
        expected = launcher.seal(root)
        refuse(root, env, expected[:-1], "truncated proof")
        refuse(root, env, expected + b"0", "extended proof")
        refuse(root, dict(env, HOME=str(root)), expected, "other profile")
        rows = verified(root, env, expected)
    drifts = ("ref", "config", "worktree", "identity")
    for case in drifts:
        rows += stale(case)
    denied = ("shallow", "include", "outside")
    for case in denied:
        unsupported(case)
    status = damaged_index()
    reject_link()
    print(json.dumps(dict(gitRowsCompared=rows, inputRefusals=3, staleRefusals=len(drifts),
                          freshRefusals=len(denied), linkRefusals=1,
                          damagedUnknown=int(status == "unknown"), damagedRefused=int(status == "refused"),
                          unchangedFamilies=3 + len(drifts) + len(denied))))


if __name__ == "__main__":
    os.umask(0o077)
    main()
