"""Exercise real load-more callbacks when a same-tip branch changes."""
from concurrent.futures import ThreadPoolExecutor
import json
import time

from discovery_fixture import snapshot
from dogfood import qa_output
from fixture import git
from verify import PROBE, launch, read
from verify_history_boundary import create


def run(output):
    output.mkdir(mode=0o700, parents=True)
    evidence = {}
    for mode in ("head", "combined"):
        case = output / mode
        screens = case / "screens"
        screens.mkdir(parents=True)
        root = case / "repos"
        main, linked, _, _ = create(root)
        tabs = (main.name, linked.name)
        prefix = "start|type Keep my route|typed|staged|prepared|"
        if mode == "combined":
            prefix += "tab 1|other|pair|joined|"
        before = snapshot(root)
        with ThreadPoolExecutor(max_workers=1) as pool:
            job = pool.submit(launch, PROBE, root, screens, case / "state", tabs=tabs,
                              actions=prefix + "cue-pick 1|waiting|ref-drift-more|rejected")
            ready = screens / "waiting.json"
            deadline = time.monotonic() + 25
            while not ready.exists():
                if job.done():
                    job.result()
                assert time.monotonic() < deadline
                time.sleep(0.02)
            assert snapshot(root) == before
            # The fixture changes only the checked-out name. In combined
            # mode the second source fails after the first page was read.
            head = git(main, "rev-parse", "HEAD")
            git(main, "symbolic-ref", "HEAD", "refs/heads/alternate")
            assert git(main, "rev-parse", "HEAD") == head
            after = snapshot(root)
            (screens / "continue").touch()
            job.result()
        assert snapshot(root) == after
        initial = read(ready)
        blocked = read(screens / "rejected.json")
        for key in ("rows", "graph", "combined", "target", "message", "files", "sha", "viewing", "mgrTabs"):
            assert blocked[key] == initial[key], (mode, key)
        assert len(blocked["rows"]) == 100 and blocked["combined"] == (mode == "combined")
        assert "changed" in blocked["status"].lower(), blocked["status"]
        assert blocked["message"] == "Keep my route" and blocked["files"] == ["guide.md"]
        evidence[mode] = dict(kept=100, unchanged=True, entries=len(after))
    (output / "verified.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print("Verified same-tip HEAD and combined page refusal without mixing rows or drafts.")


if __name__ == "__main__":
    run(qa_output())
