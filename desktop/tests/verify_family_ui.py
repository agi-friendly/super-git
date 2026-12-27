"""Exercise explicit family tracking and per-worktree isolation in AppKit."""

import json
import os
import subprocess
import time

from discovery_fixture import checkout, entry, snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from manager_fixture import build_family
from verify import PROBE, read
from verify_discovery_parity_ui import identities


MAIN = "projects/Atlas"
LOCAL = "projects/Local Review"
SIBLINGS = "Atlas Links"
EVENING = f"{SIBLINGS}/Evening Review"
DETACHED = f"{SIBLINGS}/별빛 산책"
ROUTES = [f"{SIBLINGS}/Route {n:02}" for n in range(1, 23)]
LINKED = [EVENING, DETACHED] + ROUTES
FAMILY = [MAIN, LOCAL] + LINKED
FOREIGN = f"{SIBLINGS}/Other Family"
NEW = f"{SIBLINGS}/New Ferry"
MESSAGE = "Check the late ferry timetable"


def create(root):
    root.mkdir(mode=0o700)
    (root / ".home").mkdir()
    main = root / MAIN
    build_family(main, root / EVENING, "review/evening", "evening")
    git(main, "worktree", "lock", str(root / EVENING))
    git(main, "worktree", "add", "-q", "--detach", str(root / DETACHED))
    git(main, "worktree", "add", "-q", "-b", "review/local", str(root / LOCAL))
    for index, name in enumerate(ROUTES, 1):
        git(main, "worktree", "add", "-q", "-b", f"route/{index:02}", str(root / name))
    # A shared parent and a matching checkout name are not family identity.
    build_family(root / "other/Atlas", root / FOREIGN, "review/evening", "island")
    (main / "draft.txt").write_text("Staged notes\n")
    git(main, "add", "--", "draft.txt")
    (main / "draft.txt").write_text("Later notes\n")
    return entry(main), entry(root / EVENING)


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root, screens = output / "repos", output / "screens"
    screens.mkdir()
    main, evening = create(root)
    home = str(root / ".home")
    env = {
        "HOME": home, "XDG_CONFIG_HOME": home, "PATH": os.environ["PATH"],
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "",
        "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "TMPDIR": str(output),
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "FIXTURE": str(root), "EVIDENCE": str(screens),
    }
    counts = []

    def path(name):
        return str(root / name)

    def paths(names):
        return set(map(path, names))

    def screen(name):
        return read(screens / (name + ".json"))

    def saved(profile="tracked"):
        return read(output / profile / "session.json")

    def launch(actions, profile="tracked", binary=PROBE):
        # Worktree creation and disconnection below belong to separate
        # fixture transitions. Measure every app invocation independently.
        before = snapshot(root)
        settings = dict(env, SUPER_GIT_DESKTOP_HOME=str(output / profile),
                        STARTED=str(time.time()), ACTIONS=actions)
        try:
            return subprocess.check_output([binary, "--check", "--workspace"], cwd=home,
                                           env=settings, text=True, timeout=120)
        finally:
            assert snapshot(root) == before, actions
            counts.append(len(before))

    def catalog(name, expected, tracking):
        row = screen(name)
        assert len(row["mgrRegistered"]) == len(expected), name
        assert set(row["mgrRegistered"]) == paths(expected), name
        assert row["trackedFamilies"] == tracking, name
        assert path(FOREIGN) not in row["mgrRegistered"]

    def unchanged(session):
        current = saved()
        for key in ("target", "drafts", "space"):
            assert current[key] == session[key], key
        for key in ("spaces", "viewing", "active"):
            assert current["manager"][key] == session["manager"][key], key

    def sibling_scan(name, approved):
        row = screen(name)
        assert row["scanMarkers"] == len(LINKED) + 1 and not row["scanChecked"]
        assert not row["scanNew"]
        found = {item["path"]: item["status"] for item in row["scanRows"]}
        assert found[path(FOREIGN)] == "Skipped"
        for sibling in LINKED:
            assert found[path(sibling)] == ("Registered" if approved else "Skipped"), sibling

    # A direct family snapshot is independent of consent to future additions.
    launch(f"blank|manager|direct|m-preview-add {EVENING}|ask|m-keep|declined|"
           f"m-preview-add {EVENING}|repeat|m-accept-add|direct-family|m-find review/evening|"
           f"linked-row|m-track {EVENING}|linked-intent|f-preview|linked-preview|f-cancel|"
           "linked-declined|m-work|direct-work", "direct")
    for name in ("ask", "declined", "repeat"):
        catalog(name, [], 0)
    assert screen("ask")["mgrPrompt"] and screen("ask")["mgrAllowed"]
    assert screen("linked-preview")["familyReady"]
    assert {row["path"] for row in screen("linked-preview")["familyRows"]} == paths(FAMILY)
    catalog("direct-family", FAMILY, 0)
    catalog("linked-declined", FAMILY, 0)
    direct = identities(saved("direct"))
    assert direct[path(MAIN)]["gitDir"] == main["git_dir"]
    assert direct[path(EVENING)]["gitDir"] == evening["git_dir"]

    launch(f"empty|manager|first|m-add projects|offered|m-scan|discovered|m-scan-pick {MAIN}|"
           f"one|m-register|individual|m-open {MAIN}|first-log|type {MESSAGE}|typed|pick 0|draft|"
           "cue-pick 2|cursor|manager|first-space|m-as|creating|m-name Shore|named|m-apply|shore")
    catalog("individual", [MAIN], 0)
    baseline = saved()
    cursor = main["commits"][2]["sha"]
    assert screen("shore")["sha"].endswith(cursor)
    assert baseline["space"] == [path(MAIN)] and baseline["target"]["path"] == path(MAIN)
    assert baseline["manager"]["spaces"][0]["paths"] == [path(MAIN)]

    launch(f"start|manager|single|m-add {SIBLINGS}|root|m-scan|untrusted|m-scan-back|back|"
           f"m-track {MAIN}|intent|f-preview|outside|f-root {SIBLINGS}|scope|f-preview|preview|"
           "f-cancel|cancelled|m-work|same")
    sibling_scan("untrusted", False)
    assert screen("intent")["familyScopes"] == [path("projects")]
    for name in ("intent", "outside", "scope"):
        assert not screen(name)["familyReady"] and not screen(name)["familyRows"]
    assert "outside" in screen("outside")["familyStatus"].lower()
    preview = screen("preview")
    assert preview["familyOpen"] and preview["familyReady"]
    assert set(preview["familyScopes"]) == paths(["projects", SIBLINGS])
    rows = {item["path"]: item for item in preview["familyRows"]}
    assert set(rows) == paths(FAMILY) and all(item["available"] for item in rows.values())
    assert rows[path(EVENING)]["locked"] and rows[path(DETACHED)]["detached"]
    for name in ("single", "preview", "cancelled"):
        catalog(name, [MAIN], 0)
    unchanged(baseline)

    launch(f"resumed|manager|before|m-track {MAIN}|review|f-root {SIBLINGS}|roots|f-preview|"
           f"confirm|f-approve|approved|m-refresh|checked|m-add {SIBLINGS}|links|m-scan|trusted|"
           "m-scan-back|catalog|m-work|returned")
    sibling_scan("trusted", True)
    for name in ("approved", "checked", "catalog"):
        catalog(name, FAMILY, 1)
    assert path(EVENING) in screen("checked")["mgrLocked"]
    assert path(DETACHED) in screen("checked")["mgrDetached"]
    assert identities(saved()) == direct
    unchanged(baseline)
    assert screen("returned")["sha"].endswith(cursor) and screen("returned")["message"] == MESSAGE

    # Review straight from discovery before any checkout is registered.
    launch(f"new|manager|onboard|m-add projects|parent|m-scan|results|m-scan-track {MAIN}|"
           f"initial|f-root {SIBLINGS}|include|f-preview|all|f-approve|enrolled|m-work|no-tab", "from-scan")
    catalog("initial", [], 0)
    catalog("enrolled", FAMILY, 1)
    assert identities(saved("from-scan")) == direct
    assert not screen("no-tab")["mgrTabs"] and not screen("no-tab")["mgrTarget"]

    launch(f"tracked|manager|active|m-track {MAIN}|tracking|f-pause|paused|m-work|paused-work", "from-scan")
    catalog("paused", FAMILY, 0)
    assert screen("paused")["pausedFamilies"] == 1

    # Keep a linked checkout in an open tab and a saved space, with the
    # draft and its reading position still on the main checkout.
    launch(f"again|manager|spaces|m-plus|new-space|m-name Watch|watch|m-check {MAIN}|first-member|"
           f"m-find review/local|match|m-check {LOCAL}|both|m-create-only|created|manager|visit|"
           f"m-find review/local|matched|m-open {LOCAL}|linked|tab 0|home|manager|remove|"
           f"m-find Route 07|found|m-select {ROUTES[6]}|highlighted|m-forget|prompt|"
           "m-confirm|forgotten|m-refresh|still-forgotten|m-work|ready")
    retained = [name for name in FAMILY if name != ROUTES[6]]
    for name in ("forgotten", "still-forgotten"):
        catalog(name, retained, 1)
    checkpoint = saved()
    assert checkpoint["space"] == [path(MAIN), path(LOCAL)]
    assert checkpoint["manager"]["spaces"][1]["paths"] == checkpoint["space"]
    assert checkpoint["target"] == baseline["target"] and checkpoint["drafts"] == baseline["drafts"]

    git(root / MAIN, "worktree", "add", "-q", "-b", "review/new", path(NEW))
    launch("static|manager|still-static|m-refresh|no-opt-in|m-work|static-work", "direct")
    catalog("no-opt-in", FAMILY, 0)
    launch(f"paused-start|manager|frozen|m-refresh|held|m-track {MAIN}|resume|f-preview|"
           "resume-preview|f-approve|restarted|m-work|restarted-work", "from-scan")
    catalog("held", FAMILY, 0)
    assert screen("held")["pausedFamilies"] == 1 and screen("resume-preview")["familyReady"]
    catalog("restarted", FAMILY + [NEW], 1)
    launch("before-new|manager|arrived|m-refresh|refreshed|m-work|unchanged")
    retained.append(NEW)
    for name in ("arrived", "refreshed"):
        catalog(name, retained, 1)
    assert screen("refreshed")["mgrFamilyStates"][path(NEW)] == "ready"
    unchanged(checkpoint)
    assert cursor in launch("", binary=CHECKOUT / "desktop/trial.command")

    # Changing a shared setting to one needing individual review invalidates
    # the whole grant. The original settings can be restored without repair.
    config = root / MAIN / ".git/config"
    original_config = config.read_bytes()
    with config.open("a") as stream:
        stream.write("[demo]\n color = blue\n")
    launch("restricted|manager|review-required|m-work|still-blocked")
    assert set(screen("review-required")["mgrMissing"]) == paths(retained)
    assert not screen("still-blocked")["rows"] and not screen("still-blocked")["editable"]
    unchanged(checkpoint)
    config.write_bytes(original_config)
    launch("reconnected|manager|verified-again|m-work|continued")
    catalog("verified-again", retained, 1)
    assert not screen("verified-again")["mgrMissing"]
    assert screen("continued")["sha"].endswith(cursor)
    unchanged(checkpoint)

    # Remove a referenced member, recreate another at the same path and
    # branch, and strand one directory while retaining its Git admin record.
    replaced, stranded = ROUTES[:2]
    # Reuse the second profile to pin exactly this worktree with no
    # tabs open. A shared common directory alone cannot validate its draft.
    launch(f"ready-to-pin|manager|current|m-find Route 01|first-route|m-open {replaced}|"
           "pinned|type Review the first route|linked-draft|close-tab|without-tabs", "from-scan")
    pinned = saved("from-scan")
    assert not pinned["space"] and pinned["target"]["path"] == path(replaced)
    assert screen("without-tabs")["editable"] and screen("without-tabs")["message"] == "Review the first route"
    original = entry(root / replaced)
    git(root / MAIN, "worktree", "remove", path(LOCAL))
    git(root / MAIN, "worktree", "remove", path(replaced))
    git(root / MAIN, "worktree", "add", "-q", path(replaced), original["branch"])
    replacement = entry(root / replaced)
    assert replacement["head"] == original["head"] and replacement["git_dir"] == original["git_dir"]
    launch("stale-pin|manager|changed-pin|m-work|blocked-pin", "from-scan")
    for name in ("stale-pin", "blocked-pin"):
        row = screen(name)
        assert not row["mgrTabs"] and not row["editable"] and not row["commitEnabled"]
        assert not row["stageEnabled"] and row["mgrTarget"] == path(replaced)
    assert screen("changed-pin")["mgrFamilyStates"][path(replaced)] == "changed"
    restored = saved("from-scan")
    assert restored["target"] == pinned["target"] and restored["drafts"] == pinned["drafts"]
    (root / stranded).rename(root / "disconnected")
    launch("before-disconnect|manager|loss|m-refresh|checked-loss|m-work|after-loss")
    for name in ("loss", "checked-loss"):
        catalog(name, retained, 1)
        states = screen(name)["mgrFamilyStates"]
        assert states[path(LOCAL)] == "missing" and states[path(stranded)] == "prunable"
        assert states[path(replaced)] == "changed"
        assert paths([LOCAL, stranded, replaced]) <= set(screen(name)["mgrMissing"])
    unchanged(checkpoint)

    # A new clone at the main path can never claim the old pinned draft.
    (root / MAIN).rename(root / "previous-main")
    checkout(root / MAIN)
    launch("changed|manager|unverified|m-refresh|rechecked|m-work|unavailable")
    catalog("rechecked", retained, 1)
    row = screen("rechecked")
    assert set(row["mgrMissing"]) == paths(retained)
    assert set(row["mgrFamilyStates"].values()) == {"unverified"}
    assert not screen("unavailable")["rows"] and not screen("unavailable")["editable"]
    assert not screen("unavailable")["stageEnabled"] and not screen("unavailable")["commitEnabled"]
    unchanged(checkpoint)
    result = dict(initial_family=len(FAMILY), sibling_matches=len(LINKED), unrelated_skipped=1,
                  direct_consent=True, linked_preview=True, explicit_approval=True,
                  pause_resumed=True, settings_rechecked=True,
                  forgotten=1, auto_added=1, locked=1, detached=1,
                  missing=1, prunable=1, changed=1, replaced_anchor=True, protected_draft=True, stale_pin_blocked=True,
                  launches=len(counts), fingerprints=counts, unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified family consent, sibling scope, new and missing worktrees, replacement, "
          "Forget, saved layouts and pinned draft.")


if __name__ == "__main__":
    run(qa_output())
