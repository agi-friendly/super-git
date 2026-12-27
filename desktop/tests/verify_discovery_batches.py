"""Verify bounded, family-aware approvals in a single native discovery review."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from verify import PROBE, read


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    families = []
    # The fourth family straddles the discovery step. A 100-row cut would
    # also split it during approval. Each family repeats the same names.
    for number, count in enumerate((26, 26, 26, 26, 21)):
        folder = root / "projects" / f"{number} Harbor"
        main = folder / "atlas"
        checkout(main)
        members = [main]
        for i in range(1, count):
            child = folder / f"별빛 {i:02}"
            git(main, "worktree", "add", "-q", "-b", f"route/{i:02}", str(child))
            members.append(child)
        families.append(members)
    for label in ("Broken East", "Broken West"):
        folder = root / "projects" / label
        folder.mkdir()
        (folder / ".git").write_text("invalid pointer\n")
    return families


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    screens = output / "screens"
    screens.mkdir()
    root = output / "repos"
    state = output / "state"
    groups = create(root)
    expected = {str(tree) for family in groups for tree in family}
    first = {str(tree) for family in groups[:3] for tree in family}
    home = str(root / ".home")
    before = snapshot(root)

    def launch(actions, binary=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens),
            "STARTED": str(time.time()), "ACTIONS": actions,
        }
        subprocess.run([binary, "--check", "--workspace"], env=env, cwd=home, check=True, timeout=180)

    def screen(name):
        return read(screens / (name + ".json"))

    def registered():
        manager = read(state / "session.json")["manager"]
        return {item["location"]["path"] for item in manager["entries"]}

    # Drift is fixture setup only. No Git command runs while the app checks
    # a batch, and the gate pauses the app before the next approval.
    actions = (
        "empty|manager|catalog|m-add projects|root|m-scan|page|"
        "m-scan-family projects/0 Harbor/별빛 03|family|m-scan-continue|continued|"
        "m-scan-every|queued|m-register-stop|stopped|m-register|partial|"
        "m-register-drift|refused|m-scan-pick projects/4 Harbor/별빛 20|trimmed|"
        "m-register|saved|m-work|back"
    )
    changed = groups[-1][-1]
    with ThreadPoolExecutor(max_workers=1) as pool:
        future = pool.submit(launch, actions)
        deadline = time.monotonic() + 115
        while not (screens / "partial.json").exists():
            if future.done():
                future.result()
                raise AssertionError("No approved batch")
            assert time.monotonic() < deadline
            time.sleep(0.02)
        assert registered() == first
        assert snapshot(root) == before
        git(changed, "switch", "-q", "--detach", "HEAD")
        after_switch = snapshot(root)
        (screens / "continue").touch()
        future.result()

    assert screen("page")["scanMarkers"] == 100 and not screen("page")["scanChecked"]
    group = set(map(str, groups[0]))
    assert set(screen("family")["scanChecked"]) == group
    continued = screen("continued")
    assert continued["scanMarkers"] == 127 and len(continued["scanNew"]) == 125
    assert sum(row["status"] == "Skipped" for row in continued["scanRows"]) == 2
    assert set(continued["scanChecked"]) == group
    assert screen("queued")["scanFocused"] == str(groups[0][0])
    for name in ("queued", "stopped"):
        row = screen(name)
        assert set(row["scanChecked"]) == expected and set(row["scanNext"]) == first
        assert not row["mgrRegistered"] and not row["scanCanTrack"]
    assert screen("stopped")["scanSummary"] == "Nothing saved"
    for name in ("partial", "refused", "trimmed"):
        row = screen(name)
        assert row["scanCompleted"] == 78 and row["scanMarkers"] == 127
        assert set(row["mgrRegistered"]) == first and set(row["scanNew"]) == expected - first
        pending = expected - first
        if name == "trimmed":
            pending.remove(str(changed))
        assert set(row["scanChecked"]) == pending and set(row["scanNext"]) == pending
    assert "78 saved earlier" in screen("refused")["scanSummary"]
    assert "changed" in screen("refused")["scanNote"].lower()
    assert registered() == expected - {str(changed)} == set(screen("saved")["mgrRegistered"])
    assert not screen("back")["mgrTabs"] and not screen("back")["mgrGroups"]
    assert snapshot(root) == after_switch
    launch("", CHECKOUT / "desktop/trial.command")
    assert registered() == expected - {str(changed)} and snapshot(root) == after_switch
    # Forget is independent of a registration shortcut. Neither the
    # family button nor bulk selection can bring a forgotten member back.
    hidden = groups[-1][-2]
    relative = hidden.relative_to(root)
    choice = changed.relative_to(root)
    launch(f"known|manager|reopen|m-find {relative}|match|m-select {relative}|highlight|"
           "m-forget|prompt|m-confirm|hidden|m-rescan 0|first|m-scan-continue|complete|"
           f"m-scan-focus {relative}|forgotten|m-scan-family {choice}|included|"
           f"m-scan-family {choice}|cleared|m-scan-all|bulk|"
           "m-scan-back|cancelled|m-work|returned")
    assert set(screen("complete")["scanNew"]) == {str(changed), str(hidden)}
    assert screen("forgotten")["scanFocused"] == str(hidden) and not screen("forgotten")["scanCanTrack"]
    for name in ("included", "bulk"):
        assert screen(name)["scanChecked"] == [str(changed)]
    assert not screen("cleared")["scanChecked"]
    assert registered() == expected - {str(changed), str(hidden)}
    assert snapshot(root) == after_switch
    report = dict(markers=127, eligible=125, skipped=2, families=5, approved=[78, 46],
                  refused=47, remaining=1, stopped=True, forgotten_excluded=True,
                  entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified 127 markers, 125 selected, approval by family, Stop, branch drift and retry without rescanning.")


if __name__ == "__main__":
    run(qa_output())
