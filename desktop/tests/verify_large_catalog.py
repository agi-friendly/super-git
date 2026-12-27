"""Exercise two explicit discovery batches, cancellation and stale roots in AppKit."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import external_path, qa_output
from large_catalog_fixture import CATALOG, NEW, REGISTERED, SKIPPED, create
from verify import PROBE, read


MESSAGE = "Check the departure board"


def run(output, binary=PROBE, baseline=False):
    output = external_path(output)
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, screens, state = output / "repos", output / "screens", output / "state"
    screens.mkdir()
    data = create(root)
    home = str(root / ".home")
    before = snapshot(root)

    def launch(actions):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens),
            "ACTIONS": actions, "STARTED": str(time.time()),
        }
        subprocess.run([binary, "--check", "--workspace"], cwd=home, env=env, check=True, timeout=120)

    def screen(name):
        return read(screens / (name + ".json"))

    def paths(names):
        return [str(root / name) for name in names]

    def verify_catalog(name, wanted):
        registered = screen(name)["mgrRegistered"]
        assert sorted(registered) == sorted(wanted), name
        assert len(set(registered)) == len(registered), name

    def verify_work(name):
        row = screen(name)
        assert row["mgrTabs"] == [initial] and row["mgrTarget"] == initial, name
        assert row["sha"].endswith(data[REGISTERED[0]]["head"]), name
        assert row["message"] == MESSAGE and row["files"] == ["draft.txt"], name

    def rows_by_status(name, registered, skipped, new):
        rows = screen(name)["scanRows"]
        actual = [(r["path"], r["status"]) for r in rows]
        wanted = [(p, "Registered") for p in registered] + [(p, "Skipped") for p in skipped]
        wanted.extend((p, "New") for p in new)
        assert sorted(actual) == sorted(wanted), name
        assert sorted(screen(name)["scanNew"]) == sorted(new), name

    known, rejected, arrivals = paths(REGISTERED), paths(SKIPPED), paths(NEW)
    initial = known[0]
    # Explicit root order makes the first page reproducible even on older
    # walkers where directory enumeration order depends on the filesystem.
    groups = [str(Path(names[0]).parent) for names in (REGISTERED, SKIPPED, NEW)]
    launch("empty|manager|blank|m-add " + ";".join(REGISTERED) + "|forty|"
           "m-find route-01|single|m-open " + REGISTERED[0] + "|work|type " + MESSAGE + "|typed|pick 0|draft")
    verify_catalog("forty", known)
    verify_work("draft")
    layout = read(state / "session.json")
    launch("reopened|manager|ready|m-add " + ";".join(groups) + "|offer|m-scan|first")
    verify_work("reopened")
    verify_catalog("first", known)
    assert screen("offer")["mgrSearchable"] == paths(groups)
    first = screen("first")
    assert "Checkout limit" in first["scanPartial"] and not first["scanCanRegister"]
    assert not first["scanChecked"] and not first["mgrRoots"]
    rows_by_status("first", known, rejected, [])
    assert snapshot(root) == before
    if baseline:
        (output / "baseline.json").write_text(json.dumps({"summary": first["scanSummary"],
                                                         "remaining_new": len(NEW), "unchanged": True}))
        print("Verified the previous build stopped at 40 registered and 60 skipped markers.")
        return

    def first_batch(name):
        page = screen(name)
        assert page["scanMarkers"] == page["scanBatch"] == 100, name
        assert page["scanRemaining"] == len(NEW) and page["scanCanContinue"], name
        assert not page["scanChecked"] and not page["scanStale"], name
        rows_by_status(name, known, rejected, [])

    def complete(name):
        page = screen(name)
        assert page["scanMarkers"] == 108 and page["scanBatch"] == len(NEW), name
        assert not page["scanRemaining"] and not page["scanCanContinue"], name
        assert not page["scanPartial"] and not page["scanStale"], name

    first_batch("first")
    # Closing the app during review must not register anything or persist
    # a continuation. A stopped second batch needs an explicit fresh start.
    launch("resumed|manager|unsaved|m-add " + ";".join(groups) + "|parents|m-scan|page|"
           "m-scan-continue-stop|stopped|m-scan-restart|retry|m-scan-continue|all|"
           "m-scan-all|checked|m-scan-pick " + NEW[0] + "|partial|m-register|published|m-work|returned")
    verify_catalog("unsaved", known)
    assert not screen("unsaved")["mgrRoots"]
    first_batch("page")
    stopped = screen("stopped")
    assert stopped["scanPartial"] == "Cancelled" and stopped["scanCanRestart"]
    assert not stopped["scanCanContinue"] and not stopped["scanCanRegister"] and not stopped["scanCanRemember"]
    verify_catalog("stopped", known)
    first_batch("retry")
    complete("all")
    rows_by_status("all", known, rejected, arrivals)
    assert not screen("all")["scanChecked"] and not screen("all")["scanCanRegister"]
    assert set(screen("checked")["scanChecked"]) == set(arrivals)
    assert set(screen("partial")["scanChecked"]) == set(arrivals[1:])
    approved = known + arrivals[1:]
    verify_catalog("published", approved)
    assert screen("published")["mgrRoots"] == paths(groups)
    verify_work("returned")
    assert snapshot(root) == before

    # An overlapping scope deliberately moves one unchecked checkout to
    # the first batch. Its pending check must survive sorting and appear once.
    launch("again|manager|restored|m-add " + groups[-1] + ";" + CATALOG + "|both|m-scan|overlap|"
           "m-scan-pick " + NEW[0] + "|choice|m-scan-continue|union|m-scan-back|discarded|"
           "m-rescan 0|prior|m-scan-continue|remaining|m-scan-all|one|m-register|last|m-work|back")
    verify_work("again")
    verify_catalog("restored", approved)
    assert screen("restored")["mgrRoots"] == paths(groups)
    assert screen("overlap")["scanNew"] == arrivals[:1] and screen("overlap")["scanCanContinue"]
    assert screen("choice")["scanChecked"] == screen("union")["scanChecked"] == arrivals[:1]
    complete("union")
    rows_by_status("union", approved, rejected, arrivals[:1])
    verify_catalog("discarded", approved)
    assert screen("discarded")["mgrRoots"] == paths(groups)
    first_batch("prior")
    complete("remaining")
    rows_by_status("remaining", approved, rejected, arrivals[:1])
    assert not screen("remaining")["scanChecked"] and screen("one")["scanChecked"] == arrivals[:1]
    verify_catalog("last", known + arrivals)
    verify_work("back")
    assert snapshot(root) == before

    # One parent now contains every marker. Existing catalog rows should
    # not force their way into a pending batch as false missing entries.
    launch("restart|manager|persisted|m-add " + CATALOG + "|single-root|m-scan|single-page|"
           "m-scan-continue|deduplicated|m-scan-back|dismissed|m-work|steady")
    first_batch("single-page")
    complete("deduplicated")
    rows_by_status("deduplicated", known + arrivals, rejected, [])
    assert not screen("deduplicated")["scanCanRegister"]
    verify_catalog("persisted", known + arrivals)
    assert screen("dismissed")["mgrRoots"] == paths(groups)
    verify_work("steady")
    assert snapshot(root) == before

    # Replace just the queued root while the review is paused. Never let
    # the test itself move or remove any existing user's workspace.
    queued = root / groups[-1]
    original = snapshot(queued)
    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(launch, "start|manager|manager|m-rescan 0|waiting|"
                              "m-scan-continue-drift|stale|m-scan-back|retained")
        deadline = time.monotonic() + 90
        while not (screens / "waiting.json").exists():
            if pending.done():
                pending.result()
                raise AssertionError("Missing paused discovery review")
            assert time.monotonic() < deadline
            time.sleep(0.02)
        assert snapshot(root) == before
        queued.rename(root / "retired")
        checkout(queued / "replacement")
        changed = snapshot(root)
        (screens / "continue").touch()
        pending.result()
    first_batch("waiting")
    stale = screen("stale")
    assert stale["scanStale"] and not stale["scanCanContinue"] and stale["scanCanRestart"]
    assert not stale["scanCanRegister"] and not stale["scanCanRemember"] and not stale["scanBatch"]
    verify_catalog("retained", known + arrivals)
    assert screen("retained")["mgrRoots"] == paths(groups)
    assert snapshot(root) == changed and snapshot(root / "retired") == original
    final = read(state / "session.json")
    for key in ("visits", "space", "target", "drafts"):
        assert final.get(key) == layout.get(key), key
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    proof = dict(first_registered=40, first_skipped=60, continued=len(arrivals),
                 resumed=len(approved), total=len(known + arrivals), fingerprint_entries=len(before),
                 cancelled=True, overlap=True, stale_root_refused=True, unchanged=True)
    (output / "verified.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("Verified 40 registered + 60 skipped + 8 new, explicit continuation, restart, "
          "cancellation, overlapping roots, stale root refusal and preserved Git state.")


if __name__ == "__main__":
    run(qa_output())
