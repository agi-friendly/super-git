"""Populate an explicitly labeled example checkpoint only in a new demo."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time

from dogfood import external_path, fixture_path
from checkpoint_fixture import advance, create
from verify_refs import CHECKOUT


def prepare(demo, binaries):
    root, state = demo / "repos", demo / "state"
    external_path(root)
    external_path(state).mkdir(mode=0o700, parents=True, exist_ok=False)
    create(root)
    home = root / ".home"
    env = {"PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
           "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1"}

    def read(tool, payload):
        data = subprocess.check_output([binaries / tool], cwd=home, env=env, timeout=20,
                                       input=json.dumps(payload).encode())
        return json.loads(data)["data"]

    def store(name, data):
        with (state / name).open("x") as file:
            os.fchmod(file.fileno(), 0o600)
            json.dump(data, file)

    page = read("desktop-reader", dict(path=str(root / "atlas"), metadata_only=True))
    query = {field: page[field] for field in (*CHECKOUT, "head", "branch")}
    query.update(scope={"kind": "all"}, offset=0)
    initial = read("desktop-checkpoint", {"request": query})["current"]
    identity = dict(path=page["path"], gitDir=page["git_dir"], family=page["family"],
                    instance=page["instance"], branch=page["branch"], scope=query["scope"])
    # JSONEncoder's default Date epoch is 2001-01-01 UTC. This timestamp is
    # presentational. Only the Git reachability comparison determines New.
    entry = dict(identity=identity, checkpoint=initial, date=time.time() - 978307200, example=True)
    store("review-checkpoints.json", dict(version=1, entries=[entry]))
    key = page["family"] + "/" + page["instance"]
    cues = dict(enabled=True, authors="", subjects="", noKey=False, paths={key: ["shared"]})
    store("session.json", dict(visits=[], cues=cues))
    advance(root)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Usage: python3 -B desktop/tests/checkpoint_demo.py <demo-directory> <helper>")
    prepare(fixture_path(sys.argv[1]), Path(sys.argv[2]).resolve())
