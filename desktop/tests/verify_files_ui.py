"""Drive Files via the offscreen Work menu and verify the result against Git."""

from concurrent.futures import ThreadPoolExecutor
import json
import shutil

from discovery_fixture import snapshot
from dogfood import qa_output
from files_fixture import GUIDE, LINK, NEW, OLD, TABS, create, patch_lines
from fixture import git
from verify import PROBE, launch, read
from verify_commit import init_repo
from verify_cues import rev
from verify_overview_ui import wait_for_selection


MESSAGE = "Keep my route draft"


def run(output):
    screens, state, root = output / "screens", output / "state", output / "repos"
    screens.mkdir(mode=0o700, parents=True)
    main, linked, merge, parents = create(root)
    tip = rev(linked, "HEAD")
    ref = "refs/tags/guide"
    git(main, "update-ref", ref, merge)
    # A linked checkout shares ancestry and collapses duplicate family
    # rows. An independent family at the same SHA must remain distinct.
    twin = root / "harbor"
    init_repo(twin)
    shutil.copytree(main / ".git/objects", twin / ".git/objects", dirs_exist_ok=True)
    git(twin, "update-ref", "HEAD", merge)
    git(twin, "read-tree", merge)
    git(twin, "checkout-index", "--all")
    before = snapshot(root)

    def screen(name):
        return read(screens / (name + ".json"))

    def viewer(name, sha=merge, checkout=linked):
        opened = screen(name)["fileView"]
        assert opened["readOnly"] and opened["sha"] == sha and opened["checkout"] == str(checkout), name
        return opened

    launch(PROBE, root, screens, state, tabs=(*TABS, twin.name), actions=(
        f"start|type {MESSAGE}|draft|staged|prepared|tab 1|linked|cue-pick 1|selected|files-open|root|"
        "files-pick-routes|picked|files-history|folder|files-show-routes|routes|files-show-guide.md|guide|"
        "files-history|history|files-diff-0|first|files-diff-1|second|files-up|up|"
        f"files-show-{NEW}|korean|files-history|rename|files-show-{LINK}|symlink|"
        "files-show-map.bin|binary|files-show-large.txt|large|files-close|closed|"
        "files-head|head|files-show-routes|current|files-show-guide.md|today|files-close|back"
    ))
    assert snapshot(root) == before
    assert viewer("root")["source"] == "Selected commit"
    assert set(viewer("root")["entries"]) == set(
        git(linked, "ls-tree", "-z", "--name-only", merge).decode().split("\0")[:-1])
    assert viewer("picked")["selected"] == "routes"
    assert viewer("routes")["directory"] == "routes" and viewer("routes")["entries"] == ["guide.md"]
    for name in ("folder", "history"):
        edges = viewer(name)["history"]
        assert [(item["revision"], item["parent"]) for item in edges[:2]] == [(merge, p) for p in parents]
        assert [(row["parentNumber"], row["parentCount"]) for row in edges[:2]] == [(1, 2), (2, 2)]
    assert viewer("guide")["preview"].encode() == git(linked, "show", merge + ":" + GUIDE)
    for name, parent in zip(("first", "second"), parents):
        patch = viewer(name)["preview"].splitlines()
        assert all(line in patch for line in patch_lines(linked, merge, parent))
    assert viewer("up")["directory"] == "" and viewer("up")["selected"] == "routes"
    assert viewer("korean")["preview"].encode() == git(linked, "show", merge + ":" + NEW)
    rename = viewer("rename")["history"][0]
    assert (rename["status"], rename["label"], rename["previousLabel"]) == ("R100", NEW, OLD)
    assert viewer("symlink")["preview"].encode() == git(linked, "show", merge + ":" + LINK)
    assert not viewer("binary")["preview"] and "binary" in viewer("binary")["status"].lower()
    assert not viewer("large")["preview"] and "256" in viewer("large")["status"]
    assert viewer("head", tip)["source"] == "HEAD"
    assert viewer("today", tip)["preview"].encode() == git(linked, "show", tip + ":" + GUIDE)
    assert "fileView" not in screen("closed") and "fileView" not in screen("back")

    selected = screen("selected")
    assert selected["sha"].endswith(merge) and selected["actualHead"] == tip
    saved = read(state / "session.json")
    assert saved["target"]["path"] == str(main) and saved["visits"][0]["location"]["path"] == str(linked)
    assert saved["visits"][0]["selection"] == merge
    launch(PROBE, root, screens, state, actions=(
        "restart|files-head|anchored|tab 2|switched|files-show-routes|old-tree|files-show-guide.md|"
        "old-guide|files-close|twin|pair|combined|cue-pick 0|row-one|files-open|one|files-close|return-one|"
        "cue-pick 1|row-two|files-open|two|files-close|return-two|pair|separate|tab 1|revisited"
    ))
    assert snapshot(root) == before
    # The viewer is modeless. After switching Work to a different family
    # the next file read still belongs to the original checkout and SHA.
    assert screen("switched")["actualHead"] == merge and twin.name in screen("switched")["viewing"]
    assert viewer("switched", tip)["source"] == "HEAD"
    assert viewer("old-guide", tip)["preview"].encode() == git(linked, "show", tip + ":" + GUIDE)
    # The same commit appears twice. A lookup keyed by SHA alone would
    # silently reuse the wrong checkout for at least one of these rows.
    assert [r["sha"] for r in screen("combined")["rows"][:2]] == [merge, merge]
    assert viewer("one", checkout=twin)["sha"] == viewer("two", checkout=main)["sha"]

    # Move only a disposable tag while the viewer is open. The selected
    # object remains reachable but the displayed snapshot is obsolete.
    actions = (f"before|refs|picker|ref-choose {ref}|tag|files-head|tag-head|files-close|tag-back|"
               "files-open|ready|save-wait continue|moved|files-show-routes|refused|files-close|returned")
    with ThreadPoolExecutor(max_workers=1) as pool:
        task = pool.submit(launch, PROBE, root, screens, state, actions=actions)
        wait_for_selection(screens, task)
        assert snapshot(root) == before
        git(main, "update-ref", ref, tip, merge)
        changed = snapshot(root)
        (screens / "continue").touch()
        task.result()
    assert snapshot(root) == changed
    assert viewer("tag-head", tip)["source"] == "HEAD" and screen("tag-head")["refScope"] == ref
    assert "Cannot read Files" in viewer("refused")["status"]
    assert viewer("refused")["entries"] == viewer("ready")["entries"] and not viewer("refused")["preview"]
    for name in ("root", "history", "first", "second", "rename", "today", "back", "restart"):
        for field in ("sha", "rows", "graph", "actualHead", "selectedRows", "target", "viewing", "tabs"):
            assert screen(name)[field] == selected[field], (name, field)
    for name in ("prepared", "selected", "back", "restart", "switched", "old-guide", "one", "two", "tag", "returned"):
        result = screen(name)
        assert result["target"] == selected["target"] and result["message"] == MESSAGE and result["files"] == [GUIDE]
    final = read(state / "session.json")
    assert all(saved[key] == final[key] for key in ("drafts", "target", "space"))
    report = dict(sha=merge, head=tip, parents=parents, fingerprints=len(before), staleTagBlocked=True)
    (output / "verified.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified Files menu, two real parent patches, checkout identity, draft and stale ref refusal.")


if __name__ == "__main__":
    run(qa_output())
