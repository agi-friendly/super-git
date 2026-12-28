"""Open a separate My Workspace with no example folders or imported state."""

import json
import os
import stat
import subprocess
import sys

from dogfood import CHECKOUT, dogfood_root, external_path
from legacy_launcher import APP, check_files, identity


def run(args):
    if args not in ([], ["--check"]):
        raise SystemExit("Usage: desktop/workspace.command [--check]")
    if not os.access(APP, os.X_OK):
        subprocess.run([CHECKOUT / "desktop/build.sh"], check=True)

    # A copied or incomplete profile must never implicitly open someone
    # else's saved worktrees. Bind the directory, not the mutable session.
    profile = external_path(dogfood_root() / "workspaces/manual-v1")
    state = profile / "state"
    marker = profile / ".workspace"
    if not profile.exists():
        profile.mkdir(mode=0o700, parents=True)
        state.mkdir(mode=0o700)
        with marker.open("x") as file:
            json.dump(identity(state), file)
    info = profile.lstat()
    if info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise ValueError("Expected a private workspace profile.")
    check_files(profile)
    if (not stat.S_ISDIR(state.lstat().st_mode) or not marker.is_file()
            or marker.stat().st_size > 256 or json.loads(marker.read_text()) != identity(state)):
        raise ValueError("Workspace profile changed. Existing files were kept.")

    # Retain normal Git preferences for user-selected checkouts. Never
    # inherit a demo root, an older app profile or a test service override.
    env = {key: value for key, value in os.environ.items() if not key.startswith("SUPER_GIT_")}
    env.update(SUPER_GIT_DESKTOP_HOME=str(state), SUPER_GIT_HOME=str(profile / "cli"))
    os.execve(APP, [str(APP), *args, "--workspace"], env)


if __name__ == "__main__":
    os.umask(0o077)
    try:
        run(sys.argv[1:])
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        raise SystemExit(f"Cannot open My Workspace. {exc}") from None
