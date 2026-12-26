"""Exercise explicit fetch approval, recovery and stopping in the offscreen app."""

from dogfood import qa_output
from fetch_fixture import TABS, create, repair
from fixture import git
from verify import PROBE, launch, read
from verify_fetch import check_updates, expected, snapshot
from verify_locate import snapshot as fingerprint
from verify_overview_ui import feed


SELECT_ALL = "fetch-toggle 0|atlas|fetch-toggle 1|comet|fetch-toggle 2|approved"
MESSAGE = "Check the evening ferry times"


def changes(root, name):
    # Use the bare history before execution. A previously cached incoming
    # commit must stay in Overview but never count as a new arrival.
    tree = root / name
    remote = root / "remotes" / ("atlas.git" if name == "Atlas Review" else name + ".git")
    old = git(tree, "rev-parse", "@{u}").decode().strip()
    branch = git(tree, "symbolic-ref", "HEAD").decode().strip()
    return git(remote, "rev-list", old + ".." + branch).decode().splitlines()


def check_review(screen):
    assert screen["fetchMode"] == "review" and screen["fetchStates"] == ["Ready"] * 3
    assert screen["fetchChecked"] == [False] * 3 and not screen["fetchCanExecute"]


def check_return(start, end):
    assert start["message"] == MESSAGE and start["files"] == ["draft.txt"]
    assert start["combined"] and start["target"].startswith("atlas")
    for key in ("target", "viewing", "message", "files", "combined", "selected", "sha", "rows", "sources"):
        assert start[key] == end[key], key


def stop_after_current(output):
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    create(root)
    before = snapshot(root)
    approved = expected(root, ("atlas", "Atlas Review"))
    launch(PROBE, root, screens, output / "state", tabs=TABS, overview=True, actions=(
        "overview|fetch|review|" + SELECT_ALL + "|fetch-stop|stopped|fetch-close|refreshed|ov-close|back"))
    check_updates(root, before, approved)
    stopped = read(screens / "stopped.json")
    assert stopped["fetchStates"] == ["Updated", "Stopped", "Stopped"]
    assert list(map(len, stopped["fetchChanges"])) == [3, 0, 0]
    assert read(screens / "refreshed.json")["ovMatches"] == feed(root, TABS)


def wider_tabs(output):
    # The five-worktree history view cannot grant a wider fetch approval.
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    create(root)
    additional = ("Dawn", "Noon", "Dusk")
    for name in additional:
        git(root / "atlas", "worktree", "add", "-q", "-b", name, str(root / name))
        git(root / name, "branch", "--set-upstream-to=origin/main", name)
    before = fingerprint(root)
    same_family = ("atlas", "Atlas Review", *additional)
    launch(PROBE, root, screens, output / "large", tabs=same_family, overview=True,
           actions="five|fetch|blocked")
    assert len(read(screens / "five.json")["overview"]) == 5
    blocked = read(screens / "blocked.json")
    assert blocked["fetchStates"] == ["Blocked"] and not blocked["fetchCanExecute"]
    assert "5 worktrees" in blocked["fetchDetails"][0]
    launch(PROBE, root, screens, output / "mixed", tabs=(*TABS, "Dawn"), overview=True,
           actions="mixed|fetch|three-groups|fetch-toggle 0|three|fetch-toggle 1|four|fetch-close|done")
    review = read(screens / "four.json")
    assert review["fetchCanExecute"] and review["fetchChecked"] == [True, True, False]
    assert "4 of 4 worktrees" in review["fetchSummary"]
    assert fingerprint(root) == before


def check(output):
    output.mkdir(parents=True, exist_ok=False)
    root, screens, state = output / "repos", output / "screens", output / "state"
    create(root)
    screens.mkdir()

    def screen(name):
        return read(screens / (name + ".json"))

    def probe(actions, overview=False):
        launch(PROBE, root, screens, state, actions=actions, tabs=TABS, overview=overview)

    untouched = fingerprint(root)
    probe("start|type " + MESSAGE + "|typed|pick 0|draft|tab 1|view|pair|combined|overview|offline|"
          "fetch|review|fetch-toggle 0|selected|fetch-close|cancelled|ov-close|back")
    assert fingerprint(root) == untouched
    check_review(screen("review"))
    assert screen("selected")["fetchChecked"] == [True, False, False] and screen("selected")["fetchCanExecute"]
    check_return(screen("combined"), screen("back"))
    cached, = feed(root, TABS)
    assert screen("offline")["ovMatches"] == screen("cancelled")["ovMatches"] == [cached]

    before = snapshot(root)
    approved = expected(root, ("atlas", "Atlas Review", "comet"))
    atlas = changes(root, "atlas") + changes(root, "Atlas Review")
    comet = changes(root, "comet")
    probe("restart|pair|paired|overview|overview|fetch|unchecked|" + SELECT_ALL +
          "|fetch-execute|partial|fetch-row 0|family|fetch-details|incoming|close-detail|results|"
          "fetch-retry|retry|fetch-close|refreshed|ov-close|returned")
    check_updates(root, before, approved)
    check_review(screen("unchecked"))
    assert screen("approved")["fetchChecked"] == [True] * 3
    partial = screen("partial")
    assert partial["fetchMode"] == "results" and not partial["fetchCanExecute"]
    assert partial["fetchStates"] == ["Updated", "Updated", "Failed"]
    assert len(partial["fetchTimes"]) == 3 and all(partial["fetchTimes"])
    family, other, failed = partial["fetchChanges"]
    assert sorted(family) == sorted(atlas) and len(family) == 3 and cached["sha"] not in family
    assert other == comet and len(other) == 1 and not failed
    detail = screen("incoming")
    assert detail["commitID"] == family[0] and detail["fileCount"] == 1
    assert detail["patch"].encode() == git(root / "atlas", "diff", "--full-index", family[0] + "^", family[0])
    retry = screen("retry")
    assert retry["fetchMode"] == "review" and retry["fetchChecked"]
    assert not any(retry["fetchChecked"]) and not retry["fetchCanExecute"]
    assert screen("refreshed")["ovMatches"] == feed(root, TABS)
    assert cached in screen("refreshed")["ovMatches"]
    check_return(screen("paired"), screen("returned"))

    # Simulate a repaired server outside the interval attributed to the app.
    # The new process must not repeat the two successful groups.
    new = repair(root)
    before = snapshot(root)
    approved = expected(root, ("beacon",))
    probe("relaunch|fetch|fresh|fetch-toggle 2|only-beacon|fetch-execute|repaired|"
          "fetch-close|complete|ov-close|finished", overview=True)
    check_updates(root, before, approved)
    check_review(screen("fresh"))
    assert screen("only-beacon")["fetchChecked"] == [False, False, True]
    assert screen("repaired")["fetchStates"] == ["Skipped", "Skipped", "Updated"]
    assert screen("repaired")["fetchChanges"] == [[], [], [new]]
    assert screen("complete")["ovMatches"] == feed(root, TABS)
    for key in ("target", "message", "files"):
        assert screen("finished")[key] == screen("combined")[key]

    # Drop a real response after the selected family has published.
    # Do not infer success on restart, or continue into the queued group.
    other = output / "interrupted"
    repos = other / "repos"
    create(repos)
    proof = other / "screens"
    proof.mkdir()
    before = snapshot(repos)
    approved = expected(repos, ("atlas", "Atlas Review"))
    launch(PROBE, repos, proof, other / "state", tabs=TABS, overview=True, actions=(
        "overview|fetch|review|fetch-toggle 0|a|fetch-toggle 1|ab|fetch-lost|lost"))
    check_updates(repos, before, approved)
    lost = read(proof / "lost.json")
    assert lost["fetchStates"] == ["Unconfirmed", "Stopped", "Skipped"]
    assert not any(lost["fetchChanges"])
    before = fingerprint(repos)
    launch(PROBE, repos, proof, other / "state", tabs=TABS, overview=True, actions=(
        "again|fetch|review-again|fetch-close|back"))
    assert fingerprint(repos) == before
    reopened = read(proof / "review-again.json")
    assert "Unconfirmed" in reopened["fetchDetails"][0] and not any(reopened["fetchChecked"])

    stop_after_current(output / "stop")
    wider_tabs(output / "wide")
    print("Verified cancellation, explicit group approval, partial fetch, new patches, draft preservation, "
          "a beacon-only retry and stop after the current group.")


if __name__ == "__main__":
    check(qa_output())
