"""Exercise the packaged Organizer launcher in a private terminal, with no foreground UI."""

from contextlib import contextmanager
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import shutil
import subprocess
import time

import practice
from verify_reader import fingerprint


LAUNCHER = Path(practice.__file__).parent / "Organizer.command"
CHALLENGE = re.compile(rb"Type ((VERIFY|COPY) [a-f0-9]{6}) to continue, or press Return to cancel: ")


@contextmanager
def terminal():
    master, slave = pty.openpty()
    try:
        yield master, slave
    finally:
        os.close(slave)
        os.close(master)


def interact(env, source, answers, change=None):
    output = bytearray()
    prompts = []
    deadline = time.monotonic() + 90
    with terminal() as (master, slave):
        process = subprocess.Popen([LAUNCHER, "--copy-appkit", source], stdin=slave, stdout=slave,
                                   stderr=slave, env=env, cwd=env["HOME"])
        try:
            cursor = 0
            while time.monotonic() < deadline:
                if not select.select([master], [], [], 0.2)[0]:
                    if process.poll() is not None:
                        break
                    continue
                try:
                    block = os.read(master, 4096)
                except OSError as error:
                    if error.errno == errno.EIO:
                        break
                    raise
                if not block:
                    break
                output.extend(block)
                assert len(output) <= 65536
                match = CHALLENGE.search(output, cursor)
                if match:
                    cursor = match.end()
                    word = match[2].decode("ascii")
                    prompts.append(word)
                    assert len(prompts) <= len(answers), output
                    if change is not None and word == "COPY":
                        change()
                    answer = match[1] if answers[len(prompts) - 1] else b""
                    os.write(master, answer + b"\n")
            code = process.wait(timeout=3)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    assert prompts == ["VERIFY", "COPY"][:len(answers)], output
    return code, bytes(output)


def check_copy(root, original, message, proposal, binary, replay, verify_saved, *, linked_head):
    data = original.parent
    base = root.parent
    env = dict(practice.isolated(root / "home"), SUPER_GIT_DOGFOOD_ROOT=str(data), PATH=os.environ["PATH"])
    unchanged = set(base.iterdir())
    denials = []

    def denied(name, path=original, answers=(), change=None):
        code, text = interact(env, path, answers, change)
        assert code == 1 and b"Copy verified." not in text and message.encode() not in text, text
        assert unchanged == set(base.iterdir())
        denials.append(name)

    def clone(name):
        return shutil.copytree(original, data / name)

    def corrupted(name, edit, answers=()):
        directory = clone(name)
        session = directory / "session.json"
        obj = json.loads(session.read_bytes())
        edit(obj)
        session.write_text(json.dumps(obj))
        denied(name, directory, answers)

    with (original / "session.lock").open("rb") as stream:
        fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        denied("busy")
    denied("cancel-review", answers=(False,))
    denied("cancel-copy", answers=(True, False))
    sidecar = clone("sidecar")
    (sidecar / "journal.json").write_text("{}")
    denied("sidecar", sidecar)
    alias = data / "alias"
    alias.symlink_to(original)
    denied("alias", alias)
    case = original.with_name(original.name.upper())
    if case.exists() and case.samefile(original):
        alias_env = dict(env, SUPER_GIT_DOGFOOD_ROOT=str(case))
        code, _ = interact(alias_env, original, ())
        assert code != 0 and not (original / "organizer").exists()
        denials.append("case-alias")
    unsafe = clone("unsafe")
    (unsafe / "session.json").chmod(0o644)
    denied("unsafe", unsafe)
    malformed = clone("malformed")
    (malformed / "session.json").write_text('{"manager":')
    denied("malformed", malformed)
    duplicate = clone("duplicate")
    path = duplicate / "session.json"
    path.write_bytes(b'{"visits":[],' + path.read_bytes()[1:])
    denied("duplicate", duplicate)
    corrupted("old-approval", lambda d: d.update(commitReview={}))
    corrupted("scope", lambda d: d["manager"]["entries"][0].update(discoveredIn={}))
    corrupted("wrong-type", lambda d: d["manager"].update(version=True))
    corrupted("invalid-member", lambda d: d["manager"]["entries"][1]["location"].update(memberId="old"))
    corrupted("different-generation",
              lambda d: d["manager"]["entries"][1]["location"].update(memberId="sha256:" + "1" * 64),
              (True,))
    corrupted("lost-draft", lambda d: d["drafts"][0].update(head="0" * 40), (True,))
    corrupted("unknown-row", lambda d: d["visits"][0].update(selection="1" * 40), (True,))
    corrupted("stale-ref", lambda d: d["refHistory"][0]["bookmarks"][0]["scope"].update(snapshot="a"*64),
              (True,))
    stale = clone("stale-source")
    denied("stale-source", stale, (True, True), lambda: (stale / "session.json").write_text("{}"))
    # An existing lock with a different inode is not our AppKit lock.
    swapped = clone("changed-lock")
    def swap_lock():
        (swapped / "replacement").touch()
        (swapped / "replacement").replace(swapped / "session.lock")
    denied("lock-replaced", swapped, (True, True), swap_lock)

    code, text = interact(env, original, (True, True))
    assert code == 0 and b"2 worktrees, 2 tabs, 2 spaces and 1 draft" in text, text
    assert b"File choices left in AppKit: 1" in text and message.encode() not in text
    identifier = re.search(rb"--copied ([a-f0-9-]{36})", text)[1].decode("ascii")
    path = base / f"local-copy-{identifier}" / "profile"
    assert set(p.name for p in path.iterdir()) == {"workspace.json", "workspace.lock"}
    for entry in (path.parent, path, *path.iterdir()):
        assert entry.lstat().st_mode & 0o077 == 0
    before = fingerprint(path)
    restored = replay(binary, root, proposal, "copy", identifier)
    verify_saved(path / "workspace.json", restored, proposal)
    for i, grant in enumerate(restored["grants"]):
        assert grant == {"Member": dict(id=i, checkout=proposal["entries"][i], boundary=None)}
    actual = subprocess.check_output([LAUNCHER, "--copied", identifier, "--setup-only"], env=env)
    assert actual.rstrip() == os.fsencode(path)
    assert before == fingerprint(path)
    # Keep a distinct valid pin and draft in the second source, so opening
    # the other copy would visibly select someone else's pending work.
    alternate = clone("linked-target")
    session = alternate / "session.json"
    data = json.loads(session.read_bytes())
    data["target"] = data["manager"]["entries"][1]["location"]
    data["drafts"] = [dict(location=data["target"], head=linked_head,
                           message="Linked review", files=[])]
    session.write_text(json.dumps(data))
    untouched = fingerprint(alternate)
    again, result = interact(env, alternate, (True, True))
    assert fingerprint(alternate) == untouched
    assert again == 0
    other = re.search(rb"--copied ([a-f0-9-]{36})", result)[1].decode("ascii")
    assert other != identifier and before == fingerprint(path)
    assert (base / f"local-copy-{other}/profile/workspace.json").is_file()
    for args in (("--copied", "../local"), ("--copied", identifier, "--fresh"), ("--copy-appkit", original)):
        result = subprocess.run([LAUNCHER, *args], env=env, stdin=subprocess.DEVNULL, capture_output=True)
        assert result.returncode and before == fingerprint(path)
    second = base / f"local-copy-{other}" / "profile"
    for target, (profile, choice) in enumerate(((path, identifier), (second, other))):
        saved = json.loads((profile / "workspace.json").read_bytes())
        assert saved["copy_id"] == choice and saved["target"] == target
        draft, = saved["drafts"]["records"]
        assert draft["target"] == target and draft["message"] == (message, "Linked review")[target]

    def swap(a, b):
        temporary = base / "exchanging"
        a.rename(temporary)
        b.rename(a)
        temporary.rename(b)

    # Both directories and both documents are genuine. File permissions,
    # a valid schema and an available advisory lock cannot detect this mix-up.
    for left, right in ((path.parent, second.parent),
                        (path / "workspace.json", second / "workspace.json")):
        swap(left, right)
        try:
            for choice, exchanged in ((identifier, path), (other, second)):
                held = fingerprint(exchanged)
                result = subprocess.run([LAUNCHER, "--copied", choice, "--setup-only"],
                                        env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
                assert result.returncode and not result.stdout and b"copy ID" in result.stderr, result
                assert fingerprint(exchanged) == held
        finally:
            swap(left, right)
        for choice, restored in ((identifier, path), (other, second)):
            actual = subprocess.check_output([LAUNCHER, "--copied", choice, "--setup-only"], env=env)
            assert actual.rstrip() == os.fsencode(restored)
    assert fingerprint(alternate) == untouched
    return dict(id=identifier, denials=denials, noninteractiveRefused=True, restart=True,
                distinctCopies=True, swappedCopyRefusals=4)
