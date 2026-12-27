"""Time five explicitly tracked families, independent of the legacy benchmark."""
from collections import Counter
import json
import statistics

from discovery_fixture import checkout
from dogfood import qa_output
from fixture import git
from measure_manager import Run


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root = output / "repos"
    (root / ".home").mkdir(parents=True)
    mains = [f"projects/Atlas {i}" for i in range(5)]
    for i, name in enumerate(mains):
        tree = root / name
        checkout(tree)
        for j in range(25):
            linked = tree.with_name(f"Review {i}-{j:02}")
            git(tree, "worktree", "add", "-q", "-b", f"review/{j}", str(linked))

    case = Run(output)
    actions = "blank|manager|empty|m-add projects|root|m-scan|first|m-scan-continue|all"
    for i, name in enumerate(mains):
        actions += f"|m-scan-pick {name}|select-{i}"
    actions += "|m-register|five"
    for i, name in enumerate(mains):
        actions += f"|m-track {name}|intent-{i}|f-preview|preview-{i}|f-approve|family-{i}"
    saved = case.launch(actions + f"|m-open {mains[0]}|working")
    assert len(case.screen("five")["mgrRegistered"]) == len(mains)
    for i in range(5):
        assert len(case.screen(f"preview-{i}")["familyRows"]) == 26
        row = case.screen(f"family-{i}")
        assert row["trackedFamilies"] == i + 1 and len(row["mgrRegistered"]) == 5 + 25 * (i + 1)
        assert not row["mgrTabs"]
    assert len(saved["manager"]["trackedFamilies"]) == 5
    assert len(saved["manager"]["entries"]) == 130
    assert saved["space"] == [str(root / mains[0])]

    # The original scoped mains retain their own approval checks. Siblings
    # use one family response each, never a separate direct list per child.
    samples = {}
    for i in range(4):
        first, again = (f"first{i}", f"again{i}") if i < 3 else ("auditFirst", "auditAgain")
        current = case.launch(f"work|measure-manager {first} Review 4-24|ready|m-work|back|"
                              f"measure-manager {again} Review 4-24|second|m-work|restored",
                              instrumented=i == 3)
        assert current["manager"] == saved["manager"] and current["target"] == saved["target"]
        for key in ("ready", "second"):
            assert not case.screen(key)["mgrMissing"]
            assert case.screen(key)["mgrVisible"] == [str(root / "projects/Review 4-24")]
        if i < 3:
            for phase in ("first", "again"):
                sample = case.screen(phase + str(i))
                assert sample["checkingDuringSearch"]
                samples.setdefault(phase, []).append(sample)
    calls = Counter((case.screens / "count").read_text().splitlines())
    assert calls == {"family auditFirst": 5, "family auditAgain": 5, "auditFirst": 5, "auditAgain": 5}, calls
    median = {name: {key: round(statistics.median(row[key] for row in rows), 1)
                     for key in rows[0] if key.endswith("_ms")} for name, rows in samples.items()}
    result = dict(median=median, samples=samples, calls=calls, entries=len(case.before), unchanged=True)
    (output / "results.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


if __name__ == "__main__":
    run(qa_output())
