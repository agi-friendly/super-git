"""Verify the macOS app without activating a window or sending global input."""

import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time

import fixture


APP = Path("target/Super Git Incremental.app/Contents/MacOS/SuperGit")
PROBE = Path("target/ui-tests/Probe")


def read(path):
    return json.loads(path.read_text())


def snapshot(root, output):
    state = {name: fixture.snapshot(root / name) for name in fixture.TREES}
    output.write_text(json.dumps(state, indent=2, sort_keys=True) + "\n")
    return state


def launch(binary, root, evidence, home, folder=None, actions="", tabs=(), overview=False):
    # The reader inherits neither the developer's Git configuration nor their
    # saved CLI registry. Each launch is a new process using only this session.
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(root / ".home"),
        "XDG_CONFIG_HOME": str(root / ".home"),
        "GIT_CONFIG_NOSYSTEM": "1",
        "SUPER_GIT_HOME": str(root / ".home" / "cli"),
        "SUPER_GIT_DESKTOP_HOME": str(home),
        "SUPER_GIT_DEMO_ROOT": str(root),
        "FIXTURE": str(root),
        "EVIDENCE": str(evidence),
        "ACTIONS": actions,
    }
    args = [binary, "--check"]
    if overview:
        args.append("--overview")
    if folder:
        args.append(root / folder)
    if tabs:
        args += ["--tabs", *(root / name for name in tabs)]
    env["STARTED"] = str(time.time())
    result = subprocess.run(args, env=env, check=True, timeout=30, stdout=subprocess.PIPE, text=True)
    return result.stdout


def verify_rows(screen, reference, selected):
    commits = reference["commits"]
    assert screen["viewing"].endswith("·    " + reference["branch"])
    assert screen["selected"] == selected
    assert len(screen["rows"]) == len(commits)
    assert len(screen["graph"]) == len(commits)
    # Follow actual outgoing lanes, including the lane still open at row 100.
    lanes = {}
    for row, graph, expected in zip(screen["rows"], screen["graph"], commits):
        assert {key: row[key] for key in expected} == expected
        if lanes:
            assert lanes.pop(graph["node"]) == row["sha"]
        edges = dict(graph["links"])
        assert lanes.keys() == edges.keys()
        lanes = {edges[i]: sha for i, sha in lanes.items()}
        assert len(graph["parents"]) == len(expected["parents"])
        for lane, sha in zip(graph["parents"], expected["parents"]):
            assert lanes.setdefault(lane, sha) == sha
    assert not lanes
    if selected >= 0:
        assert screen["sha"].endswith(commits[selected]["sha"])
        for parent in commits[selected]["parents"]:
            assert parent in screen["parents"]


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    fixture.create(root)
    expected = read(root / "expected.json")
    assert len(expected["atlas"]["commits"]) > 100
    assert len(expected["atlas"]["commits"][0]["parents"]) == 2
    before = snapshot(root, output / "before.json")
    samples = {"first": [], "restore": [], "switch": []}
    for trial in range(3):
        evidence = output / f"run-{trial + 1}"
        evidence.mkdir()
        home = evidence / "state"

        def screen(name):
            return read(evidence / (name + ".json"))

        launch(PROBE, root, evidence, home, "atlas",
               "merge|more|all|cross|boundary|Atlas Review|review|Atlas Notes|notes|"
               "open comet|comet|Atlas Review|back|more|full|cross|chosen|Atlas Review|reselected")
        assert len(screen("merge")["rows"]) == 100
        verify_rows(screen("all"), expected["atlas"], 0)
        verify_rows(screen("boundary"), expected["atlas"], 100)
        verify_rows(screen("comet"), expected["comet"], 0)
        verify_rows(screen("full"), expected["Atlas Review"], 0)
        verify_rows(screen("chosen"), expected["Atlas Review"], 100)
        verify_rows(screen("reselected"), expected["Atlas Review"], 100)
        for key, folder in [("review", "Atlas Review"), ("notes", "Atlas Notes"),
                            ("comet", "comet"), ("back", "Atlas Review")]:
            result = screen(key)
            assert result["target"] == screen("merge")["target"] == "atlas    ·    main"
            assert result["rows"][0]["sha"] == expected[folder]["commits"][0]["sha"]
            assert folder in result["viewing"]
            samples["switch"].append(result["elapsed_ms"])

        saved = read(home / "session.json")
        active = saved["visits"][0]
        assert active["location"]["path"] == str(root / "Atlas Review")
        assert saved["target"]["path"] == str(root / "atlas")
        assert saved["target"]["gitDir"] != active["location"]["gitDir"]
        assert saved["target"]["family"] == active["location"]["family"]
        assert active["selection"] == expected["Atlas Review"]["commits"][100]["sha"]

        launch(PROBE, root, evidence, home, actions="restored")
        verify_rows(screen("restored"), expected["Atlas Review"], 100)
        assert screen("restored")["target"] == screen("merge")["target"]
        assert read(home / "session.json") == saved
        samples["first"].append(screen("merge")["elapsed_ms"])
        samples["restore"].append(screen("restored")["elapsed_ms"])

    # Run the shipped entrypoint, including a second launch without arguments.
    normal = output / "bundle-state"
    assert expected["atlas"]["commits"][0]["sha"] in launch(APP, root, evidence, normal, "atlas")
    assert expected["atlas"]["commits"][0]["sha"] in launch(APP, root, evidence, normal)
    assert active["selection"] in launch(APP, root, evidence, home)
    assert active["selection"] in launch(APP, root, evidence, home, "Atlas Review/subfolder")

    launch(PROBE, root, evidence, output / "empty-state", "empty", "empty")
    verify_rows(screen("empty"), expected["empty"], -1)
    assert "No commits yet" in screen("empty")["status"]

    # Stale session copies keep the clean fixture available for exact comparison.
    for case in ("missing-path", "missing-commit", "wrong-family", "missing-target"):
        fault = output / case
        fault.mkdir()
        stale = read(home / "session.json")
        visit = stale["visits"][0]
        if case == "missing-path":
            visit["location"]["path"] = str(root / "moved-away")
        elif case == "missing-commit":
            visit["selection"] = "e" * 40
        elif case == "missing-target":
            stale["target"]["path"] = str(root / "moved-away")
        else:
            visit["location"]["family"] = "sha256:" + "0" * 64
        (fault / "session.json").write_text(json.dumps(stale))
        launch(PROBE, root, evidence, fault, actions=case)
        result = screen(case)
        if case == "missing-target":
            assert "Unavailable" in result["target"]
            verify_rows(result, expected["Atlas Review"], 100)
        else:
            assert result["selected"] == -1 and not result["sha"]
            assert {"missing-path": "Folder missing", "wrong-family": "identity changed",
                    "missing-commit": visit["selection"]}[case] in result["status"]
        assert read(fault / "session.json") == stale

    assert snapshot(root, output / "after.json") == before
    (output / "timings.json").write_text(json.dumps(samples, indent=2) + "\n")
    for name, values in samples.items():
        print(f"{name} n={len(values)} median={statistics.median(values):.1f} ms "
              f"range={min(values):.1f}–{max(values):.1f} ms")
    print("Verified Git rows, graph edges, keyboard navigation, target, restoration, "
          "empty and unavailable states. All five snapshots match.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
