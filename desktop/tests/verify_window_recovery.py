"""Keep HEAD jumps honest across tag, shallow boundary and discovery-root changes."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import time

from discovery_fixture import snapshot
from dogfood import qa_output
from fixture import git
from verify import PROBE, read
from verify_continuation_scope import change_root
from verify_history_boundary import create
from verify_overview import history_rows
from verify_overview_ui import wait_for_selection


TAG = "refs/tags/route"


def oldest(view, expected):
    offset = (len(expected) - 1) // 100 * 100
    assert view["windowOffset"] == offset and view["windowTotal"] == len(expected)
    assert view["rows"] == expected[offset:] and view["selectedRows"] == [len(expected) - offset - 1]
    assert view["sha"].endswith(expected[-1]["sha"]) and view["refScope"] == "head"


def check(output, mode):
    root, screens, home = output / "repos", output / "screens", output / "home"
    scope = root / "projects"
    scope.mkdir(parents=True)
    screens.mkdir()
    home.mkdir()
    main, linked, _, _ = create(scope / "west")
    full = history_rows(main, "HEAD")
    assert len(full) > 102
    shallow = main / ".git/shallow"
    if mode == "tag":
        git(main, "update-ref", TAG, full[-1]["sha"])
    elif mode in ("shallow", "short"):
        # Model a local depth change without a transport. The longer case
        # keeps the entire first page and the next commit unchanged.
        boundary = "HEAD~110" if mode == "shallow" else "HEAD~58"
        shallow.write_bytes(git(main, "rev-parse", boundary))
    expected = history_rows(main, "HEAD")
    if mode == "shallow":
        assert expected[:101] == full[:101] and expected[-1] != full[-1]
    if mode == "short":
        assert 50 < len(expected) < 100 and expected[-1] != full[-1]

    args = [PROBE, "--check", "--workspace"]
    if mode == "scope":
        actions = ("blank|manager|browse|m-add projects|offered|m-scan|found|"
                   "m-scan-pick projects/west/city|picked|m-register|saved|m-open projects/west/city|")
    else:
        args.extend(["--tabs", main, linked])
        actions = ""
    actions += "opened|type Keep the route|typed|staged|draft|cue-pick 50|"
    if mode in ("shallow", "short"):
        actions += "selected|jump-oldest|local|jump-back|"
    actions += "ready|save-wait continue|released|"
    if mode == "retry":
        actions += "auto-edge|result|save-wait restored|unblocked|more|resumed"
    else:
        actions += "jump-oldest|result"
    if mode in ("shallow", "short"):
        actions += "|ref-reload|fresh|jump-oldest|retry"
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(output / "state"),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "SELECTION_PROBE": "1",
        "FIXTURE": str(root), "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
    }
    before = snapshot(root)
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(subprocess.check_output, args, cwd=home, env=env, timeout=60)
        wait_for_selection(screens, pending)
        assert snapshot(root) == before
        if mode == "tag":
            # Both endpoints are outside the first page but inside the
            # destination window. HEAD is unchanged and must remain usable.
            git(main, "update-ref", TAG, full[-2]["sha"], full[-1]["sha"])
        elif mode == "retry":
            shallow.write_bytes(git(main, "rev-parse", "HEAD~110"))
        elif mode == "scope":
            stored = read(output / "state/session.json")
            entry = next(e for e in stored["manager"]["entries"] if e["location"]["path"] == str(main))
            assert entry["discoveredIn"]["path"] == str(scope) and not entry.get("member")
            change_root(scope)
        else:
            shallow.rename(output / "original-shallow")
        after = snapshot(root)
        (screens / "continue").touch()
        if mode == "retry":
            # Restore only the synthetic boundary introduced above. An
            # explicit retry still has to match the original next row.
            deadline = time.monotonic() + 10
            while not (screens / "result.json").exists():
                if pending.done():
                    pending.result()
                assert time.monotonic() < deadline
                time.sleep(0.02)
            assert snapshot(root) == after
            shallow.rename(output / "temporary-boundary")
            after = snapshot(root)
            # Creating and moving the boundary changes only the enclosing
            # directory mtime. Every file and directory ID must be identical.
            admin = shallow.parent.relative_to(root)
            assert before.keys() == after.keys()
            assert all(before[path] == after[path] for path in before if path != admin)
            assert before[admin][:2] == after[admin][:2]
            (screens / "restored").touch()
        pending.result()
    assert history_rows(main, "HEAD") == full and snapshot(root) == after
    ready = read(screens / "ready.json")
    result = read(screens / "result.json")
    assert ready["rows"] == expected[:100] and ready["selectedRows"] == [50]
    assert ready["message"] == "Keep the route" and ready["files"] == ["guide.md"]
    for key in ("mgrTarget", "target", "files", "message", "mgrTabs", "actualHead", "actualBranch"):
        assert result[key] == ready[key], (mode, key)
    if mode == "retry":
        assert "changed" in result["status"].lower() and result["rows"] == full[:100]
        assert result["folderScroll"] == result["edgeScrollY"] and result["selectedRows"] == [50]
        resumed = read(screens / "resumed.json")
        assert resumed["rows"] == full and resumed["graph"][:100] == result["graph"]
        assert resumed["selectedRows"] == [50] and resumed["folderScroll"] == result["folderScroll"]
        assert resumed["message"] == ready["message"] and resumed["files"] == ready["files"]
    elif mode == "tag":
        assert TAG in ready["refNames"]
        oldest(result, full)
        tagged = [row["sha"] for row, refs in zip(result["rows"], result["refDecorations"]) if TAG in refs]
        assert tagged == [full[-2]["sha"]], tagged
    else:
        for key in ("windowTotal", "rows", "graph", "sha", "selectedRows", "folderScroll"):
            assert result[key] == ready[key], (mode, key)
        if mode == "scope":
            assert "Folder changed" in result["status"], result["status"]
        else:
            local = read(screens / "local.json")
            oldest(local, expected)
            assert "Shallow" in local["status"]
            assert "changed" in result["status"].lower(), result["status"]
            assert read(screens / "fresh.json")["rows"] == full[:100]
            retry = read(screens / "retry.json")
            oldest(retry, full)
            assert "Shallow" not in retry["status"] and retry["files"] == ready["files"]
            assert retry["mgrTarget"] == str(main) and retry["message"] == ready["message"]
    return dict(initial=len(expected), complete=len(full), entries=len(after), unchanged=True)


def run(output):
    output.mkdir(mode=0o700, parents=True)
    cases = {mode: check(output / mode, mode) for mode in ("tag", "shallow", "short", "scope", "retry")}
    (output / "verified.json").write_text(json.dumps(cases, indent=2) + "\n")
    print("Verified refreshed tag labels, shallow jumps, explicit retry, reload, and discovery authority on a deep read.")


if __name__ == "__main__":
    run(qa_output())
