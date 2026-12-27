"""Compare direct registration and scoped review using offscreen AppKit profiles."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import time

from discovery_fixture import checkout, entry, snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from manager_fixture import build_family
from verify import PROBE, read
from verify_discovery_parity import configure


MAIN, LINKED = "projects/coast/atlas", "projects/coast/야간 검토"
OTHER, BROKEN = "projects/island/atlas", "projects/island/Archive"
CUSTOM, REVIEW = "projects/chart/Guide", "projects/chart/Map Review"
DENIED = "projects/pier"
MESSAGE = "Review the coastal path"
CANARY = "private-setting-canary"
COLOR = "private-approval-color-"


def disconnect(root, linked, name):
    # Keep the actual administrative data for fingerprinting. Only the
    # fixture author moves it, before the measured read-only interval.
    admin = Path(git(root / linked, "rev-parse", "--absolute-git-dir").decode().strip())
    assert admin.is_relative_to(root) and admin.parent.name == "worktrees"
    admin.rename(root / name)


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    build_family(root / MAIN, root / LINKED, "review/coast", "coast")
    build_family(root / OTHER, root / BROKEN, "review/island", "island")
    build_family(root / CUSTOM, root / REVIEW, "review/chart", "chart")
    disconnect(root, BROKEN, "quarantine")
    configure(root / MAIN)
    configure(root / OTHER)
    git(root / CUSTOM, "config", "demo.color", COLOR + "blue")
    (root / MAIN / "draft.txt").write_text("Staged route\n")
    git(root / MAIN, "add", "--", "draft.txt")
    (root / MAIN / "draft.txt").write_text("Later working route\n")
    (root / MAIN / "notes.txt").write_text("Untracked\n")

    # A reviewable setting first must not conceal a later executable key.
    checkout(root / DENIED)
    sentinel = root / CANARY
    sentinel.write_text('#!/bin/sh\ntouch "$0.ran"\nexit 1\n')
    sentinel.chmod(0o700)
    git(root / DENIED, "config", "demo.color", COLOR + "blue")
    git(root / DENIED, "config", "core.fsmonitor", shlex.quote(str(sentinel)))
    return {name: entry(root / name) for name in (MAIN, LINKED, OTHER, REVIEW)}


def bulk_fixture(root):
    # Registered checkouts still consume the per-step marker budget. The
    # missing administration case must remain distinct from ordinary settings.
    existing = [f"routes/path-{index:02}" for index in range(39)]
    for name in existing:
        checkout(root / name)
    broken = "routes/Archive"
    git(root / existing[0], "worktree", "add", "-q", "-b", "archive", str(root / broken))
    disconnect(root, broken, "retired")
    arrivals = []
    for index in range(7):
        main, linked = (f"routes/harbor-{index}/{name}" for name in ("atlas", "Evening Review"))
        build_family(root / main, root / linked, "feature/night", "harbor")
        configure(root / main)
        arrivals.extend([main, linked])
    return existing, arrivals, broken


def identities(session):
    entries = session["manager"]["entries"]
    result = {}
    for row in entries:
        location = row["location"]
        assert location["family"] and location["instance"] and row["available"]
        result[location["path"]] = dict(location, main=row["main"], available=row["available"])
    assert len(entries) == len(result)
    return result


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, screens = output / "repos", output / "screens"
    screens.mkdir()
    expected = create(root)
    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "TMPDIR": str(output),
        "FIXTURE": str(root), "EVIDENCE": str(screens),
    }

    def path(name):
        return str(root / name)

    def screen(name):
        return read(screens / (name + ".json"))

    def saved(profile):
        return read(output / profile / "session.json")

    def copy_profile(name):
        shutil.copytree(output / "scan", output / name, ignore=shutil.ignore_patterns("session.lock"))

    def launch(profile, actions, binary=PROBE):
        settings = dict(env, SUPER_GIT_DESKTOP_HOME=str(output / profile),
                        STARTED=str(time.time()), ACTIONS=actions)
        result = subprocess.run([binary, "--check", "--workspace"], env=settings, cwd=home,
                                check=True, capture_output=True, text=True, timeout=120)
        assert CANARY not in result.stdout + result.stderr
        return result.stdout

    def registered(name, names):
        assert sorted(screen(name)["mgrRegistered"]) == sorted(map(path, names)), name

    def states(name):
        rows = screen(name)["scanRows"]
        result = {item["path"]: item for item in rows}
        assert len(rows) == len(result), name
        return result

    # The direct profile sees a family. Discovery may register only a
    # specifically checked row, even when its sibling is already registered.
    initial = snapshot(root)
    launch("direct", f"blank|manager|direct-start|m-add {MAIN};{LINKED};{OTHER}|direct-ok|"
                     f"m-add {BROKEN};{DENIED}|direct-fail|m-work|direct-done")
    healthy = [MAIN, LINKED, OTHER]
    registered("direct-ok", healthy)
    registered("direct-fail", healthy)
    assert set(screen("direct-fail")["mgrRejected"]) == {path(BROKEN), path(DENIED)}
    failure = screen("direct-fail")["mgrFolderDetails"].lower()
    assert "missing" in failure and "metadata" in failure
    direct = identities(saved("direct"))
    for name in healthy:
        row = direct[path(name)]
        assert row["gitDir"] == expected[name]["git_dir"]
        assert row["main"] == expected[name]["main"] and row["branch"] == expected[name]["branch"]
    assert direct[path(MAIN)]["instance"] == direct[path(LINKED)]["instance"]
    assert direct[path(MAIN)]["family"] != direct[path(OTHER)]["family"]
    assert snapshot(root) == initial

    launch("scan", "empty|manager|browse|m-add projects|offered|m-scan|found|m-scan-all|eligible|"
                   "m-scan-back|discarded|m-scan|again|m-save-root|remembered|m-work|empty-again")
    found = screen("found")
    assert found["scanMarkers"] == 7 and not found["scanPartial"]
    assert not found["scanChecked"] and not found["scanCanRegister"]
    assert set(found["scanReviewable"]) == {path(CUSTOM), path(REVIEW)}
    assert set(found["scanNew"]) == set(screen("eligible")["scanChecked"]) == set(map(path, healthy))
    rows = states("found")
    assert rows[path(REVIEW)]["status"] == rows[path(CUSTOM)]["status"] == "Needs Review"
    assert rows[path(BROKEN)]["status"] == rows[path(DENIED)]["status"] == "Skipped"
    missing = rows[path(BROKEN)]["detail"].lower()
    assert "missing" in missing and "metadata" in missing
    assert any(word in rows[path(DENIED)]["detail"].lower() for word in ("settings", "configuration"))
    for name in ("found", "eligible", "discarded", "remembered", "empty-again"):
        registered(name, [])
    assert not screen("discarded")["mgrRoots"]
    assert screen("remembered")["mgrRoots"] == [path("projects")]
    assert "Search roots saved." in screen("remembered")["mgrStatus"]
    assert "Registered 0" not in screen("remembered")["mgrStatus"]
    assert not saved("scan")["manager"]["entries"]

    launch("scan", f"resumed|manager|roots|m-rescan 1|new|m-scan-pick {MAIN}|one|m-register|first|"
                   f"m-star {MAIN}|starred|m-open {MAIN}|opened|type {MESSAGE}|message|pick 0|draft|"
                   "manager|single|m-as|naming|m-name Coast|named|m-apply|space|cue-pick 2|older")
    registered("first", [MAIN])
    registered("single", [MAIN])
    baseline = saved("scan")
    assert baseline["target"]["path"] == path(MAIN)
    assert screen("older")["message"] == MESSAGE and screen("older")["files"] == ["draft.txt"]
    cursor = expected[MAIN]["commits"][2]["sha"]
    assert screen("older")["sha"].endswith(cursor)
    assert snapshot(root) == initial

    def preserved(profile="scan"):
        session = saved(profile)
        for key in ("target", "space", "visits", "drafts"):
            assert session[key] == baseline[key], key
        for key in ("spaces", "active", "favorites", "viewing", "scanRoots"):
            assert session["manager"][key] == baseline["manager"][key], key

    def refuse_drift(label, actions, config, old, new):
        # A content-only edit must invalidate the approval even when the
        # checkout, branch, config inode, size and mtime still match.
        before = snapshot(root)
        gate = screens / "continue"
        assert not gate.exists()
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(launch, "scan", f"{label}-start|manager|{label}-manager|m-rescan 1|"
                                  f"{label}-scan|{actions}|{label}-pending|m-register-drift|"
                                  f"{label}-refused|m-scan-back|{label}-back|m-work|{label}-work")
            deadline = time.monotonic() + 45
            while not (screens / f"{label}-pending.json").is_file():
                if pending.done():
                    pending.result()
                    raise AssertionError("Expected registration gate")
                assert time.monotonic() < deadline
                time.sleep(0.02)
            assert snapshot(root) == before
            info = config.stat()
            raw = config.read_bytes()
            assert len(old) == len(new) and raw.count(old) == 1
            config.write_bytes(raw.replace(old, new))
            os.utime(config, ns=(info.st_atime_ns, info.st_mtime_ns))
            changed = snapshot(root)
            gate.touch()
            pending.result()
        gate.unlink()
        assert screen(label + "-refused")["scanSummary"] == "Nothing saved"
        assert "changed" in screen(label + "-refused")["scanNote"].lower()
        registered(label + "-back", [MAIN])
        assert saved("scan")["manager"]["entries"] == baseline["manager"]["entries"]
        assert snapshot(root) == changed
        preserved()

    refuse_drift("known", f"m-scan-pick {LINKED}|known-linked|m-scan-pick {OTHER}",
                 root / OTHER / ".git/config", b"tabwidth=4", b"tabwidth=5")
    refuse_drift("custom", f"m-scan-review {REVIEW}|custom-alert|m-scan-verify|custom-ok|m-scan-pick {REVIEW}",
                 root / CUSTOM / ".git/config", b"blue", b"cyan")
    changed = snapshot(root)

    launch("scan", f"kept|manager|prior|m-rescan 1|remaining|m-scan-pick {LINKED}|linked|"
                   f"m-scan-pick {OTHER}|both|m-register|healthy|m-work|healthy-work")
    assert states("remaining")[path(MAIN)]["status"] == "Registered"
    assert set(screen("remaining")["scanNew"]) == {path(LINKED), path(OTHER)}
    registered("healthy", healthy)
    assert identities(saved("scan")) == direct
    assert all(item["discoveredIn"]["path"] == path("projects")
               for item in saved("scan")["manager"]["entries"])
    assert snapshot(root) == changed
    preserved()

    launch("scan", f"work|manager|catalog|m-rescan 1|rescan|m-scan-review {REVIEW}|review|"
                   "m-scan-cancel-review|cancelled|m-scan-back|no-save|m-work|cancel-work")
    assert identities(saved("scan")) == direct
    assert snapshot(root) == changed
    preserved()
    launch("scan", "cancel-restart|manager|again-ready|m-rescan 1|untrusted|"
                   f"m-scan-review {REVIEW}|reopened|m-scan-verify|verified|"
                   f"m-scan-pick {REVIEW}|approved|m-register|registered|m-work|returned")
    prompt = screen("review")["scanReviewPrompt"]
    assert path(REVIEW) in prompt
    assert all(term in prompt.lower() for term in ("unknown", "trust", "git", "only", "register"))
    for name in ("cancelled", "untrusted"):
        assert states(name)[path(REVIEW)]["status"] == "Needs Review", name
    assert states("verified")[path(REVIEW)]["status"] == "New"
    assert screen("verified")["scanNew"] == [path(REVIEW)]
    assert screen("verified")["scanReviewable"] == [path(CUSTOM)]
    for name in ("rescan", "cancelled", "verified"):
        registered(name, healthy)
        assert not screen(name)["scanChecked"] and not screen(name)["scanCanRegister"]
    assert screen("approved")["scanChecked"] == [path(REVIEW)]
    registered("registered", healthy + [REVIEW])
    reviewed = identities(saved("scan"))[path(REVIEW)]
    assert reviewed["gitDir"] == expected[REVIEW]["git_dir"] and not reviewed["main"]
    assert reviewed["branch"] == expected[REVIEW]["branch"]
    assert screen("returned")["sha"].endswith(cursor)
    preserved()

    # An explicitly selected family may also expose the primary checkout.
    # Compare the linked row, without requiring identical membership.
    launch("direct", f"direct-again|manager|direct-known|m-add {REVIEW}|trusted|m-work|direct-end")
    registered("trusted", healthy + [CUSTOM, REVIEW])
    assert identities(saved("direct"))[path(REVIEW)] == reviewed
    assert snapshot(root) == changed

    launch("scan", "restart|manager|restored|m-rescan 0|deduplicated|m-scan-back|back|"
                   f"m-add {REVIEW}|repeat|m-work|final")
    assert screen("repeat")["mgrAccepted"] == [path(REVIEW)]
    for name in ("restart", "restored", "deduplicated", "repeat", "final"):
        registered(name, healthy + [REVIEW])
        assert not screen(name)["mgrMissing"]
    assert states("deduplicated")[path(REVIEW)]["status"] == "Registered"
    assert screen("deduplicated")["scanReviewable"] == [path(CUSTOM)]
    assert not screen("deduplicated")["scanNew"]
    assert cursor in launch("scan", "", CHECKOUT / "desktop/trial.command")
    assert snapshot(root) == changed
    preserved()

    # The narrower root appears first, but only the original parent owns
    # the existing approval. Search both without moving that approval.
    before_overlap = saved("scan")["manager"]["entries"]
    launch("scan", "overlap-start|manager|overlap-ready|m-add projects/chart|only-narrow|"
                   "m-scan|other-root|m-scan-back|narrow-back|m-add projects/chart;projects|two-roots|"
                   "m-scan|overlap|m-scan-back|overlap-back|m-work|overlap-end")
    assert states("other-root")[path(REVIEW)]["status"] == "Other Root"
    assert screen("other-root")["scanReviewable"] == [path(CUSTOM)]
    assert not screen("other-root")["scanCanRegister"] and not screen("other-root")["scanNew"]
    assert screen("overlap")["scanRoots"] == [path("projects/chart"), path("projects")]
    overlap = states("overlap")
    assert len(overlap) == 7 and overlap[path(REVIEW)]["status"] == "Registered"
    assert screen("overlap")["scanReviewable"] == [path(CUSTOM)]
    assert not screen("overlap")["scanNew"]
    assert saved("scan")["manager"]["entries"] == before_overlap
    assert snapshot(root) == changed
    preserved()

    # Restoring a visible tab after a config change must not bypass the
    # checkout review just because ordinary Git can still read its log.
    copy_profile("viewing")
    launch("viewing", f"view-ready|manager|show-registered|m-open {REVIEW}|view-reviewed")
    assert screen("view-reviewed")["sha"].endswith(expected[REVIEW]["head"])
    viewed = saved("viewing")
    assert viewed["manager"]["viewing"] == path(REVIEW)
    assert snapshot(root) == changed

    # Editing a previously approved setting must suspend the registered
    # checkout without deleting it. Renewal updates that one entry in place.
    prior = saved("scan")["manager"]["entries"]
    git(root / CUSTOM, "config", "demo.color", COLOR + "red")
    changed = snapshot(root)
    launch("viewing", "suspended|manager|manager-suspended|m-work|still-suspended")
    assert not screen("suspended")["rows"] and not screen("still-suspended")["rows"]
    assert screen("manager-suspended")["mgrMissing"] == [path(REVIEW)]
    assert screen("suspended")["mgrTarget"] == path(MAIN)
    assert screen("suspended")["message"] == MESSAGE and screen("suspended")["files"] == ["draft.txt"]
    for key in ("target", "drafts", "space", "visits"):
        assert saved("viewing")[key] == viewed[key], key
    assert snapshot(root) == changed
    launch("scan", f"renew-start|manager|expired|m-rescan 1|renew-scan|m-scan-review {REVIEW}|"
                   f"renew-alert|m-scan-verify|reconfirm|m-scan-pick {REVIEW}|renew-pick|"
                   "m-register|renewed|m-work|renew-work")
    assert screen("expired")["mgrMissing"] == [path(REVIEW)]
    assert states("renew-scan")[path(REVIEW)]["status"] == "Needs Review"
    assert states("reconfirm")[path(REVIEW)]["status"] == "Reconfirm"
    assert not screen("reconfirm")["scanChecked"] and not screen("reconfirm")["scanCanRegister"]
    assert "0 new" in screen("reconfirm")["scanSummary"]
    assert "1 to reconfirm" in screen("reconfirm")["scanSummary"]
    assert "Reconfirmed 1" in screen("renewed")["mgrStatus"]
    assert not screen("renewed")["mgrMissing"]
    renewed = saved("scan")["manager"]["entries"]
    assert renewed[:-1] == prior[:-1] and len(renewed) == len(prior)
    assert renewed[-1]["reviewProof"] and renewed[-1]["reviewProof"] != prior[-1]["reviewProof"]
    assert identities(saved("scan"))[path(REVIEW)] == reviewed
    assert snapshot(root) == changed
    preserved()

    # Forget from a copy of the closed synthetic profile. Rescan may find
    # this checkout again, but it must not inherit the old approval.
    copy_profile("forget")
    launch("forget", f"forget-start|manager|forget-ready|m-find review/chart|filtered|m-select {REVIEW}|"
                     "chosen|m-forget|confirm|m-confirm|forgotten|m-work|forget-work")
    launch("forget", "forget-restart|manager|remembered-root|m-rescan 1|without-approval|"
                     "m-scan-back|forget-discard|m-work|forget-end")
    assert states("without-approval")[path(REVIEW)]["status"] == "Needs Review"
    assert not screen("without-approval")["scanChecked"]
    assert identities(saved("forget")) == direct
    assert [record["path"] for record in saved("forget")["manager"]["forgotten"]] == [path(REVIEW)]
    assert snapshot(root) == changed
    preserved("forget")

    # A 54-marker search must finish in one step and distinguish genuine
    # failures from the 14 healthy checkouts with common Git preferences.
    existing, arrivals, broken = bulk_fixture(root)
    full = snapshot(root)
    launch("bulk", "fresh|manager|begin|m-add " + ";".join(existing) + "|seeded|m-add routes|"
                   "parent|m-scan|fifty-four|m-scan-all|fourteen|m-register|published|"
                   "m-rescan 1|complete|m-scan-back|dismissed|m-work|done")
    first = screen("fifty-four")
    assert first["scanMarkers"] == first["scanBatch"] == 54
    assert not first["scanPartial"] and not first["scanCanContinue"] and not first["scanRemaining"]
    assert not first["scanChecked"] and not first["scanReviewable"]
    assert all(text in first["scanSummary"] for text in ("14 new", "39 registered", "1 skipped", "54 checked"))
    registered("fifty-four", existing)
    assert set(first["scanNew"]) == set(screen("fourteen")["scanChecked"]) == set(map(path, arrivals))
    for name, registered_names in (("fifty-four", existing), ("complete", existing + arrivals)):
        rows = states(name)
        approved = {key for key, item in rows.items() if item["status"] == "Registered"}
        assert approved == set(map(path, registered_names))
        assert [key for key, item in rows.items() if item["status"] == "Skipped"] == [path(broken)]
        assert "missing" in rows[path(broken)]["detail"].lower()
    registered("published", existing + arrivals)
    assert not screen("complete")["scanNew"] and not screen("complete")["scanCanRegister"]
    assert not screen("done")["mgrTabs"] and not screen("done")["mgrTarget"]
    assert snapshot(root) == full

    for profile in ("direct", "scan", "viewing", "forget", "bulk"):
        assert not (output / profile / "fetch.json").exists()
        assert not (output / profile / "work-run.json").exists()
    assert not (root / (CANARY + ".ran")).exists()
    for evidence in [*screens.glob("*.json"), *output.glob("*/session.json")]:
        contents = evidence.read_text().lower()
        assert all(value not in contents for value in (CANARY, COLOR, "core.fsmonitor", "demo.color")), evidence
    result = dict(direct_matches=len(direct) + 1, checked=54, existing=len(existing), new=len(arrivals),
                  missing=1, approved=len(existing + arrivals), review_cancelled=True, renewed=True,
                  stale_rejections=2, stale_view_blocked=True, overlap=True, pinned_draft=True,
                  forgotten=True, sentinel_executed=False,
                  initial_entries=len(initial), final_entries=len(full), unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified direct and discovered identities, 39 registered + 14 new + 1 missing, "
          "explicit review, cancellation, config drift and preserved work.")


if __name__ == "__main__":
    run(qa_output())
