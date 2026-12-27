"""Keep the discovery check, registration, root and tab limits independent."""

import json
import os
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from verify import PROBE, read
from verify_discovery_parity import configure


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    home, root, screens = output / "home", output / "repos", output / "screens"
    home.mkdir()
    screens.mkdir()
    paths = [root / "routes" / f"guide-{index:03}" for index in range(100)]
    for tree in paths:
        checkout(tree)
    last = root / "arrival" / "guide-100"
    checkout(last)
    configure(last)
    parents = [f"region-{i:02}" for i in range(33)]
    for name in parents:
        (root / name).mkdir()
    before = snapshot(root)
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "TMPDIR": str(output),
        "SUPER_GIT_HOME": str(home / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "FIXTURE": str(root), "EVIDENCE": str(screens),
    }

    def launch(profile, actions, args=()):
        settings = dict(env, SUPER_GIT_DESKTOP_HOME=str(output / profile),
                        STARTED=str(time.time()), ACTIONS=actions)
        subprocess.run([PROBE, "--check", "--workspace", *args], env=settings, cwd=home,
                       check=True, timeout=120)
        assert snapshot(root) == before

    def screen(name):
        return read(screens / (name + ".json"))

    launch("catalog", "empty|manager|blank|m-add routes|one|m-scan|hundred|m-scan-back|back|"
           "m-add routes;arrival|two|m-scan|page|m-scan-all|all|m-scan-continue|more|"
           "m-scan-pick arrival/guide-100|limit|m-register|approved")
    assert len(screen("hundred")["scanNew"]) == 100 and not screen("hundred")["scanCanContinue"]
    assert len(screen("page")["scanNew"]) == 100 and screen("page")["scanRemaining"] == 1
    assert len(screen("more")["scanNew"]) == 101 and len(screen("more")["scanChecked"]) == 100
    expected = sorted(map(str, paths))
    for name in ("all", "more", "limit"):
        assert sorted(screen(name)["scanChecked"]) == expected, name
    assert sorted(screen("approved")["mgrRegistered"]) == expected
    launch("catalog", "again|manager|catalog|m-rescan 0|again-page|m-scan-continue|one-more|"
           "m-scan-all|choose-last|m-register|complete")
    assert screen("one-more")["scanNew"] == [str(last)]
    assert sorted(screen("complete")["mgrRegistered"]) == sorted(expected + [str(last)])

    # Saving additional roots must not partially add them or overwrite the
    # first 32, even when a separate search of the new folder is permitted.
    launch("roots", "start|manager|roots|m-add " + ";".join(parents[:32]) + "|offer|"
           "m-scan|accept|m-save-root|saved|m-add region-32|extra|m-scan|extra-root|"
           "m-save-root|blocked|m-scan-back|kept")
    assert "32" in screen("blocked")["scanNote"] and screen("blocked")["scanSummary"] == "Nothing saved"
    for name in ("saved", "blocked", "kept"):
        assert screen(name)["mgrRoots"] == [str(root / folder) for folder in parents[:32]], name
        assert not screen(name)["mgrRegistered"], name

    tabs = list(map(str, paths[:32]))
    launch("tabs", "full|manager|known|m-add routes/guide-032|registered|m-work|home|"
           "tab-plus|choices|plus-find guide-032|closed|plus-find guide-031|open|plus-enter|switched",
           ["--tabs", *tabs])
    assert screen("full")["mgrTabs"] == tabs
    assert screen("closed")["plusRows"] == [str(paths[32])] and not screen("closed")["plusCanOpen"]
    assert screen("open")["plusCanOpen"] and screen("switched")["mgrTab"] == 31
    launch("tabs", "restart|close-tab|fewer|tab-plus|rows|plus-find guide-032|free|plus-open|last")
    assert screen("restart")["mgrTabs"] == tabs and screen("restart")["mgrTab"] == 31
    assert len(screen("fewer")["mgrTabs"]) == 31 and screen("free")["plusCanOpen"]
    assert screen("last")["mgrTabs"] == tabs[:31] + [str(paths[32])]
    assert screen("last")["mgrTarget"] == tabs[0]
    result = dict(checked=101, first=100, roots=32, tabs=32, unchanged=True, entries=len(before))
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified 100/101 checks and approvals, 32/33 saved roots and tabs with stable Git state.")


if __name__ == "__main__":
    run(qa_output())
