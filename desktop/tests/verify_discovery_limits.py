"""Verify overlapping scopes, cancellation and a stalled read without a real remote."""

import json
import os
import shutil
import subprocess
import time

from discovery_fixture import snapshot
from dogfood import qa_output
from manager_fixture import build_family
from verify import PROBE, read


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root, screens, state = output / "repos", output / "screens", output / "state"
    inner = root / "region/inlet"
    inner.mkdir(parents=True)
    screens.mkdir()
    home = root / ".home"
    home.mkdir()
    (inner / ".home").mkdir()
    main = root / "region/headland"
    linked = inner / "Ferry Review"
    build_family(main, linked, "feature/tides", "western harbor")
    before = snapshot(root)

    def launch(binary, profile, actions):
        env = {
            "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(profile),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens),
            "ACTIONS": actions, "STARTED": str(time.time()),
        }
        subprocess.run([binary, "--check", "--workspace"], env=env, cwd=home, check=True, timeout=45)

    def screen(name):
        return read(screens / (name + ".json"))

    # The narrower root cannot authorize the linked admin directory. It
    # must neither leak the outside family nor suppress a later valid match.
    launch(PROBE, state, "blank|manager|start|m-add region/inlet|inner|m-scan|rejected|"
           "m-scan-back|closed|m-add region/inlet;region|pair|m-scan|both|"
           "m-scan-pick region/inlet/Ferry Review|selected|m-register|approved|m-work|back")
    assert not screen("rejected")["scanNew"]
    assert {r["path"] for r in screen("rejected")["scanRows"]} == {str(linked)}
    assert sorted(screen("both")["scanNew"]) == sorted([str(main), str(linked)])
    assert screen("approved")["mgrRegistered"] == [str(linked)]
    launch(PROBE, state, "again|manager|opened|m-rescan 0|all|m-scan-back|dismissed|m-work|ready")
    assert screen("all")["scanNew"] == [str(main)]
    assert screen("ready")["mgrRegistered"] == [str(linked)]
    assert snapshot(root) == before

    # Only a disposable copy of the UI driver gets this controlled, slow
    # stand-in. The shipped helper, app and checkout stay untouched.
    tools = output / "isolated"
    tools.mkdir()
    runner = tools / "Probe"
    shutil.copy2(PROBE, runner)
    helper = tools / "desktop-catalog"
    helper.write_text("#!/bin/sh\nexec /bin/sleep 35\n")
    helper.chmod(0o700)
    started = time.monotonic()
    launch(runner, output / "slow-state", "empty|manager|browse|m-add region|offer|m-scan|timeout|"
           "m-scan-back|discard|m-work|done")
    elapsed = time.monotonic() - started
    timeout = screen("timeout")
    assert 14 <= elapsed < 34 and "Time limit" in timeout["scanPartial"]
    assert not timeout["scanNew"] and not timeout["scanCanRegister"]
    assert not screen("done")["mgrRegistered"] and not screen("done")["mgrRoots"]
    assert snapshot(root) == before
    result = dict(overlap=True, timed_out=True, seconds=elapsed, unchanged=True, entries=len(before))
    (output / "limits.json").write_text(json.dumps(result, indent=2))
    print("Verified overlapping roots, no sibling adoption and the 15-second read budget.")


if __name__ == "__main__":
    run(qa_output())
