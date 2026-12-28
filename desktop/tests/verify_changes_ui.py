"""Exercise the native Changes reader and approval boundary on isolated checkouts."""

from concurrent.futures import ThreadPoolExecutor
import json
import time

from changes_fixture import (BINARY, DELETED, LARGE, MIXED, ORIGINAL, OTHER, RENAMED,
                             TABS, UNTRACKED, create, snapshot, version)
from discovery_fixture import snapshot as fingerprint
from dogfood import qa_output
from fixture import commit, git
from verify import APP, PROBE, launch, read
from verify_commit import init_repo, snapshot as git_state
from verify_selective import entries, staged
import verify_session_failure as save


MESSAGE = "Map the evening route · 저녁 산책"


class Case:
    def __init__(self, output, mixed_only=False):
        output.mkdir(parents=True, exist_ok=False)
        self.out = output
        self.root = output / "repos"
        self.target, self.sibling = create(self.root, mixed_only=mixed_only)
        self.other = self.root / "Orbit"
        init_repo(self.other)
        for i in range(3):
            commit(self.other, "sky.md", f"Map constellation {i}", i)
        self.reading = git(self.other, "rev-parse", "HEAD^").decode().strip()
        self.home = output / "state"
        self.screens = output / "screens"
        self.screens.mkdir()

    def probe(self, actions, first=False):
        # Restarts must restore the pin and read position without tab arguments.
        tabs = (*TABS, self.other.name) if first else ()
        launch(PROBE, self.root, self.screens, self.home, actions=actions, tabs=tabs)

    def screen(self, name):
        return read(self.screens / (name + ".json"))

    def capture(self, name):
        state = snapshot(self.root)
        state[self.other.name] = {str(k): v for k, v in fingerprint(self.other).items()}
        report = self.out / (name + ".json")
        report.write_text(json.dumps(state, sort_keys=True) + "\n")
        return read(report)

    def intervene(self, actions, gates, first=False):
        # Only the hidden test window waits. Every gate belongs to this run.
        with ThreadPoolExecutor(max_workers=1) as pool:
            attempt = pool.submit(self.probe, actions, first)
            for name, edit, flag in gates:
                deadline = time.monotonic() + 18
                while not (self.screens / (name + ".json")).is_file():
                    if attempt.done():
                        attempt.result()
                        raise AssertionError(f"Missing screen: {name}")
                    if time.monotonic() > deadline:
                        raise TimeoutError(name)
                    time.sleep(0.02)
                edit(self)
                (self.screens / flag).touch()
            attempt.result()

    def pinned(self, name, working=False):
        ui = self.screen(name)
        assert ui["target"] == self.screen("start")["target"], name
        assert ui["message"] == MESSAGE and ui["files"] == [MIXED], name
        assert ui["working"] == ([MIXED] if working else []), name
        if ui["changeOpen"]:
            assert ui["changeTarget"] == str(self.target), name

    def patch(self, name, path, side):
        ui = self.screen(name)
        assert ui["changeOpen"] and ui["changeTarget"] == str(self.target), name
        assert ui["changePath"] == path and ui["changeSide"] == side, name
        return ui["changePatch"]


def edits(patch):
    return [line for line in patch.splitlines()
            if line.startswith(("+", "-")) and not line.startswith(("+++", "---"))]


def browse(output):
    case = Case(output)
    screen = case.screen
    before = case.capture("before")
    assert git(case.target, "show", f"HEAD:{MIXED}") == version("A0", "B0")
    assert git(case.target, "show", f":{MIXED}") == version("A1", "B0")
    assert (case.target / MIXED).read_bytes() == version("A2", "B1")

    # Inspecting either side does not pick a version. Space makes a draft
    # choice, which must survive a later change of comparison, scope or layout.
    case.probe(f"start|type {MESSAGE}|typed|tab 2|other|multi 1|reading|"
               f"files 산책|filtered|changes|open|change-path {MIXED}|focused|"
               "change-side staged|index|space 0|picked|change-side unstaged|disk|changes-refresh|same-version|"
               "unfilter|all|tree|tree|fold routes|collapsed|fold routes|expanded|"
               f"flat|flat|change-filter staged|staged|change-path {RENAMED}|rename|"
               f"change-filter unstaged|unstaged|change-path {DELETED}|delete|"
               f"change-path {UNTRACKED}|new|change-path {BINARY}|binary|"
               f"change-path {LARGE}|oversize|change-filter all|again|"
               "changes-back|back", first=True)
    assert screen("reading")["sha"].endswith(case.reading)
    assert not screen("focused")["files"] and not screen("index")["files"]
    assert "HEAD → Index" in screen("index")["changeStatus"]
    assert "Index → Working tree" in screen("disk")["changeStatus"]
    assert edits(case.patch("index", MIXED, "staged")) == ["-A0", "+A1"]
    disk = case.patch("disk", MIXED, "unstaged")
    assert edits(disk) == ["-A1", "+A2", "-B0", "+B1"]
    assert sum(line.startswith("@@ ") for line in disk.splitlines()) == 2
    assert case.patch("same-version", MIXED, "unstaged") == disk
    assert not screen("same-version")["changeBackgroundRefs"]
    assert not screen("same-version")["changeBackgroundMark"]
    assert screen("tree")["tree"] and not screen("flat")["tree"]
    assert screen("tree")["visibleFiles"] == screen("collapsed")["visibleFiles"] + 1
    assert screen("expanded")["visibleFiles"] == screen("tree")["visibleFiles"]
    for name, count in (("flat", 7), ("staged", 3), ("unstaged", 6), ("again", 7)):
        expected = name if name in ("staged", "unstaged") else "all"
        assert screen(name)["changeScope"] == expected and screen(name)["visibleFiles"] == count
    rename = case.patch("rename", RENAMED, "staged")
    assert f"rename from {ORIGINAL}" in rename and f"rename to {RENAMED}" in rename
    assert edits(case.patch("delete", DELETED, "unstaged")) == ["-Closed entrance"]
    assert "+Meet beside the ferry." in case.patch("new", UNTRACKED, "unstaged")
    assert "Binary files" in case.patch("binary", BINARY, "unstaged")
    assert not case.patch("oversize", LARGE, "unstaged")
    assert "MiB" in screen("oversize")["changeStatus"]
    assert not screen("back")["changeOpen"]
    for name in ("picked", "disk", "collapsed", "staged", "delete", "oversize", "back"):
        case.pinned(name)
    for field in ("selectedRows", "sha", "viewing", "tabs"):
        assert screen("back")[field] == screen("reading")[field], field
    saved = read(case.home / "session.json")
    assert saved["target"]["path"] == str(case.target)
    assert saved["visits"][0]["location"]["path"] == str(case.other)
    assert saved["visits"][0]["selection"] == case.reading
    assert case.reading in launch(APP, case.root, case.screens, case.home)
    case.probe(f"restored|tab 1|sibling|changes|inspect|change-path {MIXED}|same-path|"
               "change-side unstaged|same-side|changes-back|return")
    assert screen("restored")["sha"].endswith(case.reading)
    assert case.sibling.name in screen("sibling")["viewing"]
    assert case.patch("same-side", MIXED, "unstaged") == disk
    for name in ("restored", "same-side", "return"):
        case.pinned(name)
    assert case.capture("after") == before


def approval(output):
    case = Case(output, mixed_only=True)
    screen = case.screen
    before = case.capture("before")
    case.probe(f"start|type {MESSAGE}|typed|tab 2|other|multi 1|reading|changes|open|"
               f"change-path {MIXED}|choose|pick 0|picked|change-side unstaged|working|"
               "review|preview|ack|armed|cancel|kept|working 0|override|"
               "change-side staged|opposite|changes-back|back", first=True)
    assert edits(case.patch("working", MIXED, "unstaged")) == ["-A1", "+A2", "-B0", "+B1"]
    assert not screen("preview")["confirm"] and screen("armed")["confirm"]
    assert edits(screen("preview")["diff"]) == ["-A0", "+A1"]
    assert OTHER not in screen("preview")["diff"]
    case.pinned("kept")
    case.pinned("opposite", working=True)
    assert edits(case.patch("opposite", MIXED, "staged")) == ["-A0", "+A1"]
    assert case.capture("cancelled") == before

    def drift(test):
        # Change content but keep the exact same MM status. Execution must
        # reject the previous review and preserve this newer working version.
        assert test.capture("before-drift") == before
        (test.target / MIXED).write_bytes(version("A3", "B1"))
        test.capture("changed")

    case.intervene(f"restart|changes|inspect|change-path {MIXED}|reselected|"
                   "stage-review|replace|ack|not-enough|replace|ready|after-drift|"
                   "expired|cancel|retained|changes-refresh|refreshed|"
                   f"change-path {MIXED}|fresh|change-side unstaged|latest",
                   [("ready", drift, "continue")])
    assert screen("not-enough")["overwrite"] and not screen("not-enough")["confirm"]
    assert screen("ready")["confirm"] and OTHER not in screen("ready")["diff"]
    assert edits(screen("ready")["diff"]) == ["-A1", "+A2", "-B0", "+B1"]
    assert "expired" in screen("expired")["review"]
    assert not screen("expired")["confirm"] and not screen("expired")["acknowledge"]
    assert edits(case.patch("latest", MIXED, "unstaged")) == ["-A1", "+A3", "-B0", "+B1"]
    for name in ("restart", "retained", "latest"):
        case.pinned(name, working=True)
    assert read(case.out / "changed.json") == case.capture("after")

    case.intervene("resume|changes|opened|save-wait blocked|blocked|type  today|edited|"
                   "save-wait restored|available|save-retry|saved|changes-back|closed",
                   [("opened", save.block, "blocked"), ("edited", save.restore, "restored")])
    save.assert_unsaved(screen("edited"))
    save.assert_saved(screen("saved"))
    case.probe("reopened")
    assert screen("reopened")["message"] == MESSAGE + " today"
    assert screen("reopened")["working"] == [MIXED]
    assert screen("reopened")["sha"].endswith(case.reading)
    assert read(case.out / "after.json") == case.capture("retried")


def commit_selected(output, replace):
    case = Case(output, mixed_only=True)
    target = case.target
    trees = (target, case.sibling, case.other)
    before = case.capture("before")
    expected = git_state(trees)
    parent = git(target, "rev-parse", "HEAD").decode().strip()
    index = entries(target)
    chosen = version("A2", "B1") if replace else version("A1", "B0")
    working_edits = ["-A1", "+A2", "-B0", "+B1"]
    commit_edits = ["-A0", "+A2", "-B0", "+B1"] if replace else ["-A0", "+A1"]
    if replace:
        index[MIXED] = ("100644", git(target, "hash-object", "--", MIXED).decode().strip())

    def confirm(test, name, staging, patch):
        # The hidden window is still paused before the real confirmation.
        # Bind each permission to this fixture and the displayed review.
        marker = test.root / "expected.json"
        assert marker.is_file() and not marker.is_symlink()
        assert target.resolve() == test.root.resolve() / TABS[0]
        assert read(marker)[target.name]["commits"][0]["sha"] == parent
        ui = test.screen(name)
        test.pinned(name, working=staging)
        assert ui["changeOpen"] and ui["confirm"] and ui["staging"] == staging
        assert ui["sha"].endswith(test.reading) and test.other.name in ui["viewing"]
        assert edits(ui["diff"]) == patch and OTHER not in ui["diff"]

    def before_stage(test):
        confirm(test, "stage-ready", True, working_edits)
        assert not test.screen("stage-review")["confirm"]
        assert test.screen("ordinary-ack")["overwrite"] and not test.screen("ordinary-ack")["confirm"]
        assert test.capture("before-stage") == before

    def before_commit(test):
        confirm(test, "commit-ready", False, commit_edits)
        assert not test.screen("commit-review")["confirm"]
        current = git_state(trees)
        if replace:
            test.pinned("staged")
            assert test.screen("staged")["commitEnabled"] and not test.screen("staged")["stageEnabled"]
            for field in ("index", "staged"):
                assert expected[target.name][field] != current[target.name][field]
                expected[target.name][field] = current[target.name][field]
        assert current == expected
        assert entries(target) == index and git(target, "show", ":" + MIXED) == chosen
        assert git(target, "show", "HEAD:" + MIXED) == version("A0", "B0")
        test.capture("before-commit")

    actions = (f"start|type {MESSAGE}|typed|tab 2|orbit|multi 1|reading|changes|open|"
               f"change-path {MIXED}|selected|pick 0|picked|")
    gates = []
    if replace:
        actions += ("working 0|working|stage-review|stage-review|ack|ordinary-ack|replace|"
                    "stage-ready|save-wait stage-ok|approved-stage|stage-apply|staged|")
        gates.append(("stage-ready", before_stage, "stage-ok"))
    actions += ("review|commit-review|ack|commit-ready|save-wait commit-ok|approved-commit|"
                "commit|committed|changes-back|log")
    gates.append(("commit-ready", before_commit, "commit-ok"))
    case.intervene(actions, gates, first=True)

    tip = git(target, "rev-parse", "HEAD").decode().strip()
    assert tip != parent and git(target, "show", "-s", "--format=%P", tip).decode().strip() == parent
    assert git(target, "cat-file", "commit", tip).split(b"\n\n", 1)[1] == (MESSAGE + "\n").encode()
    tree = entries(target, parent)
    tree[MIXED] = index[MIXED]
    assert entries(target, tip) == tree and git(target, "show", tip + ":" + MIXED) == chosen
    assert entries(target) == index and staged(target) == [OTHER]
    assert (target / MIXED).read_bytes() == version("A2", "B1")
    assert git(target, "show", ":" + OTHER) == b"Unrelated staged\n"
    assert (target / OTHER).read_bytes() == b"Unrelated working copy\n"
    # Linked checkouts share only the change to the main branch ref.
    for member in TABS:
        ref = "refs/heads/main "
        assert expected[member]["refs"].count(ref + parent) == 1
        expected[member]["refs"] = expected[member]["refs"].replace(ref + parent, ref + tip)
    assert git_state(trees) == expected
    after = case.capture("after")
    for folder in (case.sibling.name, case.other.name):
        assert before[folder] == after[folder]
    done = case.screen("committed")
    assert done["changeOpen"] and done["changeTarget"] == str(target)
    assert "Committed locally" in done["notice"] and not done["files"] and not done["message"]
    if not replace:
        assert edits(case.patch("committed", MIXED, "unstaged")) == working_edits
    saved = read(case.home / "session.json")
    assert saved["lastCommit"]["commit"] == tip and saved["target"]["path"] == str(target)
    assert case.reading in launch(APP, case.root, case.screens, case.home)
    case.probe("restored")
    for name in ("log", "restored"):
        ui = case.screen(name)
        assert ui["sha"].endswith(case.reading) and ui["viewing"] == case.screen("reading")["viewing"]
        assert ui["target"] == done["target"] and not ui["files"] and not ui["message"]
    assert case.capture("restarted") == after
    print("Verified selected commit", tip, "from", "the whole working file" if replace else "the existing index")


if __name__ == "__main__":
    output = qa_output()
    output.mkdir(parents=True, exist_ok=False)
    browse(output / "browse")
    approval(output / "approval")
    commit_selected(output / "replace-working", replace=True)
    commit_selected(output / "keep-staged", replace=False)
    print("Verified native staged and working comparisons, pinned draft, review refusal, save retry and restart.")
