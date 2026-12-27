"""Exercise Work's scroll, keyboard and deep history controls without activating the app."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import time

from dogfood import qa_output
import fixture
from fixture import git
from morning_fixture import dated_git
from verify import APP, PROBE, read
from verify_locate import snapshot
from verify_overview import history_rows
from verify_overview_ui import wait_for_selection
from verify_refs import catalog, walk
from verify_refs_ui import check_graph


DRAFT = "Keep the evening route"
NAMED = "refs/heads/departures"


def create(root):
    fixture.create(root)
    tree = root / "atlas"
    # Keep the merge's two lanes alive at both offsets 300 and 400. Extending
    # the existing tree leaves the staged, working and untracked edits intact.
    parent = git(tree, "rev-parse", "HEAD").decode().strip()
    stream = []
    for step in range(1, 300):
        subject = f"Departure {step}"
        stream.append(
            f"commit refs/heads/main\nmark :{step}\n"
            f"committer Atlas Demo <demo@example.invalid> {1767225600 + step} +0000\n"
            f"data {len(subject)}\n{subject}\nfrom {parent}\n\n"
        )
        parent = f":{step}"
    dated_git(tree, 1, "Atlas Demo", "fast-import", "--quiet", data="".join(stream).encode())
    git(tree, "update-ref", NAMED, "HEAD~5")
    rows = history_rows(tree, "HEAD")
    assert 410 < len(rows) < 500 and len(rows[299]["parents"]) == 2
    return rows


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root, screens, home = output / "repos", output / "screens", output / "home"
    screens.mkdir()
    home.mkdir()
    main, other = root / "atlas", root / "Atlas Review"
    rows = create(root)
    peer = history_rows(other, "HEAD")
    named = history_rows(main, NAMED)
    tips = [rows[0]["sha"]] + [ref["tip"] for ref in catalog(main).values()]
    all_rows = walk(main, tips)
    assert len({len(rows), len(named), len(all_rows)}) == 3
    before = snapshot(root)

    def launch(profile, actions, fresh=False, binary=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(output / profile),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "SELECTION_PROBE": "1",
            "FIXTURE": str(root), "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
        }
        if profile == "rollover":
            env["TWO_PAGE_PROBE"] = "1"
        args = [binary, "--check", "--workspace"]
        if fresh:
            args.extend(["--tabs", main, other])
        return subprocess.check_output(args, cwd=home, env=env, text=True, timeout=75)

    def screen(name):
        return read(screens / (name + ".json"))

    def pinned(name):
        view = screen(name)
        assert view["mgrTarget"] == str(main) and view["message"] == DRAFT, name
        assert view["files"] == ["draft.txt"] and not view["saveWarning"], name
        return view

    def window(name, expected, offset, scope="head"):
        view = pinned(name)
        chunk = expected[offset:offset + 100]
        assert view["windowOffset"] == offset and view["windowTotal"] == len(expected), name
        assert view["refScope"] == scope and view["rows"] == chunk, name
        assert view["rowPaths"] == [str(main)] * len(chunk)
        assert view["selectedRows"] == [len(chunk) - 1] and view["sha"].endswith(chunk[-1]["sha"]), name
        assert view["actualHead"] == rows[0]["sha"] and view["actualBranch"] == "main"
        return view

    launch("scroll", f"first|type {DRAFT}|typed|pick 0|pinned|cue-pick 65|anchor|multi 65,78|group|auto-edge|two|"
           "auto-edge|three|auto-edge|four|auto-edge|end|log-action sha|ids", fresh=True)
    complete = pinned("end")
    check_graph(screen("first"), complete, rows, [rows[0]["sha"]])
    for page, name in enumerate(("two", "three", "four", "end"), 2):
        view = pinned(name)
        assert view["rows"] == rows[:page * 100] and view["windowTotal"] == 0, name
        assert view["selectedRows"] == [65, 78], name
        assert view["edgeScrollY"] > 0 and abs(view["folderScroll"] - view["edgeScrollY"]) <= 1, name
    assert screen("ids")["clipboard"] == "\n".join(rows[i]["sha"] for i in (65, 78))
    assert snapshot(root) == before

    launch("jump", f"start|type {DRAFT}|edited|pick 0|draft|"
           "cue-pick 99|bottom|key-past-end|next|jump-cancel|cancelled|jump-oldest|oldest|"
           "details|detail|close-detail|dismissed|jump-newer|newer|auto-edge|joined|jump-back|returned|"
           "jump-oldest|saved", fresh=True)
    edge, selected = pinned("bottom"), pinned("next")
    assert edge["rows"] == rows[:100] and edge["selectedRows"] == [99]
    assert selected["rows"] == rows[:200] and selected["selectedRows"] == [100]
    assert selected["sha"].endswith(rows[100]["sha"])
    for name in ("cancelled", "returned"):
        view = pinned(name)
        for key in ("rows", "graph", "selectedRows", "sha", "windowTotal", "folderScroll"):
            assert view[key] == selected[key], (name, key)
    for name, offset in (("oldest", 400), ("newer", 300)):
        deep = window(name, rows, offset)
        assert deep["graph"] == complete["graph"][offset:offset + 100]
        assert deep["incomingLanes"] == complete["incomingLanes"][offset:offset + 100]
        assert deep["incomingLanes"][0] == 2 and deep["graph"][0]["links"]
    joined = pinned("joined")
    assert joined["rows"] == rows[300:] and joined["graph"] == complete["graph"][300:]
    assert joined["selectedRows"] == [99] and joined["sha"].endswith(rows[399]["sha"])
    assert abs(joined["folderScroll"] - joined["edgeScrollY"]) <= 1
    detail = pinned("detail")
    assert detail["commitID"] == rows[-1]["sha"] and detail["selectedPath"] == "guide.md"
    assert rows[-1]["subject"] in detail["patch"]
    assert rows[-1]["sha"] in launch("jump", "", binary=APP)
    launch("jump", "restored|jump-newest|tip|cue-pick 5|stay|jump-switch|switched|"
           "pair|combined|auto-edge|extended|pair|separate")
    window("restored", rows, 400)
    tip = pinned("tip")
    # A restart can retain the two-page prefix used to locate a bookmark.
    assert len(tip["rows"]) in (100, 200) and tip["rows"] == rows[:len(tip["rows"])]
    assert tip["selectedRows"] == [0] and not tip["windowTotal"]
    for name, expected in (("switched", peer[:100]), ("separate", peer)):
        view = pinned(name)
        assert view["rows"] == expected
        assert set(view["rowPaths"]) == {str(other)} and not view["windowTotal"]
    for name, limit in (("combined", 100), ("extended", 200)):
        view = pinned(name)
        expected = sorted(peer[:limit] + rows[:limit], key=lambda row: -row["timestamp"])
        assert view["combined"] and not view["graph"] and view["rows"] == expected
        assert set(view["rowPaths"]) == {str(main), str(other)}
    # The second block of main commits sorts above the visible linked rows.
    # A fixed scroll offset would replace the entire viewport with main.
    assert screen("extended")["folderScroll"] > screen("extended")["edgeScrollY"]
    assert snapshot(root) == before

    launch("jump", "peer|tab 0|main|refs|chooser|ref-choose " + NAMED +
           "|named|jump-oldest|branch-end|details|branch-detail|close-detail|closed|jump-back|"
           "branch-back|ref-all|all|jump-oldest|all-end|jump-back|all-back")
    for scope, expected, prefix, start in ((NAMED, named, "branch", "named"), ("all", all_rows, "all", "all")):
        deep = window(prefix + "-end", expected, 400, scope)
        first, back = pinned(start), pinned(prefix + "-back")
        assert deep["refSnapshot"] == first["refSnapshot"] == back["refSnapshot"]
        assert first["rows"] == back["rows"] == expected[:100] and back["sha"] == first["sha"]
    assert screen("branch-detail")["commitID"] == named[-1]["sha"]
    assert snapshot(root) == before

    launch("focus", f"first-row|type {DRAFT}|focused|pick 0|chosen|jump-select|changed|"
           "nav-width Subject,1100|wide|partial-row|partial|wheel-repeat|extended-once|jump-down|bottom-key|jump-up|top-key|"
           "jump-focus|draft-focus", fresh=True)
    changed = pinned("changed")
    assert changed["rows"] == rows[:100] and changed["selectedRows"] == [4]
    prior, later = pinned("partial"), pinned("extended-once")
    assert prior["visibleSHA"] == later["visibleSHA"] == rows[80]["sha"]
    assert prior["partialY"] > 0 and len(later["rows"]) == 200
    # The wheel can keep moving while Git runs. Compare the actual
    # viewport immediately before publication with the final layout.
    assert later["beforeAppendSHA"] == later["visibleSHA"]
    assert later["beforeAppendY"] == later["partialY"] > 0
    assert 0 < prior["partialX"] == later["beforeAppendX"] == later["partialX"]
    assert window("bottom-key", rows, 400)["sha"].endswith(rows[-1]["sha"])
    assert pinned("top-key")["sha"].endswith(rows[0]["sha"])
    assert window("draft-focus", rows, 400)["draftFocused"]
    assert snapshot(root) == before

    # Use the exact forward cursor here. A compact seek has independent
    # resource limits and must not be required to continue reading.
    launch("rollover", f"limited|type {DRAFT}|msg|pick 0|file|auto-edge|cap|more|range|auto-edge|next-range|"
           "jump-back|first-range|ref-all|all-start|auto-edge|all-cap|more|all-range", fresh=True)
    assert "Next History Window" in pinned("cap")["status"]
    for key, expected in (("range", rows), ("all-range", all_rows)):
        part = pinned(key)
        assert part["windowOffset"] == 200 and part["rows"] == expected[200:300]
        assert part["selectedRows"] == [0] and part["sha"].endswith(expected[200]["sha"])
    assert pinned("next-range")["graph"] == complete["graph"][200:400]
    assert pinned("first-range")["rows"] == rows[:200]
    assert snapshot(root) == before

    # A move outside HEAD must still invalidate the named view. Synchronize
    # before the jump so there is no dependence on how quickly Git finishes.
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, "jump", "before|refs|choose|ref-choose " + NAMED +
                              "|ready|save-wait continue|released|jump-oldest|refused|ref-reload|fresh|"
                              "jump-oldest|retry")
        wait_for_selection(screens, pending)
        assert snapshot(root) == before
        git(main, "update-ref", NAMED, named[1]["sha"], named[0]["sha"])
        after = snapshot(root)
        (screens / "continue").touch()
        pending.result()
    refused = pinned("refused")
    assert refused["rows"] == named[:100] and not refused["windowTotal"]
    warning = (refused["status"] + refused["refError"]).lower()
    assert "changed" in warning and ("reload" in warning or "refresh" in warning), warning
    assert pinned("fresh")["rows"] == named[1:101]
    assert screen("fresh")["refSnapshot"] != screen("ready")["refSnapshot"]
    window("retry", named[1:], 400, NAMED)
    assert snapshot(root) == after
    report = dict(rows=len(rows), named=len(named), all=len(all_rows), incoming=[300, 400],
                  captures=len(list(screens.glob("*.json"))), entries=len(after), unchanged=True)
    (output / "verified.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified scrolling, keyboard continuation, deep graph lanes, restoration, cancellation and ref drift.")


if __name__ == "__main__":
    run(qa_output())
