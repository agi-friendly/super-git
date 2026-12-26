"""Check that a log selection never grants or changes a Fetch approval."""

from dogfood import qa_output
from fetch_fixture import TABS, create
from fixture import git
from https_fixture import Server
from verify import PROBE, launch, read
from verify_fetch import check_updates, expected, snapshot
from verify_fetch_ui import MESSAGE, changes, check_review
from verify_https_ui import launch_ui
from verify_locate import snapshot as fingerprint
from verify_overview_ui import feed


SCOPE = "Open Tabs upstreams only. Log selections and filters have no effect."


def review(screen):
    check_review(screen)
    assert SCOPE in screen["fetchNote"]
    assert not screen["authOpen"] and not any(screen["fetchCredentials"])
    assert [row["folder"] for row in screen["overview"]] == list(TABS)


def preserved(start, end):
    for key in ("mgrTabs", "mgrTarget", "target", "viewing", "message", "files", "working",
                "query", "selectedRows", "sha", "rows", "sources", "refScope"):
        assert start[key] == end[key], key


def local(output):
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir(parents=True)
    create(root)

    def screen(name):
        return read(screens / (name + ".json"))

    def probe(actions):
        launch(PROBE, root, screens, state, tabs=TABS, actions=actions)

    # The first visit has no worktree to review. The fixture is available on
    # disk but is never implicitly opened by this empty session.
    before = fingerprint(root)
    launch(PROBE, root, screens, output / "empty-state", actions="empty")
    assert not screen("empty")["mgrTabs"] and not screen("empty")["fetchEnabled"]
    probe("start|tab 1|comet|pin|pinned|type " + MESSAGE + "|typed|pick 0|draft|tab 0|atlas|"
          "find ferry|filtered|review-fetch|toolbar|fetch-toggle 0|picked|fetch-close|cancelled|ov-close|back")
    filtered = screen("filtered")
    assert filtered["fetchEnabled"] and "Open Tabs" in filtered["fetchTip"]
    assert filtered["mgrTarget"] == str(root / "comet")
    assert filtered["query"] == "ferry" and len(filtered["rows"]) == 1
    assert filtered["message"] == MESSAGE and filtered["files"] == ["draft.txt"]
    review(screen("toolbar"))
    assert screen("picked")["fetchChecked"] == [True, False, False]
    assert screen("picked")["fetchCanExecute"]
    assert screen("cancelled")["ovMatches"] == feed(root, TABS)
    preserved(filtered, screen("back"))
    assert fingerprint(root) == before and not (state / "fetch.json").exists()

    # Both selected rows are in atlas. Approve only comet from the menu.
    # Previously checked atlas and its linked worktree must remain untouched.
    atlas = git(root / "atlas", "rev-list", "--topo-order", "HEAD").decode().splitlines()
    assert len(atlas) == 2
    baseline = snapshot(root)
    approved = expected(root, ("comet",))
    arrivals = changes(root, "comet")
    assert len(arrivals) == 1
    probe("resume|find Atlas Demo|by-author|multi 0,1|two|menu-fetch|menu|fetch-toggle 1|approved|"
          "fetch-execute|results|fetch-close|refreshed|ov-close|returned")
    two = screen("two")
    assert two["selectedRows"] == [0, 1] and two["query"] == "Atlas Demo"
    assert [row["sha"] for row in two["rows"]] == atlas
    assert two["mgrTarget"] == str(root / "comet") and two["message"] == MESSAGE
    assert two["files"] == ["draft.txt"]
    review(screen("menu"))
    assert screen("approved")["fetchChecked"] == [False, True, False]
    assert screen("approved")["fetchCanExecute"]
    results = screen("results")
    assert results["fetchStates"] == ["Skipped", "Updated", "Skipped"]
    assert results["fetchChanges"] == [[], arrivals, []]
    check_updates(root, baseline, approved)
    assert screen("refreshed")["ovMatches"] == feed(root, TABS)
    preserved(two, screen("returned"))


def blocked(output):
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    create(root)
    extra = ("Dawn", "Noon", "Dusk")
    for name in extra:
        git(root / "atlas", "worktree", "add", "-q", "-b", name, str(root / name))
        git(root / name, "branch", "--set-upstream-to=origin/main", name)
    git(root / "comet", "branch", "--unset-upstream")
    before = fingerprint(root)

    # Opening more tabs does not extend the existing four-checkout gate.
    for name, tabs, action, reason in (
        ("over-limit", ("atlas", "Atlas Review", *extra), "review-fetch", "5 worktrees"),
        ("no-upstream", ("comet",), "menu-fetch", "no configured upstream"),
    ):
        launch(PROBE, root, screens, output / name, tabs=tabs,
               actions=f"{name}-start|{action}|{name}|fetch-close|{name}-closed|ov-close|{name}-back")
        item = read(screens / (name + ".json"))
        assert item["fetchStates"] == ["Blocked"] and item["fetchChecked"] == [False]
        assert SCOPE in item["fetchNote"] and "No eligible groups" in item["fetchNote"]
        assert not item["fetchCanExecute"] and reason in item["fetchDetails"][0]
        assert not (output / name / "fetch.json").exists()
        assert fingerprint(root) == before


def offline_https(output):
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    with Server(root) as server:
        before = fingerprint(root)
        # Even with a demo account available on the private input pipe,
        # selecting rows and cancelling review must produce zero requests.
        launch_ui(output, server, overview=False, actions=(
            "start|multi 0,1|two|review-fetch|review|fetch-toggle 0|checked|"
            "fetch-close|closed|ov-close|back"))
        review(read(screens / "review.json"))
        checked = read(screens / "checked.json")
        assert checked["fetchChecked"] == [True, False, False]
        assert not checked["authOpen"] and not any(checked["fetchCredentials"])
        assert read(screens / "two.json")["selectedRows"] == [0, 1]
        preserved(read(screens / "two.json"), read(screens / "back.json"))
        assert not server.events and not server.transfers
        assert fingerprint(root) == before


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    local(output / "local")
    blocked(output / "blocked")
    offline_https(output / "https")
    print("Verified offline Fetch shortcuts, cancellation, separate approval, "
          "unchanged log selection and draft, blocked groups and zero loopback contacts.")


if __name__ == "__main__":
    run(qa_output())
