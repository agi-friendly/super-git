"""Drive the offscreen Repo Space overview against local, disposable Git data."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
import time

from fixture import git
from morning_fixture import TABS, create
from verify import APP, PROBE, launch, read
from verify_locate import snapshot
from verify_overview import counts, history


def feed(root, names, revision="HEAD..@{upstream}"):
    # Python's stable sort preserves tab order when the two tips share a time.
    rows = [(entry["timestamp"], dict(folder=name, sha=entry["sha"], author=entry["author"],
                                     subject=entry["subject"]))
            for name in names for entry in history(root / name, revision)]
    return [row for _, row in sorted(rows, key=lambda item: -item[0])]


def verify_rows(root, rows):
    assert [row["folder"] for row in rows] == list(TABS)
    for row in rows:
        tree = root / row["folder"]
        assert row["pinned"] == (tree.name == "atlas")
        assert row["viewed"] == (tree.name == "comet")
        assert not row["error"] and not row.get("statusError")
        assert row["head"] == git(tree, "rev-parse", "HEAD").decode().strip()
        assert row["branch"] == git(tree, "symbolic-ref", "--short", "HEAD").decode().strip()
        for key, count in counts(tree).items():
            assert row[key] == count, (tree.name, key)
        if tree.name == "Atlas Review":
            assert row["tracking"] == "missing" and row["comparisonError"]
            assert row["upstream"] == "refs/remotes/origin/review"
            assert all(row.get(k) is None for k in ("ahead", "behind", "upstreamTip", "refUpdatedAt"))
            continue
        assert row["tracking"] == "remote" and not row.get("comparisonError")
        assert row["upstream"] == git(tree, "rev-parse", "--symbolic-full-name", "@{u}").decode().strip()
        assert row["upstreamTip"] == git(tree, "rev-parse", "@{u}").decode().strip()
        sides = git(tree, "rev-list", "--count", "--left-right", "HEAD...@{u}")
        assert (row["ahead"], row["behind"]) == tuple(map(int, sides.split()))
        entry = git(tree, "reflog", "show", "-1", "--date=unix", "--format=%gD", row["upstream"])
        assert row["refUpdatedAt"] == int(entry.decode().split("@{")[1].split("}")[0])


def wait_for_selection(screens, pending):
    deadline = time.monotonic() + 18
    while not (screens / "ready.json").is_file():
        if pending.done():
            pending.result()
            raise AssertionError("Probe exited before the comparison")
        if time.monotonic() > deadline:
            raise TimeoutError("Expected the incoming selection")
        time.sleep(0.02)


def verify_drift(output):
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    create(root)
    atlas = root / "atlas"
    ref = "refs/remotes/origin/main"
    old = git(atlas, "rev-parse", ref).decode().strip()
    new = git(atlas, "rev-parse", ref + "^").decode().strip()
    before = snapshot(root)
    # The selected commit stays reachable. A different tracking tip alone
    # must invalidate the original comparison before opening its patch.
    actions = ("start|overview|list|ov-row 0|atlas|ov-scope 1|single|ov-pick 1|ready|"
               "ov-drift|refused|ov-refresh|fresh|ov-pick 0|new-tip|ov-details|verified|close-detail|back")
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, PROBE, root, screens, output / "state", actions=actions, tabs=TABS)
        wait_for_selection(screens, pending)
        assert snapshot(root) == before
        git(atlas, "update-ref", ref, new, old)
        changed = snapshot(root)
        (screens / "continue").touch()
        pending.result()
    assert snapshot(root) == changed
    assert read(screens / "ready.json")["ovMatches"][1]["sha"] == new
    refused = read(screens / "refused.json")
    assert "Cannot inspect" in refused["ovNotice"] and "Refresh" in refused["ovNotice"]
    assert "commitID" not in refused and "patch" not in refused
    fresh = read(screens / "fresh.json")
    assert fresh["overview"][0]["upstreamTip"] == new and fresh["overview"][0]["behind"] == 2
    assert fresh["ovMatches"] == feed(root, ["atlas"])
    assert read(screens / "verified.json")["commitID"] == new
    assert fresh["ovFocused"] == new

    # A removed selection must not jump to an unrelated commit on refresh.
    other = output / "removed"
    other.mkdir()
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, PROBE, root, other, output / "state", tabs=TABS, actions=(
            "start|overview|all|ov-row 0|atlas|ov-scope 1|ready|ov-drift|refused|ov-refresh|missing"))
        wait_for_selection(other, pending)
        assert snapshot(root) == changed
        git(atlas, "update-ref", ref, new + "^", new)
        changed = snapshot(root)
        (other / "continue").touch()
        pending.result()
    assert snapshot(root) == changed
    missing = read(other / "missing.json")
    assert len(missing["ovMatches"]) == 1 and not missing["ovFocused"] and not missing["ovCanInspect"]
    assert "no longer" in missing["ovNotice"]


def check(output):
    output.mkdir(parents=True, exist_ok=False)
    root, screens, state = output / "repos", output / "screens", output / "state"
    create(root)
    screens.mkdir()
    before = snapshot(root)

    def screen(name):
        return read(screens / (name + ".json"))

    def probe(actions, home=state, tabs=TABS):
        launch(PROBE, root, screens, home, actions=actions, tabs=tabs)
        assert snapshot(root) == before, "Overview changed a worktree or Git metadata"

    probe("start|type Review the harbor route|typed|pick 0|draft|tab 1|view|pair|combined|"
          "overview|overview|ov-pick 0|first|ov-details|incoming|close-detail|list|"
          "ov-pick 1|second|ov-details|twin|close-detail|back|ov-row 1|comet|"
          "ov-scope 1|single|ov-pick 1|chosen|ov-refresh|refresh|ov-feed 1|recent|ov-close|returned")
    initial = screen("overview")
    verify_rows(root, initial["overview"])
    incoming = feed(root, TABS[:3])
    assert initial["ovMatches"] == incoming and len(incoming) == 5
    assert initial["ovFocused"] == incoming[0]["sha"]
    assert incoming[0]["subject"] == incoming[1]["subject"] and incoming[0]["sha"] != incoming[1]["sha"]
    for row, name in zip(incoming, ("incoming", "twin")):
        detail = screen(name)
        sha = row["sha"]
        assert detail["commitID"] == sha and detail["fileCount"] == 1
        assert detail["patch"].encode() == git(root / row["folder"], "diff", "--full-index", sha + "^", sha)
    assert screen("incoming")["patch"] != screen("twin")["patch"]
    for name in ("single", "refresh"):
        assert screen(name)["ovRow"] == 1 and screen(name)["ovMatches"] == feed(root, ["comet"])
    assert screen("refresh")["ovFocused"] == screen("chosen")["ovMatches"][1]["sha"]
    assert screen("recent")["ovMatches"] == feed(root, ["comet"], "HEAD")
    combined = screen("combined")
    assert combined["combined"] and combined["files"] == ["draft.txt"] and combined["message"]
    for key in ("viewing", "target", "message", "files", "combined", "sha", "selected", "rows", "sources"):
        assert screen("returned")[key] == combined[key], key

    # Reset only the live filter. A separate process should restore the
    # explicitly saved watch and recompute its results from local refs.
    probe("again|overview|all|ov-author Evan, Foo|evan|ov-reset|everyone|ov-no-key|untagged|"
          "ov-author Mira, Foo|authors|ov-search café|match|"
          "ov-save|saved|ov-reset|reset|ov-close|closed")
    assert screen("evan")["ovMatches"] == [row for row in incoming if row["author"] == "Evan Cole"]
    assert screen("untagged")["ovMatches"] == [
        row for row in incoming if not row["subject"].startswith(("MAP-", "SKY-"))]
    assert screen("authors")["ovMatches"] == [row for row in incoming if row["author"] == "Mira Park"]
    assert screen("reset")["ovMatches"] == incoming and not screen("reset")["ovNoKey"]
    probe("restart|overview|restored|ov-reset|clear|ov-row 2|beacon|ov-open|opened")
    for name in ("match", "restored"):
        watch = screen(name)
        assert watch["ovNoKey"] and watch["ovAuthor"] == "Mira, Foo" and watch["ovSearch"] == "café"
        assert watch["ovMatches"] == [row for row in incoming if "café" in row["subject"]]
    opened = screen("opened")
    assert screen("beacon")["ovCanOpen"] and opened["viewing"].startswith("beacon")
    assert opened["sha"].endswith(git(root / "beacon", "rev-parse", "HEAD").decode().strip())
    for key in ("target", "message", "files"):
        assert opened[key] == combined[key]

    probe("edge|overview|states|ov-row 1|missing|ov-scope 1|no-feed|ov-close|edge-end",
          output / "edge-state", ("atlas", "gone", "empty", "Atlas Notes"))
    _, missing, unborn, notes = screen("states")["overview"]
    assert missing["error"] and not screen("missing")["ovCanOpen"]
    assert unborn["tracking"] == "unborn" and unborn.get("head") is None
    assert notes["tracking"] == "none" and notes.get("upstream") is None
    assert "unavailable" in screen("no-feed")["ovCount"].lower()
    assert not screen("no-feed")["ovMatches"] and not screen("no-feed")["ovCanInspect"]
    probe("home|overview|saved-again|ov-reset|no-filter|ov-save|forgot|ov-feed 1|heads|"
          "ov-pick 0|head-row|ov-details|local-details|close-detail|heads-again|ov-close|end")
    local = screen("local-details")
    assert local["commitID"] == screen("heads")["ovMatches"][0]["sha"] and local["evidence"] == "Git object only"
    session = read(state / "session.json")
    assert "watch" not in session and session["drafts"][0]["message"] == combined["message"]
    assert not ((state / "session.json").stat().st_mode & 0o077)
    # The direct launch also reads the pinned log. A configured filter must
    # not run on either path, even before the overview sheet appears.
    atlas = root / "atlas"
    (atlas / ".gitattributes").write_text("*.txt filter=example\n")
    git(atlas, "config", "filter.example.clean", 'tee "$HOME/filter-ran"')
    (root / ".home" / ".gitconfig").write_text(
        f'[trace2]\n    eventTarget = "{root / ".home" / "trace-ran"}"\n')
    guarded = output / "guarded-state"
    before = snapshot(root)
    launched = launch(APP, root, screens, guarded, tabs=TABS, overview=True)
    assert launched.strip() == "Space Overview 4 of 4 worktrees 5 incoming 5 matches"
    assert snapshot(root) == before
    launch(PROBE, root, screens, guarded, actions="guarded|ov-close|guarded-log", tabs=TABS, overview=True)
    guarded_row = screen("guarded")["overview"][0]
    assert "filter" in guarded_row["statusError"].lower() and guarded_row.get("staged") is None
    assert guarded_row["behind"] == 3 and not screen("guarded-log")["commitEnabled"]
    assert snapshot(root) == before

    verify_drift(output / "drift")
    print("Verified four worktrees, five incoming commits, exact patches, saved filters, "
          "draft preservation, unavailable checkouts and tracking drift. Read-only snapshots match.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_overview_ui.py <new-output-directory>")
    check(Path(sys.argv[1]).resolve())
