"""Cross-check packaged entry gates without launching a valid UI or picker."""

import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import organizer
import practice
import sealed_changes


DENIED = b"This request is unavailable."
TIMING = b"--timing requires a standard hidden Manager Practice check."


def verify():
    apps = {"standard": practice.APP, "sealed": sealed_changes.APP}
    if sys.platform == "darwin":
        apps["branches"] = organizer.BRANCH_APP
    # Do not accidentally compare a package against another copy of itself.
    assert len({hashlib.sha256(app.read_bytes()).digest() for app in apps.values()}) == len(apps)
    root = practice.dogfood_root()
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    refused = 0
    with tempfile.TemporaryDirectory(prefix="role-check-", dir=root) as private:
        home = practice.external_path(Path(private))
        profile = home / "profile"
        profile.mkdir(mode=0o700)
        state = profile / "workspace.json"
        state.write_bytes(b'{"draft":"preserve"}\n')
        before = state.stat()
        env = practice.isolated(home)
        # Even an inherited request for measurement cannot grant a role,
        # start a timing trace, or turn an ordinary profile into a fixture.
        env.update(SUPER_GIT_DOGFOOD_ROOT=str(home), SG_MANAGER_CHECK_TIMING="1")

        def reject(label, command, code, message, *, usage=False):
            nonlocal refused
            result = subprocess.run(command, cwd=home, env=env, stdin=subprocess.DEVNULL,
                                    capture_output=True, timeout=15)
            assert result.returncode == code and not result.stdout, label
            error = result.stderr.strip()
            if usage:
                # argparse wraps the usage banner according to terminal width.
                assert error.startswith(b"usage: ") and b"SGM" not in error, label
                assert error.endswith(b"error: " + message), label
            else:
                assert error == message, label
            assert list(home.iterdir()) == [profile] and list(profile.iterdir()) == [state], label
            now = state.stat()
            assert os.path.samestat(before, now) and before.st_mtime_ns == now.st_mtime_ns, label
            assert state.read_bytes() == b'{"draft":"preserve"}\n', label
            refused += 1

        for role, app in apps.items():
            code = 2 if role == "sealed" else 1
            modes = ["--fetch-practice", "--workspace-writer", "--selected-practice"]
            if role != "standard":
                modes += ["--folder", "--organizer", "--practice", "--manager-practice",
                          "--copy-appkit", "--verify-copy"]
            if role != "branches":
                modes.append("--manager-branches")
            for mode in modes:
                reject((role, mode), [app, "--check", mode, profile], code, DENIED)

            # Worker protocols cannot be nested under a hidden UI check.
            # The sealed role also rejects a path or an absent 64-byte proof.
            for mode in ("--worker", "--family-observer", "--worktree-reader",
                         "--issue-changes", "--capture-changes", "--work-changes"):
                reject((role, mode), [app, "--check", mode], code, DENIED)
            if role == "sealed":
                reject("sealed path", [app, "--check", "--work-changes", profile], code, DENIED)
            if role == "branches":
                reject("ordinary profile", [app, "--check", "--manager-branches", profile],
                       code, DENIED)

        # The ordinary protocol must reject even a correctly shaped example
        # path from the separate Branch Manager before creating its profile.
        foreign = home / "branch-manager/organizer/v1/practice-check/profile"
        reject("foreign trial profile", [apps["standard"], "--check", "--manager-practice", foreign],
               1, DENIED)

        # The launchers must reject mixed options before creating any fixtures.
        python = [sys.executable, "-B", "-I"]
        reject("sealed timing", [*python, sealed_changes.__file__, "--check", "--timing"],
               1, b"Usage: WorkChanges [--check]")
        reject("ordinary timing", [*python, organizer.__file__, "organizer", "--check", "--timing"],
               2, TIMING, usage=True)
        if "branches" in apps:
            args = [*python, organizer.__file__, "practice", "--check", "--branches", "--timing"]
            reject("branch timing", args, 2, TIMING, usage=True)
    print(f"{len(apps)} distinct packages, {refused} role and timing refusals, profile unchanged.")


if __name__ == "__main__":
    if sys.platform not in ("darwin", "win32") or not __debug__:
        raise SystemExit("Use macOS or Windows without -O after packaging.")
    os.umask(0o077)
    try:
        verify()
    except (OSError, ValueError, subprocess.SubprocessError, SystemExit):
        raise SystemExit("Could not complete packaged role checks.") from None
