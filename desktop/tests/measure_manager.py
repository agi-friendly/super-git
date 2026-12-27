"""Measure native Manager entry and race edits against a held catalog reply."""

import json
import os
import shlex
import shutil
import statistics
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import git
from verify import PROBE, read
from verify_filter_safety import executable
from verify_monitor_ui import ARRIVALS, EXISTING, MAIN, MESSAGE, SEED, create, guarded_path


def instrument(output):
    # The scoped reader deliberately invokes Git by absolute path with a clean
    # environment. Count verified answers from the unchanged helper instead of
    # substituting Git. This wrapper is never on the timed path.
    tools = output / "instrumented"
    tools.mkdir()
    copy = tools / "Probe"
    shutil.copy2(PROBE, copy)
    for helper in PROBE.parent.glob("desktop-*"):
        if helper.name != "desktop-catalog":
            shutil.copy2(helper, tools / helper.name)
    executable(tools / "desktop-catalog", f"""\
real={shlex.quote(str(PROBE.parent / 'desktop-catalog'))}
""" + r"""
reply=$("$real")
if [ -e "$EVIDENCE/audit" ]; then
    phase=$(cat "$EVIDENCE/audit")
    case "$reply" in
        *'"needs_review":false'*) echo "$phase" >> "$EVIDENCE/count" ;;
        *'"member_id":'*'"parents":'*) echo "family $phase" >> "$EVIDENCE/count" ;;
        *) echo unexpected >> "$EVIDENCE/count" ;;
    esac
fi
if [ -e "$EVIDENCE/hold" ] && mkdir "$EVIDENCE/latch" 2>/dev/null; then
    : > "$EVIDENCE/buffered"
    # Give cancellation a chance to race a reply already in flight.
    limit=0
    while [ -e "$EVIDENCE/hold" ] && [ "$limit" -lt 250 ]; do
        sleep 0.02
        limit=$((limit + 1))
    done
fi
printf '%s\n' "$reply"
""")
    return copy


class Run:
    def __init__(self, output, delayed=False):
        self.output = output
        self.root = output / "repos"
        self.state = output / "state"
        self.screens = output / "screens"
        self.screens.mkdir()
        self.path = guarded_path(output) if delayed else os.environ["PATH"]
        if not delayed:
            (output / "tmp").mkdir()
        self.instrumented = instrument(output)
        self.before = snapshot(self.root)

    def screen(self, name):
        return read(self.screens / (name + ".json"))

    def launch(self, actions, instrumented=False):
        home = self.root / ".home"
        env = {
            "PATH": self.path, "HOME": str(home), "XDG_CONFIG_HOME": str(home),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "TMPDIR": str(self.output / "tmp"),
            "SUPER_GIT_HOME": str(self.output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(self.output / "examples"),
            "SUPER_GIT_DESKTOP_HOME": str(self.state), "FIXTURE": str(self.root),
            "EVIDENCE": str(self.screens), "STARTED": str(time.time()), "ACTIONS": actions,
        }
        runner = self.instrumented if instrumented else PROBE
        subprocess.run([runner, "--check", "--workspace"], cwd=home, env=env, timeout=180, check=True)
        assert not (self.output / "unsafe").exists()
        assert snapshot(self.root) == self.before, "Manager changed Git or working files"
        return read(self.state / "session.json")

    def register(self, count):
        # Deliberately include both registration batches. The resulting
        # profile must exercise the guarded per-checkout path on refresh.
        saved = self.launch("blank|manager|empty|m-add projects|root|m-scan|first|m-scan-continue|all|"
                            "m-scan-all|selected|m-register|hundred|m-rescan 1|existing|"
                            "m-scan-continue|remaining|m-scan-all|rest|m-register|complete|m-work|back")
        assert self.screen("first")["scanMarkers"] == 100
        assert len(self.screen("all")["scanNew"]) == count
        # A family straddling the approval boundary is now deferred intact.
        # Five families of 26 fit as 78 then 52. Independent rows and
        # the existing 100-member family still fill the 100-slot batch.
        first_count = 3 * 26 if count == 130 else 100
        assert len(self.screen("hundred")["mgrRegistered"]) == first_count
        entries = saved["manager"]["entries"]
        assert len(entries) == count and all(item["discoveredIn"] for item in entries)
        return saved


def prepare(output):
    output.mkdir(mode=0o700, parents=True)
    for name in ("independent", "linked"):
        root = output / name / "repos"
        (root / ".home").mkdir(parents=True)
        for number in range(105 if name == "independent" else 5):
            primary = root / "projects" / f"Atlas {number:03}"
            checkout(primary)
            if name == "linked":
                for i in range(25):
                    child = primary.with_name(f"Review {number}-{i:02}")
                    git(primary, "worktree", "add", "-q", "-b", f"review/{i}", str(child))
    create(output / "delayed/repos")


def measure(output, linked):
    case = Run(output)
    count = 130 if linked else 105
    saved = case.register(count)
    assert sum(r["main"] for r in saved["manager"]["entries"]) == (5 if linked else 105)
    case.launch("resume|manager|catalog|m-open projects/Atlas 000|working")
    missing = []
    if not linked:
        # Simulate a disconnected entry after registration, then freeze this
        # disposable tree again before any timed helper is allowed to run.
        tree = case.root / "projects/Atlas 104"
        missing.append(str(tree))
        tree.rename(case.root / "disconnected")
        case.before = snapshot(case.root)

    query = "Review 4-24" if linked else "Atlas 103"
    rows = {"first": [], "again": []}
    # Run the forced paint in another process. Its image readback is not
    # part of a user's first search, nor evidence of actual screen latency.
    for i in range(3):
        for prefix in ("", "paint-"):
            case.launch(f"work|measure-manager {prefix}first{i} {query}|first-ready|m-work|back|"
                        f"measure-manager {prefix}again{i} {query}|again-ready|m-work|restored")
            for phase in rows:
                timing = case.screen(f"{prefix}{phase}{i}")
                actual = case.screen(phase + "-ready")
                assert actual["mgrMissing"] == missing and len(actual["mgrRegistered"]) == count
                assert actual["mgrVisible"] == [str(case.root / "projects" / query)]
                assert timing["checkingDuringSearch"]
                if prefix:
                    assert "search_ms" not in timing
                    rows[phase][i]["separate_drawn_ms"] = timing["drawn_ms"]
                else:
                    assert "drawn_ms" not in timing and "search_ms" in timing
                    rows[phase].append(timing)
            assert case.screen("restored")["sha"] == case.screen("working")["sha"]
    case.launch(f"start|measure-manager auditFirst {query}|opened|m-work|work-again|"
                f"measure-manager auditAgain {query}|reopened|m-work|finish", instrumented=True)
    # Scoped assess() executes one fixed-path rev-parse per verified reply.
    # Missing paths never reach the helper. No direct family reads here.
    reads = (case.screens / "count").read_text().splitlines()
    expected = count - len(missing)
    assert reads == ["auditFirst"] * expected + ["auditAgain"] * expected
    medians = {
        phase: {key: round(statistics.median(row[key] for row in values), 1)
                for key in values[0] if key.endswith("_ms")}
        for phase, values in rows.items()
    }
    return dict(checkouts=count, missing=len(missing), samples=rows, median=medians,
                verified_catalog_calls_per_visit=expected, scoped_rev_parse_from_replies=expected,
                entries=len(case.before), unchanged=True)


def race(output):
    case = Run(output, delayed=True)
    case.register(126)
    assert case.screen("all")["scanMarkers"] == 127
    assert len([row for row in case.screen("all")["scanRows"] if row["status"] == "Skipped"]) == 1
    session = case.launch(
        f"initial|manager|saved|m-open {MAIN}|opened|type {MESSAGE}|typed|pick 0|draft|"
        f"manager|make|m-check {SEED}|pair|m-as|save|m-name Harbor|named|m-apply|home|"
        f"manager|make-next|m-plus|create|m-name Night|named-night|m-check {SEED}|first-seed|"
        f"m-find Route 01|child|m-check {EXISTING[1]}|both|m-apply|night|quick 0|harbor")
    home = [str(case.root / tree) for tree in (MAIN, SEED)]
    night = [str(case.root / tree) for tree in (SEED, EXISTING[1])]
    assert session["space"] == home and session["drafts"]
    assert [g["paths"] for g in session["manager"]["spaces"]] == [home, night]

    def preserved(saved):
        for key in ("target", "drafts"):
            assert session[key] == saved[key], key
        manager = saved["manager"]
        assert manager["pathOrder"]
        assert [entry["name"] for entry in manager["spaces"]] == ["Night", "Harbor"]
        assert [entry["paths"] for entry in manager["spaces"]] == [night, home[::-1]]

    def delayed(actions):
        # Every launch gets its own gate, independent of cancellation of the
        # previous subprocess. The helper must have computed a genuine reply.
        previous = case.screens
        case.screens = output / actions.split("|")[0]
        case.screens.mkdir()
        try:
            result = case.launch(actions, instrumented=True)
            assert (case.screens / "buffered").exists()
            assert not (case.screens / "hold").exists()
            return result
        finally:
            case.screens = previous

    # Force a real availability delta, even though all registered paths
    # are still valid. The live sort and the member selection must survive
    # the late merge and only an explicit save should change the space.
    stale = read(case.state / "session.json")
    stale["manager"]["entries"][-1]["available"] = False
    (case.state / "session.json").write_text(json.dumps(stale))
    stopped = delayed("stop|delay-manager|busy|stop-manager|stopped|release-manager|discarded|m-work|kept")
    assert stopped["manager"] == stale["manager"] and stopped["drafts"] == stale["drafts"]
    # Force a real atomic session-write failure. The helper can still read
    # every synthetic checkout, the existing lock and the cached session.
    mode = case.state.stat().st_mode & 0o777
    try:
        case.state.chmod(0o500)
        denied = delayed("denied|delay-manager|pending|release-manager|save-error|m-work|work")
    finally:
        case.state.chmod(mode)
    error = read(output / "denied/save-error.json")
    assert "Could not save this change" in error["mgrStatus"] and len(error["mgrMissing"]) == 1
    assert denied == stale

    edited = delayed("edit|delay-manager|checking|m-find Route 93|filtered|m-clear|all|"
                     "m-sort-path|sorted|m-drag-space 1,0|moved|m-space 1|harbor|"
                     "m-drag-member 0,1|pending|release-manager|settled|m-apply|saved")
    assert read(output / "edit/filtered.json")["mgrVisible"] == [str(case.root / EXISTING[93])]
    pending = read(output / "edit/pending.json")
    ready = read(output / "edit/settled.json")
    assert len(pending["mgrMissing"]) == 1 and not ready["mgrMissing"]
    for row in (pending, ready):
        assert row["mgrNames"] == ["Night", "Harbor"] and row["mgrSort"] == "Path"
        assert row["mgrSelected"] == home[::-1] and row["mgrGroups"][1] == home
        assert row["mgrTabs"] == home and row["mgrCanApply"]
    preserved(edited)
    assert edited["space"] == home
    assert read(output / "edit/saved.json")["sha"] == case.screen("harbor")["sha"]

    # Open another space before verification finishes. A stale reply
    # must not restore the old space or the old tab order.
    switched = delayed("switch|delay-manager|cached|m-space 0|night|m-apply|switched|release-manager|late")
    preserved(switched)
    assert switched["space"] == night
    assert switched["manager"]["active"] == switched["manager"]["spaces"][0]["id"]
    for label in ("switched", "late"):
        row = read(output / f"switch/{label}.json")
        assert row["mgrActive"] == "Night" and row["mgrTabs"] == night and row["mgrOutside"]
        assert row["message"] == MESSAGE and row["files"] == ["draft.txt"] and row["mgrTarget"] == home[0]

    # Forget an unused child while an older snapshot still contains it.
    child = ARRIVALS[-1]
    forgotten = delayed(f"forget|delay-manager|cache|m-find Pier 24|found|m-select {child}|highlighted|"
                        "m-forget|confirm|m-confirm|removed|release-manager|settled|m-work|work")
    restored = case.launch("restore|manager|checked|m-work|review")
    for state in (forgotten, restored):
        preserved(state)
        assert state["space"] == night
        assert str(case.root / child) not in {r["location"]["path"] for r in state["manager"]["entries"]}
        assert len(state["manager"]["entries"]) == 125
    assert case.screen("review")["message"] == MESSAGE and case.screen("review")["files"] == ["draft.txt"]
    # A cached "available" row is only a shortcut. Simulate a different
    # local instance at a saved path in a disposable copy of the profile.
    case.state = output / "replaced"
    case.state.mkdir()
    changed = str(case.root / ARRIVALS[-2])
    prior = next(r for r in restored["manager"]["entries"] if r["location"]["path"] == changed)
    assert prior["available"]
    prior["location"]["instance"] = "previous-checkout"
    (case.state / "session.json").write_text(json.dumps(restored))
    refused = delayed(f"stale|delay-manager|cache|m-find Pier 23|found|m-open {ARRIVALS[-2]}|"
                      "refused|release-manager|late")
    preserved(refused)
    for label in ("refused", "late"):
        row = read(output / f"stale/{label}.json")
        assert changed in row["mgrMissing"] and not row["rows"] and not row["sha"]
        assert "identity changed" in row["status"].lower()
        assert row["mgrTarget"] == home[0] and row["message"] == MESSAGE
    return dict(markers=127, registered=126, forgotten=1, delayed_replies=6, stale_open_refused=True,
                save_error=True, preserved_draft=True,
                entries=len(case.before), unchanged=True)


def run(output):
    prepare(output)
    report = {
        "independent": measure(output / "independent", linked=False),
        "linked": measure(output / "linked", linked=True),
        "delayed": race(output / "delayed"),
    }
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))


if __name__ == "__main__":
    run(qa_output())
