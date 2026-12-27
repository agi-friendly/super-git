"""Only a confirmed work target may retain draft text across a HEAD change."""

from concurrent.futures import ThreadPoolExecutor
import json
import time

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import commit, git
from verify import APP, PROBE, launch, read


MESSAGE = "Keep the evening walk\n\nCheck the return route."
OTHER = "Review the riverside route"


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, screens, state = output / "repos", output / "screens", output / "state"
    screens.mkdir()
    (root / ".home").mkdir(parents=True)
    (root / "expected.json").write_text("{}")
    atlas, comet = root / "atlas", root / "comet"
    checkout(atlas)
    checkout(comet)
    (atlas / "walk.md").write_text("After sunset\n")
    (comet / "route.md").write_text("From the pier\n")
    git(comet, "add", "route.md")
    (comet / "route.md").write_text("To the river\n")

    def screen(name):
        return read(screens / (name + ".json"))

    def draft(saved, tree):
        return next(item for item in saved["drafts"] if item["location"]["path"] == str(tree))

    def copy(name, saved):
        home = output / name
        home.mkdir()
        (home / "session.json").write_text(json.dumps(saved))
        return home

    def probe(actions, home=state):
        before = snapshot(root)
        launch(PROBE, root, screens, home, actions=actions)
        assert snapshot(root) == before
        return read(home / "session.json")

    before = snapshot(root)
    typed = MESSAGE.replace("\n", "\\n")
    launch(PROBE, root, screens, state, tabs=("atlas", "comet"),
           actions=f"start|type {typed}|typed|pick 0|picked|tab 1|away|pin|second|type {OTHER}|"
                   "other|pick 0|mixed|working 0|overridden|tab 0|first|pin|pinned|tab 1|browsing")
    assert snapshot(root) == before
    original = read(state / "session.json")
    a, b = draft(original, atlas), draft(original, comet)
    assert a["message"] == MESSAGE and b["message"] == OTHER
    assert b["workingOverrides"] == ["route.md"]
    assert original["target"] == a["location"]
    assert original["visits"][0]["location"] == b["location"]

    # The only change is an independent commit. There is nothing staged
    # to select when the user returns to the original working-only draft.
    commit(atlas, "map.md", "Add a route map", 2)
    current = git(atlas, "rev-parse", "HEAD").decode().strip()
    assert current != a["head"] and not git(atlas, "diff", "--cached", "--name-only")
    cancelled = probe("moved|head-review|question|head-cancel|cancelled")
    assert cancelled["drafts"] == original["drafts"]
    question = screen("question")["headQuestion"]
    assert all(value in question for value in (str(atlas), a["head"], current, "main"))
    for name in ("moved", "cancelled"):
        ui = screen(name)
        assert ui["headCanReview"] and not ui["editable"] and not any(ui["enabled"])
        assert not ui["stageEnabled"] and not ui["commitEnabled"]
        assert ui["working"] == ["walk.md"] and ui["message"] == MESSAGE
        assert "comet" in ui["viewing"] and "atlas" in ui["target"]

    reset = probe("retry|head-review|confirm|head-confirm|cleared")
    assert draft(reset, atlas) == dict(a, files=[], head=current)
    assert draft(reset, comet) == b and reset["space"] == original["space"]
    assert screen("cleared")["sha"] == screen("moved")["sha"]
    assert screen("cleared")["editable"] and not screen("cleared")["headCanReview"]
    assert not screen("cleared")["files"] and not screen("cleared")["working"]
    before = snapshot(root)
    assert original["visits"][0]["selection"] in launch(APP, root, screens, state)
    assert snapshot(root) == before
    again = probe("restored|pick 0|fresh|stage-review|preview|cancel|kept")
    assert not screen("restored")["files"] and screen("restored")["message"] == MESSAGE
    assert "After sunset" in screen("preview")["diff"]
    assert draft(again, atlas)["head"] == current and draft(again, comet) == b

    # A missing generation needs explicit confirmation even on the same
    # branch and SHA. Previously chosen mixed versions must not survive.
    legacy = read(state / "session.json")
    legacy["target"] = b["location"]
    del draft(legacy, comet)["location"]["memberId"]
    old = copy("legacy", legacy)
    cancelled = probe("older|head-review|unknown|head-cancel|retained", old)
    assert "generation" in screen("unknown")["headQuestion"]
    assert cancelled["drafts"] == legacy["drafts"] and not any(screen("retained")["checked"])
    reviewed = probe("previous|head-review|accept|head-confirm|renewed", old)
    assert draft(reviewed, comet) == dict(location=b["location"], head=b["head"], message=OTHER, files=[])
    assert draft(reviewed, atlas) == draft(legacy, atlas)
    assert probe("renewed-restart", old)["drafts"] == reviewed["drafts"]
    assert screen("renewed-restart")["editable"] and not screen("renewed-restart")["working"]

    # A different known generation at the same path must stay separate.
    mismatch = read(state / "session.json")
    draft(mismatch, atlas)["location"]["memberId"] = b["location"]["memberId"]
    saved = probe("mismatch", copy("different", mismatch))
    assert not screen("mismatch")["headCanReview"] and not screen("mismatch")["message"]
    assert saved["drafts"] == mismatch["drafts"]

    # A branch change requires review even at an identical tip. A second
    # advance while the confirmation is open invalidates what was shown.
    git(atlas, "switch", "-q", "-c", "review-routes")
    assert git(atlas, "rev-parse", "HEAD").decode().strip() == current
    before = snapshot(root)
    with ThreadPoolExecutor(max_workers=1) as pool:
        actions = "renamed|head-review|ready|head-after-drift|refused"
        attempt = pool.submit(launch, PROBE, root, screens, state, actions=actions)
        deadline = time.monotonic() + 20
        while not (screens / "ready.json").is_file():
            if attempt.done():
                attempt.result()
                raise AssertionError("Missing confirmation")
            assert time.monotonic() < deadline, "Confirmation did not open"
            time.sleep(0.02)
        assert snapshot(root) == before
        question = screen("ready")["headQuestion"]
        assert question.count(current) == 2 and "main" in question and "review-routes" in question
        commit(atlas, "map.md", "Add a second route", 3)
        changed = snapshot(root)
        (screens / "continue").touch()
        attempt.result()
    assert snapshot(root) == changed
    assert screen("refused")["message"] == MESSAGE and screen("refused")["working"] == ["walk.md"]
    assert "changed" in screen("refused")["status"].lower(), screen("refused")["status"]
    assert read(state / "session.json")["drafts"] == again["drafts"]
    fresh = probe("updated|head-review|new-question|head-confirm|accepted")
    assert draft(fresh, atlas)["head"] == git(atlas, "rev-parse", "HEAD").decode().strip()
    assert draft(fresh, atlas)["location"]["branch"] == "review-routes"
    assert not draft(fresh, atlas)["files"] and draft(fresh, comet) == b
    print("Verified HEAD review, cancellation, restart, fresh preview, legacy mixed selections "
          "and branch drift. All measured Git fingerprints match.")


if __name__ == "__main__":
    run(qa_output())
