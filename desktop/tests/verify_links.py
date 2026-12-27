"""Exercise explicit links from the native log, including stale Git history."""

import json

from dogfood import qa_output
import fixture
import verify_locate
from fixture import git
from verify import APP, PROBE, launch, read, snapshot


def checkout_files(root):
    # HOME belongs to the test process. Include everything inside the actual
    # checkouts, even their reflogs and object files, in the read-only check.
    return {p: item for p, item in verify_locate.snapshot(root).items() if p.parts[0] != ".home"}


class Run:
    def __init__(self, output, tabs):
        output.mkdir(parents=True, exist_ok=False)
        self.root = output / "repos"
        self.state = output / "state"
        self.screens = output / "screens"
        self.screens.mkdir()
        self.tabs = tabs
        self.store = self.state / "linked-work.json"

    def probe(self, actions, folder=None):
        before = checkout_files(self.root)
        launch(PROBE, self.root, self.screens, self.state, folder, actions, self.tabs)
        assert checkout_files(self.root) == before, "Log navigation changed Git or a working file"

    def screen(self, name):
        return read(self.screens / (name + ".json"))

    def group(self):
        groups = read(self.store)["groups"]
        assert len(groups) == 1
        return groups[0]


def history(output):
    run = Run(output, ("atlas", "comet", "Atlas Review", "Atlas Notes"))
    fixture.create(run.root, folders=True)
    expected = read(run.root / "expected.json")
    a = expected["atlas"]["commits"][100]["sha"]
    b = expected["comet"]["commits"][0]["sha"]
    c = expected["Atlas Review"]["commits"][0]["sha"]
    before = snapshot(run.root, output / "before.json")
    screen, probe = run.screen, run.probe

    probe("start|type Keep the evening draft|typed|pick 0|pick|more|all|cross|old|mark|marked")
    assert screen("old")["selected"] == 100 and screen("old")["sha"].endswith(a)
    assert not screen("old")["badges"] and not read(run.store)["groups"]
    assert read(run.store)["pending"]["sha"] == a
    probe("restart-mark|tab 1|second|mark|naming|cancel-link|cancelled|mark|review|"
          "name Harbor nights|created|related|members|member 0|other-end|open-member|jump-a")
    assert screen("restart-mark")["marked"] and screen("cancelled")["marked"]
    assert not screen("created")["marked"] and screen("created")["jump"]
    assert screen("members")["members"] == [a, b]
    assert screen("members")["memberStates"] == ["Available", "Available"]
    assert screen("other-end")["selectedMember"] == a
    assert screen("jump-a")["badges"] == [100] and screen("jump-a")["sha"].endswith(a)
    assert run.store.stat().st_mode & 0o777 == 0o600
    group = run.group()
    assert group["name"] == "Harbor nights" and group["id"]
    first, second = group["commits"]
    assert first["location"]["family"] != second["location"]["family"]
    for record in group["commits"]:
        assert set(record) == {"sha", "location"} and record["location"]["instance"]
    assert "Keep the evening draft" not in run.store.read_text()
    assert expected["atlas"]["commits"][100]["subject"] not in run.store.read_text()

    probe("restart-a|jump|jump-b|back|return-a|jump|to-b")
    assert screen("restart-a")["selected"] == 100
    assert screen("jump-b")["sha"].endswith(b) and screen("jump-b")["back"]
    assert screen("return-a")["sha"].endswith(a)
    assert b in launch(APP, run.root, run.screens, run.state, tabs=run.tabs)
    probe("restart-b|jump|reverse|tab 2|third|related|add-sheet|add-member|triple|"
          "rename Evening route|renamed|member 0|first-row|open-member|from-third")
    assert screen("restart-b")["jump"] and screen("reverse")["sha"].endswith(a)
    assert screen("third")["sha"].endswith(c) and not screen("third")["jump"]
    assert screen("add-sheet")["addMember"]
    assert screen("triple")["members"] == [a, b, c]
    assert run.group()["id"] == group["id"] and run.group()["name"] == "Evening route"
    assert screen("from-third")["sha"].endswith(a) and not screen("from-third")["jump"]
    for name in ("jump-a", "jump-b", "reverse", "third", "from-third"):
        assert screen(name)["target"] == screen("start")["target"]
        assert screen(name)["message"] == "Keep the evening draft"
        assert screen(name)["files"] == ["draft.txt"]

    # A link can also start in a filtered combined view. A single commit
    # can belong to multiple named groups. Neither group overwrites the other.
    probe("reload|tab 1|comet|pair|both|find " + a[:12] +
          "|filtered|mark|mark-filtered|clear|combined|tab 3|notes|mark|new-pair|"
          "name evening route|duplicate|name Lighthouse|two-groups|related|by-name|"
          "group-search evening|found|member 2|drop-third|unlink|confirm|keep-link|kept|"
          "unlink|prompt|confirm-unlink|pair-left|close-links|closed")
    assert screen("filtered")["sources"] == ["atlas"] and screen("filtered")["badges"] == [0]
    assert "unique" in screen("duplicate")["naming"]
    assert screen("found")["group"] == "Evening route"
    assert screen("kept")["members"] == [a, b, c] and screen("pair-left")["members"] == [a, b]
    assert len(read(run.store)["groups"]) == 2
    probe("notes-again|related|removing|unlink|prompt-pair|confirm-unlink|one-left|close-links|end")
    assert run.group()["id"] == group["id"] and run.group()["name"] == "Evening route"
    assert snapshot(run.root, output / "after.json") == before
    return {"name": run.group()["name"], "first": a, "second": b, "third": c}


def separate_commits(output):
    # Two separate user-approved commits, never a batch action. The link
    # controls operate only after each helper has returned a verified receipt.
    run = Run(output, ("atlas", "comet"))
    fixture.create(run.root)
    first, second = run.root / "atlas", run.root / "comet"
    parents = [git(t, "rev-parse", "HEAD").decode().strip() for t in (first, second)]
    trees = [git(t, "write-tree").decode().strip() for t in (first, second)]
    initial = snapshot(run.root, output / "before.json")
    launch(PROBE, run.root, run.screens, run.state, actions=(
        "start|type Map the evening walk|atlas-draft|staged|atlas-picks|tab 1|reading-other|"
        "review|atlas-review|ack|atlas-approved|commit|atlas-created"), tabs=run.tabs)
    a = git(first, "rev-parse", "HEAD").decode().strip()
    assert a != parents[0] and not run.store.exists()
    assert git(second, "rev-parse", "HEAD").decode().strip() == parents[1]
    assert run.screen("atlas-created")["sha"].endswith(parents[1])
    run.probe("resume|mark-last|first-marked")
    assert read(run.store)["pending"]["sha"] == a
    launch(PROBE, run.root, run.screens, run.state, actions=(
        "next|pin|pin-comet|type Publish the night sky calendar|comet-draft|staged|comet-picks|"
        "tab 0|reading-first|review|comet-review|ack|comet-approved|commit|comet-created"), tabs=run.tabs)
    b = git(second, "rev-parse", "HEAD").decode().strip()
    assert b != parents[1] and not read(run.store)["groups"]
    assert run.screen("comet-created")["sha"].endswith(a)
    for checkout, parent, tree in zip((first, second), parents, trees):
        assert git(checkout, "show", "-s", "--format=%P %T", "HEAD").decode().strip() == f"{parent} {tree}"
    after = snapshot(run.root, output / "after.json")
    for name in initial:
        if name in ("atlas", "Atlas Review", "Atlas Notes"):
            initial[name]["refs"] = initial[name]["refs"].replace(parents[0], a)
        if name == "comet":
            initial[name]["refs"] = initial[name]["refs"].replace(parents[1], b)
    assert after == initial

    run.probe("receipt|mark-last|two-receipts|name 야간 산책|linked|related|group|"
              "member 1|partner|open-member|comet|jump|atlas")
    assert [entry["sha"] for entry in run.group()["commits"]] == [a, b]
    assert run.screen("comet")["sha"].endswith(b)
    assert run.screen("atlas")["sha"].endswith(a)
    assert run.screen("atlas")["target"] == "comet    ·    main"
    assert snapshot(run.root, output / "after-link.json") == after
    return {"atlas": a, "comet": b}


def stale(output):
    run = Run(output, ("city", "other", "Review"))
    root = run.root
    (root / ".home").mkdir(parents=True)
    main, other, linked = (root / name for name in run.tabs)
    base = verify_locate.create(main)
    assert base == verify_locate.create(other)
    git(main, "worktree", "add", "-q", "-b", "review", str(linked))
    probe, screen = run.probe, run.screen
    probe("base|tab 1|twin|pair|same-sha")
    assert len(screen("same-sha")["rows"]) == 2 and not run.store.exists()
    assert not screen("same-sha")["badges"]

    # Link independent families with exactly the same SHA. The linked checkout
    # can see the original membership but is never a silent fallback.
    probe("other|mark|mark-b|tab 2|review|mark|explicit|name Same object|pair|tab 1|origin")
    first, second = run.group()["commits"]
    assert first["sha"] == second["sha"] == base
    assert first["location"]["family"] != second["location"]["family"]
    linked.rename(root / "moved")
    probe("restart|jump|refused|related|missing|member 1|missing-selected|close-links|still-b|"
          "tab 0|sibling|related|recover|add-member|rebound|close-links|main|jump|twin-again")
    assert "missing" in screen("refused")["status"].lower()
    assert screen("refused")["viewing"] == screen("origin")["viewing"]
    assert screen("missing")["memberStates"] == ["Available", "Missing checkout"]
    assert not screen("missing-selected")["openMember"]
    assert screen("recover")["addTitle"] == "Use This Checkout"
    assert screen("rebound")["memberStates"] == ["Available", "Available"]
    assert screen("twin-again")["viewing"] == screen("origin")["viewing"]
    rebound = run.group()["commits"][1]
    assert rebound["location"]["path"] == str(main) and rebound["sha"] == base

    # Explicitly edit the fixture between launches. No application action
    # rewrites a commit, deletes an object or moves a checkout.
    (main / "route.md").write_text("A completely different route\n")
    git(main, "add", "route.md")
    git(main, "commit", "--amend", "-qm", "Start the route", step=1)
    replacement = git(main, "rev-parse", "HEAD").decode().strip()
    assert replacement != base
    assert git(main, "show", "-s", "--format=%s %at %ct", base) == git(main, "show", "-s", "--format=%s %at %ct", replacement)
    original = run.store.read_bytes()
    probe("resume|jump|old-tip|related|outside|member 1|unreachable|close-links|kept")
    assert screen("outside")["memberStates"] == ["Available", "Outside history"]
    assert not screen("unreachable")["openMember"]
    assert screen("old-tip")["viewing"] == screen("origin")["viewing"]
    (main / ".git/objects" / base[:2] / base[2:]).rename(root / "retired-object")
    probe("same-origin|related|lost|member 1|gone|close-links|safe")
    assert screen("lost")["memberStates"] == ["Available", "Missing commit"]
    assert not screen("gone")["openMember"]

    main.rename(root / "retired-city")
    assert verify_locate.create(main) == base
    probe("same-sha-again|related|replaced|member 1|wrong-copy|close-links|refuse|jump|unchanged")
    assert screen("replaced")["memberStates"] == ["Available", "Identity changed"]
    assert not screen("wrong-copy")["openMember"] and run.store.read_bytes() == original
    assert screen("unchanged")["viewing"] == screen("origin")["viewing"]
    run.store.write_bytes(b'{"version":999,"groups":[]}')
    probe("future")
    assert "Links paused" in screen("future")["linkSummary"]
    assert run.store.read_bytes() == b'{"version":999,"groups":[]}'
    run.store.write_bytes(original)
    return {"original": base, "same_subject_different_id": replacement}


def legacy(output):
    run = Run(output, ("city", "other"))
    (run.root / ".home").mkdir(parents=True)
    for name in run.tabs:
        verify_locate.create(run.root / name)
    run.probe("first|mark|marked|tab 1|other|mark|review|name Old link|saved")

    # Model an older private profile. The selected tab acquires a live
    # identity on launch. The other must be reopened before using its link.
    links = read(run.store)
    session = read(run.state / "session.json")
    for record in links["groups"][0]["commits"] + session["visits"]:
        del record["location"]["memberId"]
    del session["target"]["memberId"]
    run.store.write_text(json.dumps(links))
    (run.state / "session.json").write_text(json.dumps(session))
    original = run.store.read_bytes()
    run.probe("restart|related|legacy|member 0|unverified|close-links|back|"
              "tab 0|reopened|related|checked|close-links|return|jump|partner")
    assert run.screen("legacy")["memberStates"] == ["Check failed", "Available"]
    assert not run.screen("unverified")["openMember"]
    assert run.screen("checked")["memberStates"] == ["Available", "Available"]
    assert run.screen("partner")["viewing"] == run.screen("other")["viewing"]
    assert run.store.read_bytes() == original


if __name__ == "__main__":
    output = qa_output()
    output.mkdir(parents=True, exist_ok=False)
    result = {"receipts": separate_commits(output / "receipts"),
              "history": history(output / "history"), "stale": stale(output / "stale")}
    legacy(output / "legacy")
    (output / "results.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified two-way navigation, relaunch, group edits, identity, rewrite, missing paths and explicit checkout repair.")
