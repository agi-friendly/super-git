"""Exercise local reference browsing through the offscreen desktop controls."""

from concurrent.futures import ThreadPoolExecutor
import json
import time
from pathlib import Path
import re
import sys

from fixture import git
from ref_fixture import REMOTE, TABS, create
from verify import PROBE, launch, read
from verify_fetch_ui import MESSAGE
from verify_locate import snapshot
from verify_refs import ASSET, RELEASE, TAG, catalog, rev, walk


LOCAL = "refs/heads/main"
SHADOW = "refs/heads/origin/main"


def probe(output, actions):
    root = output / "repos"
    before = snapshot(root)
    launch(PROBE, root, output / "screens", output / "state", actions=actions, tabs=TABS)
    assert snapshot(root) == before, "Browsing refs changed a checkout or Git metadata"


def check_graph(first, complete, expected, tips):
    assert len(expected) > 100 and first["rows"] == expected[:100]
    assert complete["rows"] == expected
    assert len(complete["graph"]) == len(expected)
    assert first["graph"] == complete["graph"][:100]
    assert first["refSnapshot"] == complete["refSnapshot"]
    assert re.fullmatch("[0-9a-f]{64}", complete["refSnapshot"])

    # A different branch can start a fresh lane while older lanes still
    # await their parents. Every continuing lane must keep the same SHA.
    lanes = {}
    for row, graph in zip(expected, complete["graph"]):
        node = graph["node"]
        if row["sha"] in lanes.values():
            assert lanes.pop(node) == row["sha"]
        else:
            assert row["sha"] in tips and node not in lanes
        edges = dict(graph["links"])
        assert edges.keys() == lanes.keys() and len(set(edges.values())) == len(lanes)
        lanes = {edges[index]: sha for index, sha in lanes.items()}
        assert len(graph["parents"]) == len(row["parents"])
        for index, parent in zip(graph["parents"], row["parents"]):
            assert lanes.setdefault(index, parent) == parent
    assert not lanes


def check_drift(output):
    # Only this separate synthetic family moves between launches. A saved
    # selection may move to a new row, but never to a different commit.
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    create(root)
    atlas = root / "atlas"
    tip = rev(atlas, REMOTE)
    first, second = git(atlas, "show", "-s", "--format=%P", tip).decode().split()
    probe(output, "start|cue-pick 2|head|ref-quick|remote|cue-pick 1|chosen")
    assert read(screens / "chosen.json")["sha"].endswith(second)
    git(atlas, "update-ref", REMOTE, second, tip)
    probe(output, "moved")
    moved = read(screens / "moved.json")
    assert moved["refScope"] == REMOTE and moved["selected"] == 0 and moved["sha"].endswith(second)
    assert moved["refSnapshot"] != read(screens / "chosen.json")["refSnapshot"]
    git(atlas, "update-ref", REMOTE, first, second)
    probe(output, "outside")
    outside = read(screens / "outside.json")
    assert outside["refScope"] == REMOTE and outside["rows"][0]["sha"] == first
    assert outside["selected"] == -1 and not outside["sha"]
    assert outside["refError"] or outside["status"]
    git(atlas, "update-ref", "-d", REMOTE, first)
    probe(output, "missing|ref-head|recovered")
    missing = read(screens / "missing.json")
    assert missing["refScope"] == REMOTE and missing["refError"] and not missing["rows"]
    assert missing["selected"] == -1 and not missing["sha"]
    recovered = read(screens / "recovered.json")
    assert recovered["refScope"] == "head" and recovered["selected"] == 2
    assert recovered["sha"] == read(screens / "head.json")["sha"]


def check_links_and_paging(output):
    root, screens = output / "repos", output / "screens"
    screens.mkdir(parents=True)
    create(root)
    atlas = root / "atlas"
    remote = rev(atlas, REMOTE)
    other = rev(root / "comet", "HEAD")

    def screen(name):
        return read(screens / (name + ".json"))

    # Select a commit absent from the checkout. Verify both directions
    # through the real Linked Work controls and an independent app launch.
    probe(output, "start|cue-pick 2|head|ref-quick|tracking|mark|marked|tab 1|comet|"
          "mark|name|name Winter routes|created|jump|remote|back|partner")
    assert screen("remote")["refScope"] == REMOTE and screen("remote")["sha"].endswith(remote)
    assert screen("partner")["refScope"] == "head" and screen("partner")["sha"].endswith(other)
    endpoints = read(output / "state/linked-work.json")["groups"][0]["commits"]
    assert endpoints[0]["scope"] == {"kind": "ref", "name": REMOTE} and "scope" not in endpoints[1]
    probe(output, "reopened|jump|again|ref-head|restored|refs|choices|ref-pick " + ASSET +
          "|unsupported|ref-cancel|closed|ref-all|all|cue-pick 1|first-page")
    assert screen("again")["sha"].endswith(remote)
    assert screen("head")["sha"] == screen("restored")["sha"]
    assert not screen("unsupported")["refCanOpen"]

    # Move a tag between two page requests, leaving real branches alone.
    # Never append rows from the new snapshot to the old graph.
    before = snapshot(root)
    with ThreadPoolExecutor(max_workers=1) as pool:
        task = pool.submit(launch, PROBE, root, screens, output / "state",
                           actions="ready|ref-drift-more|refused|ref-reload|fresh", tabs=TABS)
        deadline = time.monotonic() + 15
        while not (screens / "ready.json").exists():
            if task.done():
                task.result()
                raise AssertionError("No first page")
            if time.monotonic() >= deadline:
                raise TimeoutError("No first page before ref change")
            time.sleep(0.02)
        assert before == snapshot(root)
        git(atlas, "update-ref", "refs/tags/v1.0", remote)
        changed = snapshot(root)
        (screens / "continue").touch()
        task.result()
    assert changed == snapshot(root)
    assert screen("refused")["rows"] == screen("ready")["rows"] and screen("refused")["refError"]
    assert screen("fresh")["refSnapshot"] != screen("ready")["refSnapshot"]
    assert screen("fresh")["sha"] == screen("ready")["sha"]

    # Even a syntactically valid but unsupported saved scope must be
    # recoverable without replacing the previous HEAD selection.
    session = output / "state/session.json"
    stored = read(session)
    stored["refHistory"][0]["current"] = {"kind": "ref", "name": "refs/stash"}
    session.write_text(json.dumps(stored))
    probe(output, "invalid|ref-head|valid")
    assert screen("invalid")["refError"] and not screen("invalid")["rows"]
    assert screen("valid")["sha"] == screen("head")["sha"]


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root, screens = output / "repos", output / "screens"
    screens.mkdir()
    create(root)
    atlas = root / "atlas"
    head = rev(atlas, "HEAD")
    refs = catalog(atlas)
    tips = [head] + [ref["tip"] for ref in refs.values() if ref["tip"]]
    all_rows = walk(atlas, tips)
    remote = walk(atlas, [refs[REMOTE]["tip"]])

    def screen(name):
        return read(screens / (name + ".json"))

    probe(output, "start|type " + MESSAGE + "|typed|pick 0|draft|cue-pick 2|head|ref-all|all|"
          "more|all-pages|refs|picker|ref-kind 2|remotes|ref-cancel|cancelled|"
          "ref-quick|remote|cue-pick 0|tip|cue-enter|merge|close-detail|back")
    original = screen("head")
    assert original["refScope"] == "head" and original["selected"] == 2 and original["refQuick"]
    assert original["sha"].endswith(walk(atlas, [head])[2]["sha"])
    assert screen("all")["refScope"] == screen("cancelled")["refScope"] == "all"
    check_graph(screen("all"), screen("all-pages"), all_rows, tips)
    assert set(screen("picker")["refNames"]) == set(refs) and ASSET in refs
    assert set(screen("remotes")["refNames"]) == {REMOTE, "refs/remotes/origin/HEAD"}
    assert rev(atlas, "refs/stash") not in {row["sha"] for row in all_rows}
    decorations = screen("all-pages")["refDecorations"]
    assert len(decorations) == len(all_rows)
    for name in (REMOTE, LOCAL, SHADOW, RELEASE, TAG, "refs/tags/v1.0"):
        assert [row["sha"] for row, labels in zip(all_rows, decorations) if name in labels] == [refs[name]["tip"]]
    assert screen("remote")["refScope"] == REMOTE
    assert screen("remote")["refDecorations"][0][0] == REMOTE
    assert not screen("remote")["refCanPin"]
    merge = screen("merge")
    assert merge["commitID"] == remote[0]["sha"] and len(remote[0]["parents"]) == 2
    assert merge["patch"].encode() == git(atlas, "diff", "--full-index", remote[0]["parents"][0], merge["commitID"])

    # Both pairs deliberately collide by short name. Open the exact rows,
    # including a tag whose peeled commit is unreachable from any branch.
    probe(output, "again|refs|browse|ref-kind 1|locals|ref-choose " + LOCAL + "|main|"
          "refs|branches|ref-choose " + SHADOW + "|shadow|refs|tags|ref-filter release|release-pair|"
          "ref-kind 3|tag-only|ref-choose " + TAG + "|tag|cue-pick 0|printed|cue-enter|tag-detail|"
          "close-detail|tag-back|refs|return-picker|ref-choose " + RELEASE + "|branch")
    assert set(screen("release-pair")["refNames"]) == {TAG, RELEASE}
    assert screen("tag-only")["refNames"] == [TAG]
    assert set(screen("locals")["refNames"]) == {name for name in refs if name.startswith("refs/heads/")}
    for name, ref in (("main", LOCAL), ("shadow", SHADOW), ("tag", TAG), ("branch", RELEASE)):
        view = screen(name)
        assert view["refScope"] == ref and view["rows"][0]["sha"] == refs[ref]["tip"]
    assert screen("tag-detail")["commitID"] == refs[TAG]["tip"] != refs[TAG]["object"]

    assert screen("shadow")["refCaption"] != screen("remote")["refCaption"]
    assert screen("branch")["refCaption"] != screen("tag")["refCaption"]

    probe(output, "local|refs|all-picker|ref-kind 2|tracking|ref-choose " + REMOTE + "|chosen|"
          "cues|edit|cue-enable|enabled|cue-paths shared|paths|"
          "cue-apply|marked|cue-pick 1|compatibility|cue-enter|patch|close-detail|selected|"
          "more|remote-pages|find Compatibility|search|clear|cleared|cue-pick 100|deep")
    check_graph(screen("chosen"), screen("remote-pages"), remote, [refs[REMOTE]["tip"]])
    assert screen("chosen")["rows"] == screen("remote")["rows"]
    for index in (0, 1):
        assert screen("marked")["cues"][index]["paths"] == ["shared/format.md"]
    assert screen("search")["rows"] == [remote[1]] and screen("cleared")["rows"] == remote
    patch = screen("patch")
    assert patch["commitID"] == remote[1]["sha"] and patch["selectedPath"] == "shared/format.md"
    assert patch["patch"].encode() == git(atlas, "diff", "--full-index", remote[1]["parents"][0], patch["commitID"])

    probe(output, "restored|ref-reload|reloaded|ref-head|returned|tab 2|linked|tab 1|other|tab 3|empty")
    for name in ("deep", "restored", "reloaded"):
        view = screen(name)
        assert view["refScope"] == REMOTE and view["rows"] == remote
        assert view["selected"] == 100 and view["sha"].endswith(remote[100]["sha"])
    assert screen("returned")["refScope"] == "head" and screen("returned")["sha"] == original["sha"]
    assert screen("linked")["actualBranch"] == "review" and screen("other")["actualBranch"] == "main"
    assert not screen("empty")["rows"] and not screen("empty")["actualHead"]
    for name in ("head", "all-pages", "remote", "main", "shadow", "tag", "branch",
                 "compatibility", "search", "deep", "restored", "returned", "linked", "other", "empty"):
        view = screen(name)
        assert view["target"] == original["target"] and view["files"] == ["draft.txt"] and view["message"] == MESSAGE
        if name not in ("linked", "other", "empty"):
            assert view["actualBranch"] == "develop" and view["actualHead"] == head

    check_drift(output / "drift")
    check_links_and_paging(output / "links")
    report = {"all": len(all_rows), "remote": len(remote), "restoredRow": 101, "snapshotsMatch": True}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified ref browsing, graph continuity, exact patches, draft and cursor restoration, and ref drift.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_refs_ui.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
