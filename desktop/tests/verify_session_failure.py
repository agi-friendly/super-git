"""Fail only the private session write, after a native review or during editing."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import shutil
import time
import unicodedata

from dogfood import qa_output
from verify import APP, PROBE, launch, read
from verify_locate import snapshot as fingerprint
from verify_work import APPROVE, Case, FILES, MESSAGES, TWO


def block(case):
    # Keep the support directory writable so the independent receipt and
    # recovery record can still be published. Never touch a user profile.
    session = case.home / "session.json"
    session.rename(case.out / "last-good.json")
    session.mkdir()


def restore(case):
    session = case.home / "session.json"
    assert session.is_dir() and not any(session.iterdir())
    session.rename(case.out / "blocked-slot")
    shutil.copyfile(case.out / "last-good.json", session)
    return read(session)


def assert_unsaved(screen):
    assert screen["savePending"] and screen["canRetrySave"]
    assert "session" in screen["saveWarning"].lower(), screen["saveWarning"]


def assert_saved(screen):
    assert not screen["savePending"] and not screen["canRetrySave"]
    assert not screen["saveWarning"] and not screen["saveExitPrompt"]


def single(output):
    case = Case(output)
    before = case.snapshot("before")
    message = "Map the café route"
    # Commit just the indexed version of one mixed file on a linked checkout
    # while another repository is on screen. Retry while storage is still bad.
    case.intervene(f"start|type {message}|typed|pick 0|picked|tab 1|other|"
                   "review|preview|ack|ready|after-drift|done|files guide|filtered|"
                   "save-retry|blocked", lambda: block(case))
    case.assert_refs(before, case.snapshot("after"), [0])
    case.verify_commits([0], shared=message)
    commit = case.head(0)
    for name in ("done", "filtered", "blocked"):
        screen = case.screen(name)
        assert_unsaved(screen)
        assert "commit" in screen["saveWarning"].lower()
        assert screen["target"] == case.screen("picked")["target"]
        assert screen["viewing"] == case.screen("other")["viewing"]
        assert not screen["message"] and not screen["files"]
    assert "Committed locally" in case.screen("done")["notice"]
    assert case.screen("filtered")["visibleFiles"] == 1
    prior = restore(case)
    draft, = prior["drafts"]
    assert draft["message"] == message and draft["head"] == case.parents[0]
    assert [item["path"] for item in draft["files"]] == [FILES[0]]
    assert prior["commitReview"]["draft"] == draft
    plan = prior["commitReview"]["planId"]
    directory = Path(draft["location"]["gitDir"]) / "super-git-commits"
    receipt = directory / (plan + ".json")
    assert receipt.resolve().is_relative_to(case.root.resolve())
    assert read(receipt)["commit"] == commit

    # These are independent copies of the same pre-recovery state. A matching
    # checkout and parent are insufficient when either the text or pick changed.
    after_commit = fingerprint(case.root)
    decomposed = unicodedata.normalize("NFD", message)
    assert decomposed != message
    for name, change in (("new-text", {"message": "Plan the return journey"}),
                         ("new-bytes", {"message": decomposed}),
                         ("new-version", {"workingOverrides": [FILES[0]]})):
        home = shutil.copytree(case.home, output / name)
        session = home / "session.json"
        saved = read(session)
        saved["drafts"][0].update(change)
        session.write_text(json.dumps(saved))
        launch(PROBE, case.root, case.screens, home, actions=name)
        assert read(session)["drafts"] == saved["drafts"], name
        assert case.screen(name)["message"] == saved["drafts"][0]["message"]
        assert fingerprint(case.root) == after_commit

    # Without the completed receipt even the original draft and the correct
    # new HEAD are insufficient. Retain the fixture proof for the control.
    home = shutil.copytree(case.home, output / "without-proof")
    backup = output / "held-receipt"
    receipt.rename(backup)
    try:
        isolated = fingerprint(case.root)
        launch(PROBE, case.root, case.screens, home, actions="unverified")
        assert read(home / "session.json")["drafts"] == [draft]
        assert case.screen("unverified")["message"] == draft["message"]
        assert fingerprint(case.root) == isolated
    finally:
        backup.rename(receipt)
    after_commit = fingerprint(case.root)

    # Use the shipped entry point first, then reopen with the test driver.
    # No tab arguments are supplied on either restart.
    launch(APP, case.root, case.screens, case.home)
    recovered = read(case.home / "session.json")
    assert not recovered.get("drafts") and recovered["lastCommit"]["commit"] == commit
    assert not recovered.get("commitReview")
    assert recovered["target"] == prior["target"] and recovered["space"] == prior["space"]
    launch(PROBE, case.root, case.screens, case.home, actions="reopened")
    screen = case.screen("reopened")
    assert_saved(screen)
    assert not screen["message"] and not screen["files"]
    assert screen["viewing"] == case.screen("other")["viewing"]
    assert screen["sha"] == case.screen("other")["sha"]
    assert fingerprint(case.root) == after_commit
    return commit


def ordinary_edit(output):
    case = Case(output)
    before = fingerprint(case.root)
    # Multi-selection prevents the driver's single-row arrow check from
    # saving a cursor between storage recovery and the explicit Retry click.
    actions = ("start|multi 0,1|ready|save-wait continue|blocked|type Evening walk|typed|"
               "save-exit|prompt|save-stay|stayed|type  at dusk|edited|"
               "save-wait restored|available|save-retry|saved")
    with ThreadPoolExecutor(max_workers=1) as pool:
        attempt = pool.submit(case.probe, actions)
        for name, edit, flag in (("ready", block, "continue"), ("edited", restore, "restored")):
            deadline = time.monotonic() + 18
            while not (case.screens / (name + ".json")).is_file():
                if attempt.done():
                    attempt.result()
                    raise AssertionError(f"Missed save barrier: {name}")
                assert time.monotonic() < deadline, name
                time.sleep(0.02)
            edit(case)
            (case.screens / flag).touch()
        attempt.result()
    assert not read(case.out / "last-good.json").get("drafts")
    for name in ("typed", "prompt", "stayed", "edited", "available"):
        screen = case.screen(name)
        assert_unsaved(screen)
        assert screen["saveExitPrompt"] == (name == "prompt")
        assert "commit" not in screen["saveWarning"].lower()
    assert case.screen("stayed")["message"] == "Evening walk"
    assert_saved(case.screen("saved"))
    draft, = read(case.home / "session.json")["drafts"]
    assert draft["message"] == "Evening walk at dusk"
    launch(PROBE, case.root, case.screens, case.home, actions="reopened")
    assert_saved(case.screen("reopened"))
    assert case.screen("reopened")["message"] == draft["message"]
    assert fingerprint(case.root) == before


def partial_work(output):
    case = Case(output)
    before = case.snapshot("before")
    case.intervene(TWO + "|prepare-work|prepared|" + APPROVE +
                   "|target-row 1|ready|execute-after-change|stopped|target-row 0|first-row|"
                   "target-row 1|second-row|close-work|closed", lambda: block(case))
    case.assert_refs(before, case.snapshot("after"), [0])
    case.verify_commits([0])
    commit = case.head(0)
    for name in ("stopped", "first-row", "second-row"):
        screen = case.screen(name)
        assert screen["workStates"] == ["succeeded", "pending"]
        assert screen["workCommits"] == [commit, ""]
        assert not screen["workExecute"] and not screen["workCanReview"]
        warning = screen["workSessionWarning"]
        assert all(word in warning for word in ("Commit verified", "session", "Close", "Do not retry"))
    assert case.screen("first-row")["workRow"] == 0 and case.screen("second-row")["workRow"] == 1
    assert_unsaved(case.screen("closed"))
    journal = read(case.run)
    assert [event["kind"] for event in journal["events"]][-3:] == ["executing", "committed", "sessionError"]
    prior = restore(case)
    assert len(prior["drafts"]) == 2
    pending, = [d for d in prior["drafts"] if d["message"] == MESSAGES[1]]
    case.untouched("restart|work|resume|target-row 0|complete|target-row 1|pending|close-work|back")
    assert case.screen("restart")["message"] == MESSAGES[1]
    assert case.screen("resume")["workStates"] == ["succeeded", "pending"]
    assert not case.screen("complete")["workCanReview"]
    assert case.screen("pending")["workCanReview"] and not case.screen("pending")["workExecute"]
    assert read(case.home / "session.json")["drafts"] == [pending]
    assert read(case.run) == journal
    return commit


if __name__ == "__main__":
    output = qa_output()
    output.mkdir(parents=True, exist_ok=False)
    ordinary_edit(output / "edit")
    result = {"single": single(output / "single"), "partial": partial_work(output / "work")}
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified edit retry, exit guard, exact draft recovery and partial Work stop without duplicate commits.")
