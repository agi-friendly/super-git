"""Hidden packaged refusals. No visible role is started by this verifier."""
import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import launcher as lab


def refused(role, frame, *, wrong_tmp=False):
    run, env = lab.setup()
    if wrong_tmp:
        env["TMPDIR"] = str(run / "home")
    result = subprocess.run([lab.APP, *role], cwd=run, env=env, input=frame,
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=10)
    # A crash, a watchdog, or an error after fixture creation is a failure.
    assert result.returncode == 2 and result.stdout == b""
    assert not any((run / "tmp").iterdir())


def inject(tmp, name, linked):
    # Only create a lock in an existing, known fixture admin directory.
    # Do not follow or replace any file named by a gitfile.
    parts = [name, "main-parent", "main", ".git"]
    if linked:
        parts += ["worktrees", "linked"]
    fd = os.dup(tmp)
    try:
        for part in parts:
            child = os.open(part, lab.DIR, dir_fd=fd)
            os.close(fd)
            fd = child
        os.close(os.open("HEAD.lock", os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW,
                         0o600, dir_fd=fd))
    finally:
        os.close(fd)


def changed_after_setup(linked):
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
                name, = lab.fixtures(tmp)
                inject(tmp, name, linked)
                child.stdin.write(b"G")
                child.stdin.close()
                # The scripted reader must stop at the first invalid proof.
                # No successful graph can be sent to the launcher.
                assert next(replies, None) is None
                assert child.wait(timeout=lab.remaining(deadline)) == 1
                assert not lab.fixtures(tmp)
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
             ["--check", "--checkout", "other"]]
    for args in cases:
        refused(args, secrets.token_bytes(32))
    refused(["--check"], bytes(32))
    refused(["--check"], bytes(31))
    refused(["--check"], secrets.token_bytes(32), wrong_tmp=True)
    changed_after_setup(False)
    changed_after_setup(True)
    print(json.dumps(dict(launch_denials=len(cases) + 3, shared_lock=True, linked_lock=True)))
