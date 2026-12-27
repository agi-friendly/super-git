"""Run native review through a disposable global installation, then activate it."""

import json
import shlex

from discovery_fixture import snapshot
from dogfood import qa_output
from verify import APP, PROBE, launch, read
from verify_filter_safety import driver, executable
from verify_selective_ui import TABS, run as exercise_selection


def run(output):
    marker = output / "filter-ran"

    def configure(home):
        sentinel = home / "fake-lfs"
        executable(sentinel, f": > {shlex.quote(str(marker))}\nexit 1\n")
        (home / ".gitconfig").write_text(driver(sentinel))

    # Keep all of the original selective-stage and commit assertions,
    # including the exact parent, tree, excluded index entries and drafts.
    exercise_selection(output, configure)
    assert not marker.exists()
    root, state, screens = output / "repos", output / "state", output / "screens"
    pinned = root / "Atlas Notes"
    before_session = read(state / "session.json")
    assert before_session["target"]["path"] == str(pinned)
    (pinned / ".gitattributes").write_text("draft.txt filter=lfs\n")
    before = snapshot(root)
    launch(APP, root, screens, state, tabs=TABS)
    launch(PROBE, root, screens, state, actions="blocked|overview|scope|ov-close|returned", tabs=TABS)
    for name in ("blocked", "returned"):
        row = read(screens / (name + ".json"))
        assert not row["stageEnabled"] and not row["commitEnabled"]
    rows = read(screens / "scope.json")["overview"]
    assert len(rows) == 4 and "filter" in rows[3]["statusError"].lower()
    for key in ("staged", "unstaged", "untracked", "conflicts"):
        assert rows[3].get(key) is None
    assert all(not entry.get("statusError") for entry in rows[:3])
    after_session = read(state / "session.json")
    assert all(after_session[key] == before_session[key] for key in ("target", "drafts", "space"))
    assert not marker.exists() and snapshot(root) == before
    result = dict(unchanged=True, entries=len(before), blocked=1, verified=3,
                  filter_executed=False, preserved_drafts=True)
    (output / "filtered.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified native review, commit, restored target and blocked attribute activation.")


if __name__ == "__main__":
    run(qa_output())
