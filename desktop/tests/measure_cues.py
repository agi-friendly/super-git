"""Time the packaged path reader end-to-end on a disposable checkout."""

import json
from pathlib import Path
import statistics
import sys
import time

from fixture import commit, git
from morning_fixture import track_main
from verify_commit import init_repo, invoke
from verify_cues import Checks, CUES, walk
from verify_locate import snapshot


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    home = root / ".home"
    home.mkdir(parents=True)
    tree = root / "example"
    init_repo(tree)
    for step in range(100):
        commit(tree, "route.md", f"Route {step}", step)
    git(tree, "switch", "-qc", "sample")
    for step in range(100, 150):
        commit(tree, "route.md", f"Route {step}", step)
    git(tree, "switch", "-q", "main")
    track_main(tree, "sample")
    before = snapshot(root)
    checks = Checks(root)
    results = {}
    for label, incoming, size in (("head-1", False, 1), ("head-100", False, 100), ("incoming-50", True, 50)):
        shas = walk(tree, "HEAD..@{upstream}" if incoming else "HEAD")[:size]
        assert len(shas) == size
        request = dict(checks.checkout(tree, incoming=incoming), offset=0, shas=shas, prefixes=["route.md"])
        samples = []
        for _ in range(5):
            start = time.perf_counter()
            result = invoke(home, CUES, request)
            samples.append(round((time.perf_counter() - start) * 1000, 1))
            rows = result["data"]["rows"]
            assert [row["sha"] for row in rows] == shas
            assert all(row["matches"] == ["route.md"] and not row["error"] for row in rows)
        results[label] = dict(samples_ms=samples, median_ms=statistics.median(samples))
    assert snapshot(root) == before
    (output / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps(results))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/measure_cues.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
