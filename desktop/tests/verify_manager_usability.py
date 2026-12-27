"""Exercise catalog, space and tab boundaries in an isolated native Manager."""

import json
import os
import subprocess
import time

from dogfood import qa_output
from manager_fixture import TABS, create
from verify import PROBE, read
from verify_locate import snapshot


MESSAGE = "Review the coastal route before lunch"


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    before = snapshot(root)
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
        "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "FIXTURE": str(root),
        "EVIDENCE": str(screens),
    }

    def launch(actions):
        settings = dict(env, STARTED=str(time.time()), ACTIONS=actions)
        subprocess.run([PROBE, "--check", "--workspace"], env=settings, cwd=home,
                       check=True, timeout=90)
        assert snapshot(root) == before, actions
        return read(state / "session.json")

    def screen(name):
        return read(screens / (name + ".json"))

    def paths(*indices):
        return [expected[TABS[i]]["path"] for i in indices]

    def registered(name, indices):
        actual = screen(name)["mgrRegistered"]
        assert sorted(actual) == sorted(paths(*indices)), (name, actual)

    # Register two identically named families before choosing a target. Sorting
    # by path is a view choice and must not overwrite a manual drag.
    launch("empty|manager|blank|m-add north/atlas;south/atlas;별빛 정원|added|m-dismiss|all|"
           "m-sort-manual|manual|m-drag-family 1,0|moved|m-sort-path|sorted|"
           "m-sort-manual|restored-order|m-find /repos/|families|m-work|back")
    registered("all", range(6))
    assert screen("families")["mgrVisible"] == paths(2, 3, 0, 1, 4, 5)
    for name, mode, order in (("manual", "Manual", (0, 2, 4)),
                              ("moved", "Manual", (2, 0, 4)),
                              ("sorted", "Path", (0, 2, 4)),
                              ("restored-order", "Manual", (2, 0, 4))):
        row = screen(name)
        assert row["mgrSort"] == mode and row["mgrVisible"] == paths(*order), name
        assert not row["mgrTabs"] and not row["mgrNames"], name

    # The pin and its edited draft stay outside both spaces. One checkout
    # belongs to both spaces and the favorite belongs only to the first.
    saved = launch("start|manager|order-restart|m-star 별빛 정원|favorite|m-open north/atlas|opened|"
                   f"type {MESSAGE}|typed|pick 0|draft|manager|new-coast|m-plus|create-coast|"
                   "m-name Coast|named-coast|m-check south/atlas|coast-first|m-check 별빛 정원|"
                   "coast-members|m-apply|coast|manager|new-night|m-plus|create-night|"
                   "m-name Night|named-night|m-find 야간|linked|m-check 야간 검토|night-first|"
                   "m-clear|parents|m-check south/atlas|night-members|m-apply|night")
    assert screen("order-restart")["mgrVisible"] == paths(2, 0, 4)
    assert screen("draft")["message"] == MESSAGE and screen("draft")["files"] == ["draft.txt"]
    coast, night = paths(2, 4), paths(5, 2)
    original = saved["manager"]["spaces"]
    assert [space["paths"] for space in original] == [coast, night]
    assert original[0]["id"] != original[1]["id"] and saved["manager"]["active"] == original[1]["id"]
    assert saved["target"]["path"] == paths(0)[0] and saved["drafts"]
    assert saved["manager"]["viewing"] == paths(2)[0]
    assert screen("night")["sha"].endswith(expected[TABS[2]]["head"])

    def preserved(session):
        assert session["target"] == saved["target"]
        assert session["drafts"] == saved["drafts"]
        assert session["manager"]["favorites"] == paths(4)
        assert session["space"] == night
        assert session["manager"]["viewing"] == saved["manager"]["viewing"]
        assert session["manager"].get("active") == next(
            (space["id"] for space in session["manager"]["spaces"] if space["name"] == "Night"), None)

    def work(name):
        row = screen(name)
        assert row["mgrTabs"] == night and row["mgrTarget"] == paths(0)[0], name
        assert row["message"] == MESSAGE and row["files"] == ["draft.txt"], name
        assert row["mgrFavorites"] == paths(4), name
        assert row["sha"] == screen("night")["sha"] and row["mgrTab"] == 1, name

    # Highlighted rows are independent from membership checkboxes. Do not
    # partially forget the free child in a batch with protected worktrees.
    blocked = launch("before-block|manager|protect|m-find /repos/|unfolded|"
                     "m-select north/atlas;north/Atlas Review;south/atlas;별빛 정원|mixed|"
                     "m-forget|blocked|m-keep|kept|m-work|after-block")
    assert screen("mixed")["mgrSelected"] == night
    assert not screen("blocked")["mgrAllowed"]
    reasons = screen("blocked")["mgrPrompt"].lower()
    for reason in ("work target", "draft", "open tabs", "favorite", "coast", "night"):
        assert reason in reasons, (reason, reasons)
    registered("kept", range(6))
    preserved(blocked)
    assert blocked["manager"]["spaces"] == original
    work("after-block")

    # Forget an unreferenced linked checkout while keeping its registered
    # parent. Rechecking that family on restart must not resurrect the child.
    for label, indices, remaining in (("one", (1,), (0, 2, 3, 4, 5)),
                                      ("two", (1, 3), (0, 2, 4, 5))):
        targets = ";".join(TABS[i] for i in indices)
        after = launch(f"{label}-before|manager|{label}-manager|m-find Atlas Review|{label}-filter|"
                       f"m-select {targets}|{label}-selected|m-forget|{label}-cancel-prompt|"
                       f"m-keep|{label}-cancelled|m-select {targets}|{label}-again|"
                       f"m-forget|{label}-confirm-prompt|m-confirm|{label}-forgotten|m-work|{label}-work")
        for suffix in ("cancel-prompt", "confirm-prompt"):
            prompt = screen(f"{label}-{suffix}")
            assert prompt["mgrAllowed"] and prompt["mgrPrompt"], label
        registered(f"{label}-cancelled", range(6))
        registered(f"{label}-forgotten", remaining)
        assert sorted(entry["path"] for entry in after["manager"]["forgotten"]) == sorted(paths(*indices))
        preserved(after)
        work(f"{label}-work")
        assert after["manager"]["spaces"] == original
        restored = launch(f"{label}-restart|manager|{label}-refresh|m-add {targets}|"
                          f"{label}-registered|m-work|{label}-restored")
        registered(f"{label}-restart", remaining)
        registered(f"{label}-refresh", remaining)
        registered(f"{label}-registered", range(6))
        assert screen(f"{label}-registered")["mgrAccepted"] == paths(*indices)
        assert not restored["manager"].get("forgotten")
        preserved(restored)
        work(f"{label}-restored")
        assert restored["manager"]["spaces"] == original

    # Dragging a space saves its order. Dragging its members and renaming
    # the inactive space must wait for Apply and keep the live tabs intact.
    changed = launch("before-edit|manager|edit|m-space 1|selected-night|m-drag-space 1,0|ordered|"
                     "m-space 1|edit-coast|m-drag-member 0,1|pending-order|m-find feature/coast|"
                     "add-child|m-check north/Atlas Review|pending-list|m-rename Coastal Trails|"
                     "pending-name|m-apply|edited")
    assert screen("ordered")["mgrNames"] == ["Night", "Coast"]
    assert screen("pending-order")["mgrSelected"] == paths(4, 2)
    assert screen("pending-name")["mgrSelected"] == paths(4, 2, 1)
    assert screen("pending-name")["mgrGroups"] == [night, coast]
    assert screen("pending-name")["mgrNames"] == ["Night", "Coast"]
    assert screen("edited")["mgrNames"] == ["Night", "Coastal Trails"]
    assert screen("edited")["mgrGroups"] == [night, paths(4, 2, 1)]
    spaces = changed["manager"]["spaces"]
    assert spaces[0] == original[1] and spaces[1]["id"] == original[0]["id"]
    assert changed["manager"]["active"] == spaces[0]["id"]
    preserved(changed)
    work("edited")

    # Editing a different saved grouping must not discard the active filter
    # or selection, even though the current log has a single saved cursor.
    rename = launch("before-search|find Atlas Demo|filter|multi 0,2|picked|manager|manage|"
                    "m-space 1|choose|m-rename Side Trip|new-name|m-apply|same-log|"
                    "manager|restore-manager|m-space 1|again|m-rename Coastal Trails|old-name|m-apply|same-again")
    assert screen("picked")["selectedRows"] == [0, 2]
    for label in ("same-log", "same-again"):
        for key in ("query", "selectedRows", "rows", "mgrTarget", "message", "files"):
            assert screen(label)[key] == screen("picked")[key], (label, key)
    assert rename["manager"]["spaces"] == spaces

    # Deleting the active space removes only its saved grouping, even when
    # the remaining space shares a member and the editor is pinned elsewhere.
    cancelled = launch("edit-restart|manager|delete|m-space 0|chosen|m-delete|delete-prompt|"
                       "m-keep|delete-cancelled|m-work|kept-work")
    assert screen("edit-restart")["mgrNames"] == ["Night", "Coastal Trails"]
    assert screen("delete-prompt")["mgrAllowed"] and "Night" in screen("delete-prompt")["mgrPrompt"]
    assert screen("delete-cancelled")["mgrActive"] == "Night"
    assert cancelled["manager"]["spaces"] == spaces
    preserved(cancelled)
    work("kept-work")
    deleted = launch("kept-restart|manager|delete-again|m-space 0|active-space|m-delete|"
                     "approved-prompt|m-confirm|deleted|m-work|unlinked")
    assert screen("deleted")["mgrVisible"] and not screen("deleted")["mgrEditor"]
    restart = launch("restart|manager|final-catalog|m-work|final")
    for session in (deleted, restart):
        preserved(session)
        assert not session["manager"].get("active")
        assert session["manager"]["spaces"] == spaces[1:]
    for name in ("deleted", "unlinked", "restart", "final-catalog", "final"):
        row = screen(name)
        assert not row["mgrActive"] and row["mgrNames"] == ["Coastal Trails"], name
        assert row["mgrGroups"] == [paths(4, 2, 1)], name
        registered(name, range(6))
    work("unlinked")
    work("final")
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    proof = dict(unchanged=True, entries=len(before), checkouts=len(expected),
                 blockedMixed=True, forgotten=[1, 2], preservedTabs=len(night),
                 remainingSpaces=len(restart["manager"]["spaces"]), draftPreserved=True)
    (output / "verified.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("Verified manual and path ordering, protected and forgotten checkouts, "
          "shared spaces, edits and deletion.")


if __name__ == "__main__":
    run(qa_output())
