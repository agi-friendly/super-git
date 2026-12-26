"""Keep the disposable HTTPS service alive only for this app process."""

import argparse
import json
import os
from pathlib import Path
import subprocess

from dogfood import external_path, fixture_path
from https_fixture import Server, TABS
from incremental_fixture import IncrementalServer


def run(demo, binary, check, incremental=False):
    demo = external_path(demo)
    for name in ("state", "cli"):
        external_path(demo / name)
    root = demo / "repos"
    service = IncrementalServer(root) if incremental else Server(root)
    if incremental:
        service.auto_advance = True
    with service as server:
        home = str(root / ".home")
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "SUPER_GIT_DESKTOP_HOME": str(demo / "state"), "SUPER_GIT_HOME": str(demo / "cli"),
            "SUPER_GIT_DEMO_ROOT": str(root), "SUPER_GIT_TEST_CA": str(server.ca),
            "SUPER_GIT_TEST_ORIGIN": server.base,
        }
        args = [binary]
        if check:
            args.append("--check")
        args += ["--https-demo", "--overview", "--tabs", *(root / name for name in TABS)]
        # Use an anonymous pipe. Neither the process listing nor inherited
        # child environments should contain the disposable login.
        login = json.dumps({"username": server.username, "token": server.token}).encode()
        return subprocess.run(args, env=env, input=login).returncode


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("demo")
    parser.add_argument("binary", type=Path)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--incremental", action="store_true")
    options = parser.parse_args()
    raise SystemExit(run(fixture_path(options.demo), options.binary.resolve(), options.check, options.incremental))
