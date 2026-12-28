"""Fresh local Practice histories with real edits for selected-commit comparisons."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import practice

SELECTED_APP = (Path(__file__).resolve().parents[2] / "target/selected-files-build/release/bundle/macos"
                / "Super Git Selected Practice.app/Contents/MacOS/super-git-log")


def sample(tree, env):
    executable = practice.git_executable(env["PATH"])

    def commit(number, message):
        git = [executable, "-c", "user.name=Trail Builder", "-c", "user.email=trail@example.invalid",
               "-c", "maintenance.auto=false", "-c", "core.hooksPath=/dev/null"]
        stamp = f"{1750000000 + number} +0000"
        isolated = dict(env, GIT_AUTHOR_DATE=stamp, GIT_COMMITTER_DATE=stamp)
        for args in (("add", "--all"), ("commit", "-q", "-m", message)):
            subprocess.run([*git, *args], cwd=tree, env=isolated, check=True, timeout=45)

    path = tree / "trails/coast.txt"
    path.parent.mkdir()
    path.write_bytes(b"North\n")
    (tree / "Guide.txt").write_bytes(b"Along the coast\n")
    commit(1, "Add the coastal trail and guide")
    (tree / "Guide.txt").rename(tree / "trails/Guide.txt")
    commit(2, "Move the guide into trails")
    path.write_bytes(b"North end\n")
    commit(3, "Move the north trailhead")
    (tree / "other.txt").write_bytes(b"Separate task\n")
    commit(4, "An unrelated change")
    path.write_bytes(b"North gate\n")
    commit(5, "Label the gate")
    path.write_bytes(b"High tide\n")
    note = path.parent / "길 안내.txt"
    note.write_bytes(b"<script>Use the detour</script>\n")
    commit(6, "Mark a temporary detour")
    path.write_bytes(b"North gate\n")
    note.unlink()
    commit(7, "Revert the detour (Selected Files practice)")


def main():
    options = argparse.ArgumentParser(allow_abbrev=False)
    options.add_argument("--check", action="store_true", help="Exercise the hidden Practice webview")
    args = options.parse_args()
    if sys.platform != "darwin" or not SELECTED_APP.is_file():
        raise SystemExit("Build the macOS package with --selected-files-lab first.")
    base = practice.external_path(practice.dogfood_root() / "demos")
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    # Never amend the original Practice datasets, marker or profile.
    with tempfile.TemporaryDirectory(dir=base, prefix="selected-example-") as tmp:
        home = Path(tmp) / "home"
        home.mkdir()
        root = Path(tmp) / "practice"
        repos = root / "repos"
        repos.mkdir(parents=True)
        env = practice.isolated(home)
        for name, size in practice.SIZES.items():
            practice.history(repos / name, size, env)
        sample(repos / "Map 1k", env)
        before = practice.fingerprint(root)
        marker = json.dumps(dict(version=1, digest=before)).encode()
        (root / practice.MARKER).write_bytes(marker)
        flags = ["--check"] if args.check else []
        status = subprocess.run([SELECTED_APP, *flags, "--selected-practice", root], cwd=home, env=env,
                                timeout=180 if args.check else None)
        if practice.fingerprint(root) != before or (root / practice.MARKER).read_bytes() != marker:
            raise SystemExit("The example repositories changed.")
        if args.check:
            print("Selected Files Git fingerprint unchanged.", file=sys.stderr)
        return status.returncode


if __name__ == "__main__":
    os.umask(0o077)
    raise SystemExit(main())
