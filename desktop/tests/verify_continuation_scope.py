"""Check discovery authority independently of Git's HEAD continuation snapshot."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import time

from discovery_fixture import snapshot
from dogfood import qa_output
from fixture import git
from verify import PROBE, read
from verify_history_boundary import continuation, create, open_request
from verify_overview import history_rows
from verify_overview_ui import wait_for_selection


def change_root(scope):
    # Keep the checkout and every administrative inode at the same final
    # paths. Only the parent that authorized discovery gets a new identity.
    original = scope.rename(scope.parent / "original")
    scope.mkdir()
    (original / "west").rename(scope / "west")
    assert scope.stat().st_ino != original.stat().st_ino


def change_proof(tree):
    # The reviewed preference is inert. Change only its content, preserving
    # the file's size, inode and timestamp as well as the checkout identity.
    config = tree / ".git/config"
    info = config.stat()
    raw = config.read_bytes()
    assert raw.count(b"blue") == 1
    config.write_bytes(raw.replace(b"blue", b"cyan"))
    os.utime(config, ns=(info.st_atime_ns, info.st_mtime_ns))


def check(output, mode):
    root, screens = output / "repos", output / "screens"
    scope = root / "projects"
    scope.mkdir(parents=True)
    screens.mkdir()
    home = root / ".home"
    home.mkdir()
    main, _, _, _ = create(scope / "west")
    expected = history_rows(main, "HEAD")
    assert len(expected) > 100
    query = expected[110]["sha"]
    reviewed = mode in ("proof", "search", "control")
    actions = "blank|manager|browse|m-add projects|offered|m-scan|found|"
    if reviewed:
        git(main, "config", "demo.color", "blue")
        actions += "m-scan-review projects/west/city|review|m-scan-verify|verified|"
    actions += ("m-scan-pick projects/west/city|picked|m-register|saved|m-open projects/west/city|"
                "opened|type Keep my route|typed|staged|prepared|")
    if mode == "combined":
        # The second source is the pinned, scoped checkout. Its rejection
        # must discard the first source's otherwise valid page as well.
        other, _, _, _ = create(root / "east")
        actions += "open east/city|other|pair|joined|"
    actions += "cue-pick 50|ready|"
    if mode in ("search", "control"):
        actions += f"save-wait continue|waiting|find {query}|result|clear|cleared"
    else:
        actions += "ref-drift-more|result"
    if mode == "combined":
        actions += f"|pair|solo|find {query}|match|clear|healthy"

    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(output / "state"),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "SELECTION_PROBE": "1",
        "FIXTURE": str(root), "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
    }

    def page(request):
        reply = subprocess.check_output([PROBE.parent / "desktop-reader"], cwd=home, env=env,
                                        input=json.dumps(request), text=True, timeout=10)
        return json.loads(reply)["data"]

    before = snapshot(root)
    first = page(open_request(main))
    assert first["commits"] == expected[:100]
    session = output / "state/session.json"
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(subprocess.check_output, [PROBE, "--check", "--workspace"],
                              cwd=home, env=env, timeout=60)
        wait_for_selection(screens, pending)
        stored = read(session)
        entry = next(item for item in stored["manager"]["entries"] if item["location"]["path"] == str(main))
        assert entry["discoveredIn"]["path"] == str(scope) and not entry.get("member")
        assert bool(entry.get("reviewProof")) == reviewed
        assert snapshot(root) == before
        if mode in ("root", "combined"):
            change_root(scope)
        elif mode != "control":
            change_proof(main)
        after = snapshot(root)
        (screens / "continue").touch()
        pending.result()

    # A stale cursor or failed Git read would also stop paging. Prove the
    # same cursor alone can still read the exact rest of the fixture.
    second = page(continuation(first))
    assert second["member_id"] == first["member_id"] == entry["location"]["memberId"]
    assert second["snapshot"] == first["snapshot"] and second["commits"] == expected[100:]
    assert snapshot(root) == after
    initial = read(screens / "ready.json")
    result = read(screens / "result.json")
    assert initial["selectedRows"] == [50] and initial["folderScroll"] > 0
    assert initial["files"] == ["guide.md"] and initial["message"] == "Keep my route"
    assert initial["mgrTarget"] == str(main) and initial["refScope"] == "head"
    assert len(initial["rows"]) == (200 if mode == "combined" else 100)
    for key in ("target", "mgrTarget", "message", "files", "working", "changes", "combined", "viewing", "mgrTabs"):
        assert result[key] == initial[key], (mode, key)
    final = read(session)
    for key in ("target", "drafts", "space"):
        assert final[key] == stored[key], (mode, key)
    if mode != "control":
        reason = "Settings changed" if reviewed else "Folder changed"
        assert reason in result["status"], (mode, result["status"], len(result["rows"]))
    if mode in ("search", "control"):
        assert result["query"] == query
        assert result["rows"] == ([expected[110]] if mode == "control" else [])
        cleared = read(screens / "cleared.json")
        assert cleared["rows"] == (expected if mode == "control" else expected[:100])
        assert cleared["sha"] == initial["sha"]
    else:
        for key in ("rows", "rowPaths", "graph", "sha", "selectedRows", "folderScroll"):
            assert result[key] == initial[key], (mode, key)
    if mode == "combined":
        solo = read(screens / "solo.json")
        healthy = read(screens / "healthy.json")
        assert solo["rows"] == expected[:100] and not solo["combined"]
        assert read(screens / "match.json")["rows"] == [expected[110]]
        assert healthy["rows"] == expected and set(healthy["rowPaths"]) == {str(other)}
        assert healthy["files"] == initial["files"] and healthy["message"] == initial["message"]
    return dict(rows=len(result["rows"]), unchanged=True, entries=len(after))


def run(output):
    output.mkdir(mode=0o700, parents=True)
    cases = {mode: check(output / mode, mode) for mode in ("root", "proof", "search", "combined", "control")}
    (output / "verified.json").write_text(json.dumps(cases, indent=2) + "\n")
    print("Verified scoped paging, automatic search, combined refusal and an unchanged reviewed checkout.")


if __name__ == "__main__":
    run(qa_output())
