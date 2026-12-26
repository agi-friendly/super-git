"""Drive explicit folder discovery, review and rescan on synthetic local checkouts."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import time

from discovery_fixture import DEPTH_LIMIT, NEW_ARRIVAL, TABS, WORKSHOP, add_new, create, snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from verify import PROBE, read


MESSAGE = "Review the harbor route"


def run(output):
    output.mkdir(parents=True)
    root, screens, state = output / "repos", output / "screens", output / "state"
    screens.mkdir()
    expected = create(root)
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "FIXTURE": str(root), "EVIDENCE": str(screens),
    }

    def paths(*names):
        return [str(root / name) for name in names]

    def screen(name):
        return read(screens / (name + ".json"))

    def launch(actions, binary=PROBE):
        settings = dict(env, ACTIONS=actions, STARTED=str(time.time()))
        result = subprocess.run([binary, "--check", "--workspace"], cwd=home, env=settings,
                                check=True, text=True, stdout=subprocess.PIPE, timeout=90)
        return result.stdout

    def saved():
        return read(state / "session.json")

    def unchanged_layout(baseline):
        now = saved()
        for key in ("target", "visits", "space", "drafts"):
            assert now[key] == baseline[key], key
        for key in ("spaces", "favorites", "active", "viewing"):
            assert now["manager"][key] == baseline["manager"][key], key

    # Selecting two parent folders must not silently choose their children.
    original = snapshot(root)
    launch("empty|manager|initial|m-add north;south;별빛 정원|mixed|m-scan|parents|"
           "m-scan-pick north/atlas|one|m-scan-pick south/Atlas Review|two|m-register|approved|"
           "m-star north/atlas|starred|m-row-open north/atlas|opened")
    parents = paths("north", "south")
    direct = set(paths(*TABS[4:]))
    assert screen("mixed")["mgrSearchable"] == parents
    assert not screen("mixed")["mgrRejected"] and screen("mixed")["mgrAccepted"] == paths(TABS[4])
    assert screen("parents")["scanRoots"] == parents
    assert set(screen("parents")["scanNew"]) == set(paths(*TABS[:4]))
    assert not screen("parents")["scanChecked"] and not screen("parents")["scanCanRegister"]
    assert set(screen("parents")["mgrRegistered"]) == direct and not screen("parents")["mgrRoots"]
    assert screen("two")["scanSelectAll"] == -1 and screen("two")["scanChecked"] == paths(TABS[0], TABS[3])
    assert screen("approved")["mgrRoots"] == parents
    approved = direct | set(paths(TABS[0], TABS[3]))
    assert set(screen("approved")["mgrRegistered"]) == approved
    assert screen("opened")["sha"].endswith(expected[TABS[0]]["head"])
    launch("resume|type " + MESSAGE + "|typed|pick 0|draft|manager|prior|m-rescan 1|north|"
           "m-scan-back|returned|m-check 별빛 정원|pair|m-as|name|m-name Coast|named|m-apply|saved|"
           "tab 1|reading|cue-pick 2|older")
    assert set(screen("prior")["mgrRegistered"]) == approved
    assert screen("north")["scanNew"] == paths(TABS[1])
    assert screen("north")["scanRoots"] == parents[:1]
    assert screen("older")["message"] == MESSAGE and screen("older")["files"] == ["draft.txt"]
    assert original == snapshot(root)

    # A cancelled search may show progress, but must never publish results.
    layout = saved()
    launch("reading-again|manager|ready|m-add workshop|request|m-scan-stop|stopped|m-scan-back|"
           "cancelled|m-scan|workshop|m-scan-all|selected|m-register|registered|m-work|work")
    stopped = screen("stopped")
    assert stopped["scanPartial"] == "Cancelled" and not stopped["scanCanRegister"]
    assert not stopped["scanCanRemember"] and screen("cancelled")["mgrRoots"] == parents
    view = screen("workshop")
    assert set(view["scanNew"]) == set(paths(*WORKSHOP))
    assert set(screen("selected")["scanChecked"]) == set(paths(*WORKSHOP))
    errors = {item["path"]: item["detail"] for item in view["scanRows"] if item["status"] == "Skipped"}
    for name in ("archive.git", "alias", "cycle/back", "symlink-admin", "broken-file", "broken-dir",
                 "external-pointer", "submodule"):
        assert str(root / "workshop" / name) in errors, (name, errors)
    assert set(screen("registered")["mgrRegistered"]) == approved | set(paths(*WORKSHOP))
    assert screen("registered")["mgrRoots"] == [*parents, *paths("workshop")]
    assert screen("work")["sha"] == screen("older")["sha"]
    assert original == snapshot(root)
    unchanged_layout(layout)

    # Publish one new checkout outside the interval attributed to the app.
    arrival = add_new(root)
    grown = snapshot(root)
    launch("new-launch|manager|no-auto|m-rescan 3|rescan|m-scan-back|unchosen|m-work|after")
    assert arrival["path"] not in screen("no-auto")["mgrRegistered"]
    assert screen("rescan")["scanNew"] == paths(NEW_ARRIVAL)
    assert not screen("rescan")["scanChecked"]
    assert arrival["path"] not in screen("unchosen")["mgrRegistered"]
    assert grown == snapshot(root)
    unchanged_layout(layout)
    launch("known|manager|open|m-rescan 3|again|m-scan-all|confirm|m-register|saved-new|"
           "m-rescan 3|deduplicated|m-scan-back|dismissed|m-work|still-reading")
    assert screen("saved-new")["mgrRegistered"].count(arrival["path"]) == 1
    assert not screen("deduplicated")["scanNew"] and not screen("deduplicated")["scanCanRegister"]
    assert screen("older")["sha"] in launch("", CHECKOUT / "desktop/trial.command")
    assert grown == snapshot(root)
    unchanged_layout(layout)

    # Re-adding an already discovered checkout must not opt into all the
    # worktrees that were explicitly left unchecked in the search.
    launch("return|manager|catalog|m-add north/atlas|repeat|m-work|unchanged")
    assert str(root / TABS[1]) not in screen("repeat")["mgrRegistered"]
    assert grown == snapshot(root)
    unchanged_layout(layout)

    # Supply a branch change while the preview is still on screen. The
    # review's exact identity and branch must survive until registration.
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, "drift|manager|ready-drift|m-rescan 1|candidate|"
                              "m-scan-all|pending|m-register-drift|refused|m-scan-back|back")
        deadline = time.monotonic() + 30
        while not (screens / "pending.json").exists():
            if pending.done():
                pending.result()
                raise AssertionError("No selection before drift")
            assert time.monotonic() < deadline
            time.sleep(0.02)
        assert snapshot(root) == grown
        git(root / TABS[1], "branch", "-m", "review/changed")
        drifted = snapshot(root)
        (screens / "continue").touch()
        pending.result()
    assert screen("refused")["scanSummary"] == "Nothing saved"
    assert "changed" in screen("refused")["scanNote"]
    assert str(root / TABS[1]) not in screen("back")["mgrRegistered"]
    assert snapshot(root) == drifted

    # Stop at the first checkout even inside a longer tree. Count bounds
    # separately from depth, and never hide a partial result as an empty scan.
    for name in ("many", "markers", "files"):
        (root / name).mkdir()
    for i in range(2001):
        (root / "many" / str(i)).mkdir()
    for i in range(101):
        (root / "markers" / str(i) / ".git").mkdir(parents=True)
    for i in range(20001):
        (root / "files" / str(i)).touch()
    bounds = snapshot(root)
    launch("limits|manager|bounded|m-add depth|deep|m-scan|depth-limit|m-scan-back|d1|"
           "m-add many|many|m-scan|directory-limit|m-scan-back|d2|m-add markers|markers|"
           "m-scan|checkout-limit|m-scan-back|d3|m-add files|files|m-scan|entry-limit|m-scan-back|d4")
    assert screen("depth-limit")["scanNew"] == paths(DEPTH_LIMIT)
    assert screen("directory-limit")["scanDirs"] == 2000
    for key in ("depth-limit", "directory-limit", "checkout-limit", "entry-limit"):
        assert screen(key)["scanPartial"] and not screen(key)["scanChecked"], key
    assert "Checkout limit" in screen("checkout-limit")["scanPartial"]
    assert screen("d4")["mgrRoots"] == [*parents, *paths("workshop")]
    assert snapshot(root) == bounds

    # A new folder at the old spelling is not the saved root. No automatic
    # deletion, fallback or adoption is permitted, even on a manual rescan.
    original_root = root / "workshop"
    original_root.rename(root / "disconnected")
    original_root.mkdir()
    git_target = original_root / "new-arrival"
    git_target.mkdir()
    git(git_target, "init", "-q", "-b", "main")
    replaced = snapshot(root)
    launch("moved|manager|missing|m-rescan 3|changed|m-scan-back|unchanged-roots|m-work|final")
    assert not screen("changed")["scanNew"] and screen("changed")["scanPartial"]
    assert not screen("changed")["scanCanRemember"] and not screen("changed")["scanCanRegister"]
    assert set(paths(*WORKSHOP, NEW_ARRIVAL)) <= set(screen("missing")["mgrMissing"])
    assert screen("unchanged-roots")["mgrRoots"] == [*parents, *paths("workshop")]
    assert snapshot(root) == replaced
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    unchanged_layout(layout)
    result = dict(initial_entries=len(original), after_arrival=len(grown), bounds_entries=len(bounds),
                  registered=len(screen("saved-new")["mgrRegistered"]), rejected=len(errors),
                  root_count=3, cancelled=True, approval_drift_refused=True, replaced_root_refused=True,
                  limits=[screen(n)["scanSummary"] for n in ("depth-limit", "directory-limit", "checkout-limit", "entry-limit")],
                  unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified discovery, selective registration, cancellation, four bounds, drift, rescan and replacement.")


if __name__ == "__main__":
    run(qa_output())
