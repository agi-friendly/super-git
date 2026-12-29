"""Hidden packaged refusals. No visible role is started by this verifier."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import signal
import stat
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import launcher as lab


def refused(role, frame, *, wrong_tmp=False):
    assert "--practice" not in role[:1]
    run, env = lab.setup()
    if wrong_tmp:
        env["TMPDIR"] = str(run / "home")
    result = subprocess.run([lab.APP, *role], cwd=run, env=env, input=frame,
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=10)
    # A crash, a watchdog, or an error after fixture creation is a failure.
    assert result.returncode == 2 and result.stdout == b""
    assert not any((run / "tmp").iterdir())


@contextmanager
def directory(tmp, *parts):
    device = os.fstat(tmp).st_dev
    fd = os.dup(tmp)
    try:
        for part in parts:
            child = os.open(part, lab.DIR, dir_fd=fd)
            os.close(fd)
            fd = child
            info = os.fstat(fd)
            assert info.st_dev == device and info.st_uid == os.getuid() and not info.st_mode & 0o022
        yield fd
    finally:
        os.close(fd)


def move(source, name, destination, new_name):
    # The app is paused at READY. Never overwrite a fixture entry, even
    # while returning the original selected folder to its exact name.
    try:
        os.stat(new_name, dir_fd=destination, follow_symlinks=False)
    except FileNotFoundError:
        os.rename(name, new_name, src_dir_fd=source, dst_dir_fd=destination)
    else:
        raise AssertionError("Unexpected fixture destination.")


def change_linked(tmp, name, case, deadline):
    # Only this external check may inspect the complete disposable tree.
    # The marker bytes are opaque. No Git command or pointer lookup occurs.
    before = lab.fingerprint(tmp, name, deadline)
    saved = "saved-" + secrets.token_hex(8)
    with directory(tmp, name, "selected") as parent, directory(parent, "linked") as linked:
        original = os.fstat(linked)
        if case == "linked_roundtrip":
            move(parent, "linked", parent, saved)
            assert os.path.samestat(original, os.stat(saved, dir_fd=parent, follow_symlinks=False))
            move(parent, saved, parent, "linked")
            # A same-path rename must actually change the stamp on this
            # volume. A different checkout would test another refusal.
            assert os.fstat(linked).st_ctime_ns != original.st_ctime_ns
        else:
            assert case == "identical_marker"
            with os.fdopen(os.open(".git", lab.READ, dir_fd=linked), "rb") as source:
                info = os.fstat(source.fileno())
                assert stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and 0 < info.st_size <= 4096
                assert info.st_dev == original.st_dev and info.st_uid == original.st_uid
                data = source.read(4097)
                assert len(data) == info.st_size and lab.stamp(info) == before["selected/linked/.git"][:-1]
                move(linked, ".git", parent, saved)
                assert os.path.samestat(info, os.stat(saved, dir_fd=parent, follow_symlinks=False))
                flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
                with os.fdopen(os.open(".git", flags, 0o600, dir_fd=linked), "wb") as replacement:
                    replacement.write(data)
                    assert not os.path.samestat(info, os.fstat(replacement.fileno()))
        assert os.path.samestat(original, os.stat("linked", dir_fd=parent, follow_symlinks=False))

    after = lab.fingerprint(tmp, name, deadline)
    permitted = {"selected", "selected/linked"}
    if case == "identical_marker":
        marker = "selected/linked/.git"
        backup = "selected/" + saved
        assert before[marker][-1] == after[marker][-1] == after[backup][-1]
        permitted.update((marker, backup))
    changes = {key for key in before.keys() | after.keys() if before.get(key) != after.get(key)}
    assert changes <= permitted


def inject(tmp, name, case, deadline):
    if case in ("linked_roundtrip", "identical_marker"):
        change_linked(tmp, name, case, deadline)
        return
    assert case in ("shared_lock", "linked_lock")
    parts = [name, "main-parent", "main", ".git"]
    if case == "linked_lock":
        parts += ["worktrees", "linked"]
    with directory(tmp, *parts) as fd:
        os.close(os.open("HEAD.lock", os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW,
                         0o600, dir_fd=fd))


def changed_after_setup(case):
    deadline = time.monotonic() + 120
    run, env = lab.setup()
    tmp = os.open(run / "tmp", lab.DIR)
    try:
        with subprocess.Popen([lab.APP, "--check"], cwd=run, env=env, start_new_session=True,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL) as child:
            try:
                child.stdin.write(secrets.token_bytes(32))
                child.stdin.flush()
                replies = lab.lines(child.stdout, deadline)
                assert next(replies) == b"READY"
                assert os.path.samestat(os.fstat(tmp), (run / "tmp").lstat())
                name, = lab.fixtures(tmp)
                inject(tmp, name, case, deadline)
                child.stdin.write(b"G")
                child.stdin.close()
                # The scripted reader must stop at the first invalid proof.
                # No successful graph can be sent to the launcher.
                assert next(replies, None) is None
                assert child.wait(timeout=lab.remaining(deadline)) == 1
                assert os.path.samestat(os.fstat(tmp), (run / "tmp").lstat())
                assert not lab.fixtures(tmp)
                lab.remaining(deadline)
            except BaseException:
                if child.returncode is None:
                    try:
                        os.killpg(child.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                raise
    finally:
        os.close(tmp)


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 1 or not os.environ.get("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use an explicit private root, no arguments and assertions enabled.")
    os.umask(0o077)
    os.environ["PATH"] = "/usr/bin"
    cases = [[], ["--organizer"], ["--manager-practice"], ["--primary-logs"],
             ["--workspace-write-lab"], ["--fetch-practice"], ["--check", "--practice"],
             ["--check", "--checkout", "other"], ["--workspace-writer", "profile"],
             ["--folder", "selected/linked"], ["--check", "--folder", "selected/linked"],
             ["--check", "--path", "selected/linked"], ["--check", "--choice", "linked"],
             ["--check", "--approve"], ["--check", "--approval", "yes"]]
    for args in cases:
        refused(args, secrets.token_bytes(32))
    refused(["--check"], bytes(32))
    refused(["--check"], bytes(31))
    refused(["--check"], secrets.token_bytes(32), wrong_tmp=True)
    report = dict(launch_denials=len(cases) + 3)
    for case in ("shared_lock", "linked_lock", "linked_roundtrip", "identical_marker"):
        changed_after_setup(case)
        report[case] = True
    print(json.dumps(report))
