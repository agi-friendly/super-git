"""Check the profile split, synthetic Git layouts and picker wire format without a GUI."""

import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

TAURI = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TAURI))
import organizer
import practice


def main():
    base = practice.dogfood_root()
    base.mkdir(exist_ok=True, parents=True)
    root = Path(tempfile.mkdtemp(dir=base, prefix="manager-fixture-"))
    home = root / "home"
    home.mkdir()
    env = practice.isolated(home)
    env["SUPER_GIT_DOGFOOD_ROOT"] = str(root)

    def setup(*args, reject=False, destination=root):
        result = subprocess.run([sys.executable, "-I", "-B", TAURI / "organizer.py", *args, "--setup-only"],
                                cwd=home, env=dict(env, SUPER_GIT_DOGFOOD_ROOT=str(destination)),
                                capture_output=True, timeout=120)
        if reject:
            assert result.returncode != 0 and not result.stdout, args
            return
        assert result.returncode == 0, result.stderr
        path = Path(result.stdout.decode("utf-8").removesuffix("\n"))
        assert path.is_dir() and path.name == "profile" and path.is_relative_to(root)
        return path

    local = setup("organizer")
    manual = setup("practice")
    check = setup("practice", "--check")
    fresh = setup("practice", "--fresh")
    assert len({local, manual, check, fresh}) == 4
    assert not any(local.iterdir()) and not (local.parent / "repos").exists()
    setup("organizer", "--check", reject=True)
    setup("organizer", "--check-changes", reject=True)  # incompatible with setup-only
    setup("practice", "--check-changes", reject=True)
    setup("practice", "--folder", str(home), reject=True)
    assert local == setup("organizer") and manual == setup("practice")
    assert check == setup("practice", "--check")

    repos = check.parent / "repos"
    paths = organizer.members(check)
    expected = practice.fingerprint(repos)
    assert {p.parent for p in repos.rglob(".git")} == set(paths)
    setup("organizer", destination=paths[0] / "nested", reject=True)
    assert not (paths[0] / "nested").exists()

    def git(tree, *args):
        return subprocess.check_output([practice.git_executable(env["PATH"]), *args],
                                       cwd=tree, env=env, timeout=30)

    assert paths[1].name == paths[2].name and paths[1] != paths[2]
    branches = [git(path, "symbolic-ref", "--short", "HEAD").strip() for path in paths]
    assert branches == [b"main"] * 3 + [b"review-1", b"review-2", b"review-3"]
    heads = [git(path, "rev-parse", "HEAD").strip() for path in paths]
    assert heads[1] == heads[3] == heads[4] and heads[2] == heads[5] != heads[1]
    assert heads[0].decode() == practice.HEADS["Map 1k"]
    history = paths[0]
    assert git(history, "config", "--local", "user.name").strip() == b"Builder"
    assert git(history, "config", "--local", "user.email").strip() == b"build@example.invalid"
    assert git(history, "rev-list", "--count", "HEAD").strip() == b"1000"
    assert git(history, "show", "HEAD:map.txt") == b"journey\n"
    assert git(history, "show", ":map.txt") == b"Staged trail\n"
    assert (history / "map.txt").read_bytes() == b"Working trail\n"
    status = git(history, "status", "--porcelain=v1", "-z", "--untracked-files=all")
    assert status == "A  guide.md\0MM map.txt\0?? notes/길 안내.txt\0".encode(), status

    def pipe(request, demo=True, hidden=True, reject=False):
        child = SimpleNamespace(stdin=io.BytesIO(), stdout=io.BytesIO(request))
        try:
            report = organizer.broker(child, check, expected if demo else None, hidden, home)
        except ValueError:
            assert reject and not child.stdin.getvalue()
            return
        assert not reject
        lines = child.stdin.getvalue().decode("ascii").splitlines()
        replies = [json.loads(line) for line in lines]
        assert all(list(reply) == ["path"] for reply in replies)
        return [reply["path"] for reply in replies], report

    report = b'{"ok":true}'
    child = SimpleNamespace(stdin=io.BytesIO(), stdout=io.BytesIO(b"SG_VERIFY sample\n"))
    organizer.broker(child, check, expected, True, home)
    assert json.loads(child.stdin.getvalue()) == {"intact": True}
    pipe(b"SG_VERIFY sample\n", demo=False, hidden=False, reject=True)
    with patch.object(organizer, "choose", side_effect=AssertionError("No native dialogs in check mode")):
        picked, result = pipe(b"SG_PICK folder\r\n" * 7 + b"SG_PICK root\n" + report + b"\r\n")
        assert picked == [str(p) for p in paths] + [None, str(repos)]
        assert result == report
        for malformed in (b"SG_PICK folder", b"SG_PICK root\r\r\n", b"SG_PICK folder /\n",
                          b"SG_PICK root \n", b" SG_PICK folder\n", b"SG_PICK folder\0\n",
                          b'{"path":"example"}\n', report + b"\nSG_PICK root\n",
                          report + b"\n" + report + b"\n", b"x" * organizer.REPORT_LIMIT + b"\n"):
            pipe(malformed, reject=True)
    with patch.object(organizer, "choose", side_effect=[None, str(paths[3]), "relative"]):
        assert pipe(b"SG_PICK root\nSG_PICK folder\n", demo=False, hidden=False) == ([None, str(paths[3])], None)
        pipe(b"SG_PICK root\n", demo=False, hidden=False, reject=True)
    # The picker itself needs human acceptance. Here we check conversion of
    # fixed dialog results without opening a native window or changing focus.
    if practice.WINDOWS:
        answers = [paths[3].as_posix(), "", "4", "1"]
        picker = patch.object(organizer, "windows_picker", side_effect=answers)
    else:
        answers = [(str(paths[3]) + "/\n").encode(), b"\n", b"4\n", b"1\n"]
        picker = patch.object(subprocess, "check_output", side_effect=answers)
    with picker:
        commands = b"SG_PICK folder\nSG_PICK root\n"
        assert pipe(commands, demo=False, hidden=False) == ([str(paths[3]), None], None)
        assert pipe(commands, hidden=False) == ([str(paths[3]), str(repos)], None)
    assert expected == practice.fingerprint(repos)

    # Only modify an independent throwaway example. A mismatch must block
    # both a pending choice and a relaunch, without recreating the old file.
    note = history / "notes/길 안내.txt"
    note.write_bytes(b"Changed after launch\n")
    changed = practice.fingerprint(repos)
    pipe(b"SG_PICK folder\n", reject=True)
    setup("practice", "--check", reject=True)
    assert changed == practice.fingerprint(repos) != expected
    child = SimpleNamespace(stdin=io.BytesIO(), stdout=io.BytesIO(b"SG_VERIFY sample\n"))
    organizer.broker(child, check, expected, True, home)
    assert json.loads(child.stdin.getvalue()) == {"intact": False}
    assert manual == setup("practice") and local == setup("organizer")
    print(json.dumps(dict(profiles=4, checkouts=len(paths), fingerprint=expected, picker="simulated")))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Enable assertions to run this check.")
    os.umask(0o077)
    main()
