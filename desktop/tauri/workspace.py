"""Grant the native reader one folder. The webview never runs the picker."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import practice


def choose():
    try:
        import tkinter
        from tkinter import filedialog
    except ImportError:
        raise SystemExit("Python Tk is unavailable. Supply the exact checkout with --folder.") from None
    try:
        panel = tkinter.Tk()
        panel.withdraw()
        try:
            return filedialog.askdirectory(
                parent=panel, title="Read local history · Choose a standalone Git checkout",
                mustexist=True,
            )
        finally:
            panel.destroy()
    except tkinter.TclError:
        raise SystemExit("Could not open the folder picker. Supply the exact checkout with --folder.") from None


def launch(folder, home, check):
    if not folder:
        return 0
    # Pass the selection as a single argument. Resolving it here could turn
    # a denied alias into an apparently authorized checkout.
    if not Path(folder).is_absolute():
        raise ValueError("Choose an absolute checkout root.")
    env = practice.isolated(home)
    if not check:
        return subprocess.run([practice.APP, "--folder", folder], cwd=home, env=env).returncode

    # The check simulates only the chooser result with a fixed Practice member.
    # Exercise the actual native grant and reader without opening a system dialog.
    def probe(body):
        proc = subprocess.run([practice.APP, "--probe", "--folder", folder], cwd=home, env=env,
                              input=json.dumps(body).encode(), capture_output=True, timeout=60, check=True)
        result = json.loads(proc.stdout)
        if result.get("ok") is not True:
            raise ValueError("Native check failed.")
        return result["data"]

    repo, = probe({"op": "catalog"})
    page = probe({"op": "read", "identity": repo["identity"],
                  "request": {"repo": 0, "scope": "HEAD", "offset": 0, "mode": "page", "snapshot": None}})
    if (repo["name"] != "Map 1k" or repo["head"] != practice.HEADS["Map 1k"]
            or page["commits"][0]["sha"] != repo["head"] or len(page["commits"]) != 100):
        raise ValueError("Unexpected standalone history.")
    print("Verified one Practice checkout via the native folder reader. Picker not exercised.")
    return 0


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--folder", help="An exact local checkout root instead of a picker")
    mode.add_argument("--check", action="store_true", help="Check a synthetic folder without showing the picker")
    args = parser.parse_args()
    if not practice.APP.is_file():
        raise ValueError("Build the release app before opening a folder.")
    if args.check:
        base = practice.external_path(practice.dogfood_root() / "demos")
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
        folder = str(practice.prepare(base, False) / "repos" / "Map 1k")
    else:
        folder = choose() if args.folder is None else args.folder
        if not folder:
            return 0
        base = practice.dogfood_root()
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base, prefix="local-log-") as home:
        return launch(folder, home, args.check)


if __name__ == "__main__":
    os.umask(0o077)
    try:
        raise SystemExit(main())
    except (OSError, ValueError, subprocess.SubprocessError):
        raise SystemExit("Cannot open this local history. Check the exact folder and release build.") from None
