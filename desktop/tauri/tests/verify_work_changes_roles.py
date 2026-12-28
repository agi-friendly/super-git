"""Exercise launch boundaries with disposable examples and no visible windows."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))
import sealed_changes as app
import practice


def main():
    if not __debug__ or len(sys.argv) != 1:
        raise SystemExit("Use assertions and no command-line arguments.")
    base = practice.dogfood_root()
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    private = Path(tempfile.mkdtemp(prefix="work-role-", dir=base))
    os.environ["SUPER_GIT_DOGFOOD_ROOT"] = str(private)
    root, env = app.setup()
    proof = app.issue(root, env)
    profile = root.parent / "profile"
    refused = 0

    def deny(options, environment, data=b""):
        nonlocal refused
        result = subprocess.run([app.APP, *options], cwd=environment["HOME"], env=environment,
                                input=data, capture_output=True, timeout=20)
        assert result.returncode == 2 and not result.stdout
        refused += 1

    for mode in ("--probe", "--worker", "--worktree-reader", "--family-observer", "--folder",
                 "--organizer", "--manager-practice", "--practice", "--verify-copy",
                 "--copy-appkit", "--workspace-writer", "--fetch-practice", "--selected-practice"):
        deny([mode], env)
    deny(["--check", "--work-changes", "other"], env, proof)
    for payload in (proof[:-1], proof + b"0", proof[32:] + proof[:32]):
        deny(["--check", "--work-changes"], env, payload)
    assert not any(profile.iterdir())

    # Even the manual-role refusal uses a new, empty external directory.
    manual, manual_env = app.setup(manual=True)
    manual_proof = app.issue(manual, manual_env)
    deny(["--check", "--work-changes"], manual_env, manual_proof)
    assert not any((manual.parent / "profile").iterdir())

    # A failed restart cannot replace a damaged profile or replay any action.
    result = json.loads(app.run(root, env, "--work-changes", proof, check=True))
    assert result["ok"] and result["primary"]["observations"]["restart"] is False
    state = profile / "workspace.json"
    saved = state.rename(profile / "saved-session")
    old = saved.read_bytes()
    bad = b'{"version":1,"members":['
    with state.open("xb") as stream:
        stream.write(bad)
    deny(["--check", "--work-changes"], env, proof)
    assert state.read_bytes() == bad and saved.read_bytes() == old
    assert proof == app.issue(root, env) and manual_proof == app.issue(manual, manual_env)
    print(json.dumps(dict(refused=refused, corrupt_preserved=True, manual_untouched=True)))


if __name__ == "__main__":
    os.umask(0o077)
    main()
