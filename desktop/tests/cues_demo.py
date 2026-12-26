"""Seed only a new disposable session, using the clone identity reported by Git."""

import json
import os
from pathlib import Path
import subprocess
import sys

from dogfood import external_path, fixture_path
from cue_fixture import create


def prepare(demo, reader):
    root = demo / "repos"
    state = demo / "state"
    external_path(root)
    external_path(state).mkdir(mode=0o700, parents=True, exist_ok=False)
    create(root)
    home = str(root / ".home")
    env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
           "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1"}
    response = subprocess.check_output([reader], cwd=home, env=env, timeout=20,
                                       input=json.dumps({"path": str(root / "atlas")}).encode())
    atlas = json.loads(response)["data"]
    key = atlas["family"] + "/" + atlas["instance"]
    cues = dict(enabled=True, authors="Mira Park", subjects="Compatibility", noKey=True,
                paths={key: ["shared"]})
    with (state / "session.json").open("x") as file:
        os.fchmod(file.fileno(), 0o600)
        json.dump(dict(visits=[], cues=cues), file)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Usage: python3 -B desktop/tests/cues_demo.py <demo-directory> <helper>")
    prepare(fixture_path(sys.argv[1]), Path(sys.argv[2]).resolve())
