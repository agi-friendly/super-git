"""Verify opt-in tracking limited to approved parents, with an outside sibling."""
import json

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import git
from measure_manager import Run


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root = output / "repos"
    (root / ".home").mkdir(parents=True)
    main = root / "projects/Atlas"
    links = root / "Linked Trails"
    checkout(main)
    children = [links / f"Pier {index:02}" for index in range(24)]
    for i, folder in enumerate(children):
        git(main, "worktree", "add", "-q", "-b", f"pier/{i}", str(folder))
    outside = root / "Not Selected/Other"
    git(main, "worktree", "add", "-q", "-b", "outside-only", str(outside))
    case = Run(output)
    # An explicit, scoped preview never needs to visit the outside folder.
    # No Work log or terminal output should be needed to maintain the list.
    saved = case.launch(
        "empty|manager|start|m-add projects|root|m-scan|scan|m-scan-track projects/Atlas|scope|"
        "f-root Linked Trails|parents|f-preview|denied|f-limit|bounded|f-preview|preview|"
        "f-limit|invalidated|f-limit|proposed|f-preview|checked|f-approve|registered|"
        "m-add Linked Trails|folder|m-scan|matches|m-scan-back|back|m-work|end")
    assert not case.screen("denied")["familyReady"]
    assert not case.screen("invalidated")["familyReady"]
    for label in ("preview", "checked"):
        row = case.screen(label)
        assert row["familyReady"] and row["familyExcluded"] == 1
        assert {item["path"] for item in row["familyRows"]} == set(map(str, [main, *children]))
    matches = case.screen("matches")["scanRows"]
    assert len(matches) == 24 and all(item["status"] == "Registered" for item in matches)
    assert saved["manager"]["trackedFamilies"][0]["includedOnly"]
    assert len(saved["manager"]["entries"]) == 25
    assert not saved.get("target") and not saved.get("space")
    assert str(outside) not in json.dumps(saved) and "outside-only" not in json.dumps(saved)
    # Fresh additions inside and outside the approved parents have the
    # same history. Only a child in the selected folder may be registered.
    for i, parent in enumerate((links, outside.parent)):
        git(main, "worktree", "add", "-q", "-b", f"new/{i}", str(parent / "New"))
    case.before = snapshot(root)
    updated = case.launch("resume|manager|fresh|m-refresh|updated|m-track projects/Atlas|review|"
                          "f-preview|second|f-cancel|cancelled|m-work|restored")
    assert case.screen("second")["familyExcluded"] == 2
    paths = set(case.screen("updated")["mgrRegistered"])
    assert paths == set(map(str, [main, *children, links / "New"]))
    assert str(outside.parent) not in json.dumps(updated)
    assert not updated.get("target") and not updated.get("space")
    result = dict(main=1, linked=len(children), excluded=1, new_registered=1, new_excluded=1,
                  fingerprints=len(case.before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified 25 included, one excluded, plus a later in-scope and out-of-scope sibling.")


if __name__ == "__main__":
    run(qa_output())
