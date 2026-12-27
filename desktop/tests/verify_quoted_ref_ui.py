"""Compare direct registration and discovery with Git-quoted upstream refs."""

import json
import os
import subprocess
import time

from discovery_fixture import entry, snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from manager_fixture import build_family
from verify import PROBE, read
from verify_discovery_parity_ui import disconnect, identities


FAMILIES = (("north", "별빛", "harbor-#42"), ("south", "바다", "ferry;v2"))


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    expected = {}
    for side, remote, upstream in FAMILIES:
        folder = root / "projects" / side
        main, linked, missing = folder / "atlas", folder / "Map Review", folder / "Archive"
        branch = f"review/{side}"
        build_family(main, linked, branch, side)
        git(main, "worktree", "add", "-q", "-b", f"archive/{side}", str(missing))
        disconnect(root, missing.relative_to(root), f"retired-{side}")

        # Use Git's writer so the fixture exercises actual comment quoting.
        # The upstream label must never replace either checkout's local branch.
        git(main, "config", f"remote.{remote}.url", "offline-example")
        for name, tree in (("main", main), (branch, linked)):
            ref = f"refs/heads/{upstream}" if tree == main else f"refs/heads/{name}/{upstream}"
            git(main, "check-ref-format", ref)
            git(main, "config", f"branch.{name}.remote", remote)
            git(main, "config", f"branch.{name}.merge", ref)
            assert git(main, "config", "--get", f"branch.{name}.merge").decode().strip() == ref
            assert f'merge = "{ref}"' in (main / ".git/config").read_text()
            expected[str(tree)] = entry(tree)
    return expected


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, screens = output / "repos", output / "screens"
    screens.mkdir()
    expected = create(root)
    healthy = sorted(expected)
    broken = sorted(str(root / "projects" / side / "Archive") for side, _, _ in FAMILIES)
    before = snapshot(root)
    home = root / ".home"

    def launch(profile, actions, binary=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "TMPDIR": str(output),
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "SUPER_GIT_DESKTOP_HOME": str(output / profile), "FIXTURE": str(root),
            "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
        }
        result = subprocess.check_output([binary, "--check", "--workspace"], cwd=home,
                                         env=env, text=True, timeout=90)
        assert snapshot(root) == before
        return result

    def screen(name):
        return read(screens / (name + ".json"))

    launch("direct", "blank|manager|catalog|m-add projects/north/atlas;projects/south/Map Review|first|"
           "m-add projects/south/atlas;projects/north/Map Review|second|"
           "m-add projects/north/Archive;projects/south/Archive|missing|m-work|done")
    assert sorted(screen("first")["mgrAccepted"] + screen("second")["mgrAccepted"]) == healthy
    assert sorted(screen("missing")["mgrRejected"]) == broken
    direct = identities(read(output / "direct/session.json"))
    assert sorted(direct) == healthy
    for path, row in direct.items():
        source = expected[path]
        assert row["gitDir"] == source["git_dir"] and row["main"] == source["main"]
        assert row["branch"] == source["branch"]

    # Registering one child must leave the primary and the other family unchecked.
    child = "projects/south/Map Review"
    selected = str(root / child)
    launch("scan", "empty|manager|browse|m-add projects|offer|m-scan|found|"
           f"m-scan-pick {child}|one|m-register|single|m-rescan 1|remaining|"
           "m-scan-all|three|m-register|registered|m-find review/south|match|"
           f"m-open {child}|opened|cue-pick 1|reading")
    found = screen("found")
    assert found["scanMarkers"] == 6 and not found["scanPartial"]
    assert not found["mgrRegistered"] and not found["scanChecked"] and not found["scanCanRegister"]
    assert sorted(found["scanNew"]) == healthy and not found["scanReviewable"]
    assert screen("one")["scanChecked"] == screen("single")["mgrRegistered"] == [selected]
    remaining = [path for path in healthy if path != selected]
    assert sorted(screen("remaining")["scanNew"]) == sorted(screen("three")["scanChecked"]) == remaining
    assert screen("opened")["sha"].endswith(expected[selected]["head"])
    cursor = expected[selected]["commits"][1]["sha"]
    assert screen("reading")["sha"].endswith(cursor)

    launch("scan", "restart|manager|restored|m-rescan 1|complete|m-scan-back|back|m-work|returned")
    for name in ("found", "remaining", "complete"):
        skipped = [row for row in screen(name)["scanRows"] if row["status"] == "Skipped"]
        assert sorted(row["path"] for row in skipped) == broken
        assert all("missing" in row["detail"].lower() and "metadata" in row["detail"].lower()
                   for row in skipped)
    complete = screen("complete")
    assert not complete["scanNew"] and not complete["scanReviewable"]
    assert sorted(row["path"] for row in complete["scanRows"] if row["status"] == "Registered") == healthy
    for name in ("restart", "returned"):
        assert screen(name)["sha"].endswith(cursor) and screen(name)["mgrTarget"] == selected
    assert cursor in launch("scan", "", CHECKOUT / "desktop/trial.command")
    session = read(output / "scan/session.json")
    assert identities(session) == direct
    assert all(row["discoveredIn"]["path"] == str(root / "projects") for row in session["manager"]["entries"])
    assert session["space"] == [selected]
    result = dict(direct_matches=len(direct), missing=len(broken), scoped_first=1, restored=cursor,
                  fingerprint_entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified four quoted upstream checkouts, two missing admins, selective registration and log restart.")


if __name__ == "__main__":
    run(qa_output())
