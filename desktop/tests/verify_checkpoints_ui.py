"""Verify explicit review checkpoints and navigation in the offscreen app."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys

from checkpoint_fixture import REMOTE, TABS, advance, advance_many, create
from fixture import git
from verify import PROBE, launch, read
from verify_fetch_ui import MESSAGE
from verify_locate import snapshot
from verify_overview_ui import wait_for_selection
from verify_refs import catalog, rev, walk
from verify_refs_ui import probe


STORE = "state/review-checkpoints.json"


def prepare(output):
    output.mkdir(parents=True, exist_ok=False)
    (output / "screens").mkdir()
    create(output / "repos")


def marked(screen, field="newRows"):
    return [screen["rows"][index]["sha"] for index in screen[field]]


def check_drift(output):
    prepare(output)
    root, screens, store = output / "repos", output / "screens", output / STORE
    atlas = root / "atlas"
    old = rev(atlas, REMOTE)
    probe(output, "start|ref-all|all|checkpoint|first|check-ack|accepted|check-save|saved")
    original = store.read_bytes()

    # A full checkpoint covers ancestors beyond the loaded page. Move the
    # synthetic branch again only after the app has shown its approval sheet.
    additions = advance_many(root)
    probe(output, "many|cue-pick 0|top")
    many = read(screens / "many.json")
    assert many["sha"].endswith(old) and many["selected"] >= 100
    before = snapshot(root)
    actions = ("reopen-first|cue-pick 99|boundary|new-next|next-page|new-prev|previous-page|more|paged|checkpoint|approve|check-ack|ready|"
               "check-save-drift|refused|check-cancel|cancelled")
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, PROBE, root, screens, output / "state", actions=actions, tabs=TABS)
        wait_for_selection(screens, pending)
        assert snapshot(root) == before
        advance(root)
        moved = snapshot(root)
        (screens / "continue").touch()
        pending.result()
    assert snapshot(root) == moved and store.read_bytes() == original
    many, paged = read(screens / "many.json"), read(screens / "paged.json")
    assert many["newCount"] == paged["newCount"] == len(additions)
    assert marked(paged) == additions
    assert len(read(screens / "reopen-first.json")["rows"]) == 100
    assert read(screens / "next-page.json")["selected"] == 100
    assert read(screens / "previous-page.json")["selected"] == 99
    assert read(screens / "next-page.json")["sha"].endswith(paged["rows"][100]["sha"])
    assert read(screens / "previous-page.json")["sha"].endswith(paged["rows"][99]["sha"])
    ready, refused = read(screens / "ready.json"), read(screens / "refused.json")
    assert ready["canSaveCheck"] and refused["checkSheet"] and not refused["canSaveCheck"]
    assert refused["checkWarning"] and refused["checkWarning"] != ready["checkWarning"]

    # A rewrite that loses the saved merge cannot truthfully report zero new
    # commits. Cancelling replacement must retain the original evidence.
    git(atlas, "update-ref", "--no-deref", REMOTE, old + "^1", rev(atlas, REMOTE))
    probe(output, "unverified|checkpoint|replacement|check-cancel|retained")
    unverified = read(screens / "unverified.json")
    assert unverified["checkState"] == "unverified" and not unverified["newRows"]
    assert read(screens / "replacement.json")["checkWarning"] and store.read_bytes() == original


def run(output):
    prepare(output)
    root, store = output / "repos", output / STORE
    atlas = root / "atlas"
    old = rev(atlas, REMOTE)
    roots = {ref["tip"] for ref in catalog(atlas).values() if ref["tip"]}

    def screen(name):
        return read(output / "screens" / (name + ".json"))

    probe(output, "head|type " + MESSAGE + "|typed|pick 0|draft|ref-all|all|checkpoint|review|"
          "check-ack|approved|check-cancel|cancelled")
    assert screen("head")["actualBranch"] == "develop" and screen("head")["refScope"] == "head"
    assert screen("all")["checkState"] == screen("cancelled")["checkState"] == "unset"
    assert screen("review")["checkSheet"] and not screen("review")["canSaveCheck"]
    assert screen("approved")["canSaveCheck"] and not screen("approved")["canForgetCheck"]
    assert not store.exists()
    probe(output, "again|checkpoint|initial|check-ack|confirm|check-save|saved")
    assert screen("saved")["checkState"] == "current" and not screen("saved")["checkExample"]
    assert not store.stat().st_mode & 0o077
    saved, = read(store)["entries"]
    assert saved["identity"]["scope"] == {"kind": "all"}
    assert {r["tip"] for r in saved["checkpoint"]["roots"]} == roots
    original = store.read_bytes()
    probe(output, "current")
    assert screen("current")["newCount"] == 0 and store.read_bytes() == original

    added = advance(root)
    refs = catalog(atlas)
    history = walk(atlas, [rev(atlas, "HEAD")] + [ref["tip"] for ref in refs.values()])
    assert len(added) == 4 and added == git(atlas, "rev-list", "--topo-order", old + ".." + REMOTE).decode().splitlines()
    probe(output, "new|cues|edit|cue-enable|enabled|cue-paths shared|settings|cue-apply|marked")
    view = screen("new")
    assert view["refScope"] == "all" and view["checkState"] == "new" and view["newCount"] == 4
    assert view["rows"] == history[:len(view["rows"])] and marked(view) == added
    assert old in marked(view, "priorRows") and set(marked(view, "priorRows")) <= roots
    assert screen("marked")["rows"] == view["rows"] and marked(screen("marked")) == added

    # Only two new commits touch the shared directory. The cue switch changes
    # the next/previous destinations, never the displayed history or count.
    first = view["newRows"][0]
    probe(output, f"resume|cue-pick {first}|merge|new-cues|cued|new-next|shared|new-next|wrap|"
          "new-prev|previous|cue-enter|patch|close-detail|back|new-cues|normal|"
          "find Compatibility|same-title|clear|cleared|find MAP-214 Check|same-ticket|clear|returned")
    assert screen("cued")["checkCued"] and not screen("normal")["checkCued"]
    for name, sha in (("shared", added[1]), ("wrap", added[0]), ("previous", added[1])):
        item = screen(name)
        assert item["rows"] == view["rows"] and marked(item) == added and item["newCount"] == 4
        assert item["sha"].endswith(sha)
    patch = screen("patch")
    assert patch["commitID"] == added[1] and patch["selectedPath"].startswith("shared/")
    assert patch["patch"].encode() == git(atlas, "diff", "--full-index", added[3], added[1])
    assert len(screen("same-title")["rows"]) == 2 and marked(screen("same-title")) == [added[3]]
    assert marked(screen("same-ticket")) == added[1:3]
    # Existing search reads additional pages. Clearing it keeps that
    # expanded history, including exactly the original first page.
    assert screen("returned")["rows"] == history
    assert marked(screen("returned")) == added and store.read_bytes() == original

    probe(output, "sticky|ref-quick|remote|ref-head|checkout|tab 1|other|pair|combined|pair|solo|"
          "ref-all|other-all|tab 2|linked|ref-all|linked-all|tab 3|empty|tab 0|home|ref-all|restored")
    for name in ("remote", "checkout", "other-all", "linked-all"):
        assert screen(name)["checkState"] == "unset" and not screen(name)["newRows"], name
    assert screen("combined")["checkState"] == "combined" and not screen("combined")["checkButtons"]
    assert screen("empty")["checkState"] == "empty"
    assert marked(screen("sticky")) == marked(screen("restored")) == added
    assert store.read_bytes() == original
    for name in ("new", "shared", "returned", "sticky", "remote", "checkout", "other-all", "linked-all", "restored"):
        item = screen(name)
        assert item["target"] == screen("draft")["target"] and item["files"] == ["draft.txt"]
        assert item["message"] == MESSAGE

    probe(output, "before-update|checkpoint|update|check-ack|updating|check-save|updated")
    assert screen("updated")["checkState"] == "current" and screen("updated")["newCount"] == 0
    assert not screen("updated")["newRows"] and store.read_bytes() != original
    probe(output, "reopen|checkpoint|forget|check-ack|forget-approved|check-forget|forgotten")
    assert not screen("forget")["canForgetCheck"] and screen("forget-approved")["canForgetCheck"]
    assert screen("forgotten")["checkState"] == "unset" and not read(store)["entries"]
    probe(output, "final")
    assert screen("final")["checkState"] == "unset"
    check_drift(output / "drift")
    report = {"new": len(added), "newWithPathCue": 2, "paged": 105, "snapshotsMatch": True}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified explicit checkpoints, new and cued navigation, exact patches, scope isolation, "
          "paging, approval drift and unavailable history.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_checkpoints_ui.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
