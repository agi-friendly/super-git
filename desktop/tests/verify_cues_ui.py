"""Check independent interest cues in the offscreen log and Repo Space."""

import json
from pathlib import Path
import sys

from cue_fixture import TABS, create
from fixture import git
from verify import PROBE, launch, read
from verify_fetch_ui import MESSAGE, check_return
from verify_commit import init_repo
from verify_locate import snapshot
from verify_overview_ui import feed


SHARED = "shared/format.md"
KINDS = [
    {"Author"},
    {"Title", "No key", "Path"},
    {"Title", "No key"},
    {"No key"},
    {"Author"},
    set(),
]


def verify_overview(screen, incoming):
    assert screen["cueEnabled"] and screen["ovMatches"] == incoming
    assert screen["cueCount"] == 5 and screen["cueUnknown"] == 0
    assert len(screen["cues"]) == len(incoming) == len(KINDS)
    for row, commit, kinds in zip(screen["cues"], incoming, KINDS):
        assert row["sha"] == commit["sha"] and row["folder"] == commit["folder"]
        assert set(row["kinds"]) == kinds and not row["unknown"]
        assert row["paths"] == ([SHARED] if "Path" in kinds else [])
        if kinds:
            assert row["reason"]


def verify_patch(root, screen, folder, sha):
    assert screen["commitID"] == sha and screen["fileCount"] == 1
    assert screen["selectedPath"] == SHARED
    assert screen["patch"].encode() == git(root / folder, "diff", "--full-index", sha + "^", sha)


def check_evidence(output):
    root, screens, state = output / "repos", output / "screens", output / "state"
    screens.mkdir(parents=True)
    root.mkdir()
    (root / ".home").mkdir()
    repo = root / "harbor"
    init_repo(repo)
    (repo / "shared").mkdir()
    for index in range(3):
        (repo / "a.md").write_text(f"Heading {index}\n")
        (repo / SHARED).write_text(f"Shared coordinates {index}\n")
        git(repo, "add", "a.md", SHARED)
        git(repo, "commit", "-qm", "Compatibility update", step=index)

    def probe(actions):
        before = snapshot(root)
        launch(PROBE, root, screens, state, actions=actions, tabs=("harbor",))
        assert snapshot(root) == before

    # The second file is the match. Opening a cue keeps both files visible.
    probe("start|cues|edit|cue-enable|enabled|cue-authors Atlas Demo|author|"
          "cue-subjects Compatibility|title|cue-paths shared|paths|cue-apply|ready|"
          "cue-enter|focus|close-detail|log|find Compatibility|searched|clear|all")
    focus = read(screens / "focus.json")
    assert focus["fileCount"] == 2 and focus["selectedPath"] == SHARED
    assert focus["patchOffset"] > 0 and focus["patch"].encode() == git(repo, "diff", "--full-index", "HEAD^", "HEAD")
    assert read(screens / "ready.json")["cueBatches"] == read(screens / "all.json")["cueBatches"] == 1

    # A shallow boundary cannot be interpreted as an ordinary root. Author
    # and title evidence stays valid while the file information is unknown.
    (repo / ".git/shallow").write_bytes(git(repo, "rev-parse", "HEAD^"))
    probe("unverified|cue-kind Unverified|choose|cue-next|next")
    screen = read(screens / "unverified.json")
    assert screen["cueUnknown"] == len(screen["rows"]) == 2
    assert all(set(row["kinds"]) == {"Author", "Title"} and row["unknown"] and not row["paths"]
               for row in screen["cues"])
    assert "unverified" in screen["cueReason"].lower()
    assert read(screens / "next.json")["cueFocused"] == 1


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root, screens, state = output / "repos", output / "screens", output / "state"
    create(root)
    screens.mkdir()
    before = snapshot(root)
    incoming = feed(root, TABS)
    assert incoming[0]["subject"].startswith("MAP-214") and incoming[4]["subject"].startswith("MAP-214")
    assert incoming[1]["subject"] == incoming[2]["subject"] and incoming[1]["sha"] != incoming[2]["sha"]

    def screen(name):
        return read(screens / (name + ".json"))

    def probe(actions, overview=False):
        launch(PROBE, root, screens, state, actions=actions, tabs=TABS, overview=overview)
        assert snapshot(root) == before, "Cue navigation changed a checkout or Git metadata"

    probe("start|type " + MESSAGE + "|typed|pick 0|draft|tab 1|other|pair|combined|overview|offline|"
          "ov-pick 1|selected|cues|editor|cue-enable|enabled|cue-authors Mira Park|author|"
          "cue-subjects Compatibility|title|cue-nokey|key|cue-repo 0|atlas|cue-paths shared/|settings|"
          "cue-apply|overview|cue-enter|path|close-detail|returned|ov-pick 2|twin|cue-enter|"
          "twin-path|close-detail|list|ov-pick 4|second-ticket|cue-next|wrapped|cue-prev|reverse|"
          "cue-kind Path|paths-only|cue-next|jump-to-path|cue-kind Author|by-author|cue-next|jump-to-author|"
          "cue-kind Any cue|all-kinds|ov-close|back")
    assert not screen("start")["cueEnabled"] and not screen("offline")["cueEnabled"]
    assert screen("selected")["ovMatches"] == incoming and screen("settings")["cueOpen"]
    overview = screen("overview")
    verify_overview(overview, incoming)
    assert overview["ovFocused"] == screen("selected")["ovFocused"] == incoming[1]["sha"]
    assert overview["cueFocused"] == 1 and SHARED in overview["cueReason"]
    for name, index in (("path", 1), ("twin-path", 2)):
        verify_patch(root, screen(name), incoming[index]["folder"], incoming[index]["sha"])
    assert screen("path")["patch"] != screen("twin-path")["patch"]
    assert screen("wrapped")["cueFocused"] == 0 and screen("reverse")["cueFocused"] == 4
    assert screen("jump-to-path")["cueFocused"] == 1 and screen("jump-to-author")["cueFocused"] == 4
    assert screen("jump-to-path")["ovMatches"] == incoming == screen("jump-to-author")["ovMatches"]
    check_return(screen("combined"), screen("back"))

    # Watch narrows the list by intersection. Disabling highlights must not
    # clear that saved filter or erase the repository's path rules.
    probe("reopen|ov-author Mira, Riley|authors|ov-search route|routes|ov-no-key|watch|ov-save|saved|"
          "cues|controls|cue-enable|disabling|cue-apply|off|ov-close|log-off", overview=True)
    verify_overview(screen("reopen"), incoming)
    assert screen("authors")["ovMatches"] == [incoming[i] for i in (0, 3, 4)]
    assert screen("routes")["ovMatches"] == [incoming[0], incoming[3]]
    assert screen("watch")["cueCount"] == 1
    probe("relaunch|cues|disabled|cue-enable|reenabling|cue-apply|on|ov-reset|restored|ov-close|log-on",
          overview=True)
    for name in ("saved", "off", "relaunch", "on"):
        view = screen(name)
        assert view["ovMatches"] == [incoming[3]] and view["ovNoKey"]
        assert view["ovAuthor"] == "Mira, Riley" and view["ovSearch"] == "route"
        assert view["cueEnabled"] == (name in ("saved", "on"))
    verify_overview(screen("restored"), incoming)

    # The linked checkout inherits Atlas rules. The independent repository
    # has a commit at the very same path with no path cue.
    probe("latest|tab 0|first-page|cue-pick 1|main|cue-enter|main-path|close-detail|selected-main|"
          "more|loaded|cue-pick 99|edge|cue-next|next-page|cue-prev|previous-page|"
          "tab 3|linked|tab 1|independent")
    log = screen("main")
    assert len(log["rows"]) == 100 and log["cueFocused"] == 1
    assert set(log["cues"][0]["kinds"]) == KINDS[0]
    assert set(log["cues"][1]["kinds"]) == KINDS[1]
    assert set(log["cues"][2]["kinds"]) == KINDS[3]
    verify_patch(root, screen("main-path"), "atlas", log["rows"][1]["sha"])
    ids = git(root / "atlas", "rev-list", "--topo-order", "HEAD").decode().splitlines()
    assert len(ids) > 100 and [row["sha"] for row in screen("loaded")["cues"]] == ids
    for name, index in (("edge", 99), ("next-page", 100), ("previous-page", 99)):
        page = screen(name)
        assert page["cueFocused"] == index and page["sha"].endswith(ids[index])
    for name, folder, kinds in (("linked", "Atlas Review", KINDS[1]), ("independent", "comet", KINDS[2])):
        row = screen(name)["cues"][0]
        assert row["sha"] == git(root / folder, "rev-parse", "HEAD").decode().strip()
        assert row["folder"] == folder and set(row["kinds"]) == kinds
        assert row["paths"] == ([SHARED] if name == "linked" else [])

    probe("prior|tab 0|current|cues|edit|cue-paths ../shared|invalid|cue-apply|refused|cue-cancel|cancelled")
    assert screen("refused")["cueOpen"] and screen("refused")["cueStatus"] != screen("edit")["cueStatus"]
    assert not screen("cancelled")["cueOpen"]
    assert screen("current")["cues"] == screen("cancelled")["cues"]
    for name in ("back", "log-off", "log-on", "main", "linked", "independent", "cancelled"):
        view = screen(name)
        assert view["target"] == log["target"] and view["message"] == MESSAGE and view["files"] == ["draft.txt"]
    assert screen("first-page")["cueBatches"] == 1 and screen("loaded")["cueBatches"] == 2
    assert screen("saved")["cueBatches"] == screen("reopen")["cueBatches"]
    check_evidence(output / "evidence")
    report = {"incoming": len(incoming), "highlighted": overview["cueCount"],
              "commits": len(ids), "snapshotsMatch": True}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified independent interest cues, Watch, exact diffs, shared paths, paging and draft preservation.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_cues_ui.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
