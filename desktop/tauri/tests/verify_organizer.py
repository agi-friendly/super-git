"""Exercise ManagerPractice's hidden native window on a fresh external profile.

Run python3 -I -B desktop/tauri/tests/verify_organizer.py after packaging.
Only the trusted fixture builder supplies paths to Git. The webview report
contains ordered IDs and observed commits, never checkout paths.
"""

from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unicodedata

TAURI = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TAURI))
import organizer
import practice


def launch(env, *args):
    if practice.WINDOWS:
        command = [env["COMSPEC"], "/d", "/c", "ManagerPractice.cmd"]
    else:
        name = "SpaceManager.command" if "--selected-files" in sys.argv else "ManagerPractice.command"
        command = [TAURI / ("ManagerBranches.command" if "--branches" in sys.argv else name)]
    return subprocess.run([*command, "--check", *args], cwd=TAURI, env=env, stdin=subprocess.DEVNULL,
                          capture_output=True, timeout=210)


def split_oracle(tree, git, env):
    # Read fixed fixture objects directly. Distinct lines let us recover both
    # gutters without duplicating the webview's hunk-counter algorithm.
    env = dict(env, LC_ALL="C")

    def read(*args):
        return subprocess.check_output([git, "-c", "core.quotePath=true", "-c", "core.precomposeUnicode=false",
                                        *args], env=env, cwd=tree, timeout=30)

    path = "정원 산책로.txt"

    def numbers(revision):
        lines = read("cat-file", "blob", revision + ":" + path).split(b"\n")
        assert len(set(lines)) == len(lines) and lines[-1] and all(line.endswith(b"\r") for line in lines[:-1])
        return {line: i for i, line in enumerate(lines, 1)}

    commit, first, second = read("rev-list", "--parents", "-1", "refs/heads/split-inspection").decode().split()
    assert first != second
    after = numbers(commit)
    comparisons = []
    for parent in (first, second):
        before = numbers(parent)
        patch = read("diff", "--no-ext-diff", "--no-textconv", "--no-color", "--full-index",
                     "--unified=3", parent, commit, "--", path)
        assert patch.count(b"\n@@ ") == 2 and patch.count(b"\\ No newline at end of file\n") == 2
        rows = []
        for hunk in patch.split(b"\n@@ ")[1:]:
            for row in hunk.split(b"\n")[1:]:
                if row[:1] in (b" ", b"-", b"+"):
                    rows.append([None if row.startswith(b"+") else before[row[1:]],
                                 None if row.startswith(b"-") else after[row[1:]]])
        comparisons.append(dict(parent=parent, numbers=rows, bytes=len(patch),
                                sha256=hashlib.sha256(patch).hexdigest()))
    return dict(commit=commit, comparisons=comparisons)


def oracle(profile, home):
    env = practice.isolated(home)
    git = practice.git_executable(env["PATH"])

    def read(path, *args):
        return subprocess.check_output([git, *args], cwd=path, env=env, timeout=30).decode().strip()

    def context(tree, commit, base, *paths):
        # Ask Git about only the fixture's chosen paths. Never pass renderer
        # output back to Git or infer a merge parent from the preview.
        fields = read(tree, "diff-tree", "--name-status", "--no-commit-id", "--no-renames",
                      "-r", "-z", base or "--root", commit, "--", *paths).split("\0")
        assert len(fields) == 2 * len(paths) + 1 and fields[-1] == ""
        assert fields[1::2] == list(paths)
        files = [{"status": status, "path": path} for status, path in zip(fields[:-1:2], paths)]
        return {"commit": commit, "base": base, "files": files}

    trees = organizer.members(profile)
    branches = [read(tree, "symbolic-ref", "--short", "HEAD") for tree in trees]
    assert branches == ["main", "main", "main", "review-1", "review-2", "review-3"]
    heads = [read(tree, "rev-parse", "HEAD") for tree in trees]
    assert heads[0] == practice.HEADS["Map 1k"]
    # The working tree table labels committer time, not author time. Map
    # deliberately differs by one second. Keep raw titles out of evidence.
    details = []
    if "--selected-files" not in sys.argv and "--branches" not in sys.argv:
        subjects = ["[001000] Map 1k · Adjust the west shore route 37", "Start the garden"]
        for tree, head, branch in zip(trees, heads, branches):
            stamp, title = read(tree, "log", "-1", "--format=%ct%x00%s", "HEAD").split("\0")
            utc = datetime.fromtimestamp(int(stamp), timezone.utc).strftime("%Y-%m-%d %H:%M:%S")
            details.append(dict(checked=True, sha=head, branch=branch, utc=utc, subjectIndex=subjects.index(title)))
    # Exercise a mixed file so an unnoticed index refresh or write is observable.
    assert read(trees[0], "show", "HEAD:map.txt") == "journey"
    assert read(trees[0], "show", ":map.txt") == "Staged trail"
    assert (trees[0] / "map.txt").read_text(encoding="utf-8").strip() == "Working trail"
    # Consecutive rows in topological order need not be parent and child.
    second, anchor = read(trees[0], "rev-list", "--topo-order", "--skip=994", "--max-count=2", "HEAD").splitlines()
    assert len(anchor) == len(second) == 40 and anchor != heads[0] and second != anchor
    stats = None
    if sys.platform == "darwin":
        tip = read(trees[1], "rev-parse", "refs/heads/file-statistics")
        command = ["diff-tree", "--numstat", "-z", "-r", "--no-commit-id",
                   "--find-renames=100%", tip + "^", tip]
        fields = iter(read(trees[1], *command).removesuffix("\0").split("\0"))
        expected = {}
        for record in fields:
            added, removed, path = record.split("\t", 2)
            if not path:
                path = next(fields) + " → " + next(fields)
            assert path not in expected
            expected[path] = ["—" if x == "-" else x for x in (added, removed)]
        stats = tip, expected
    boundary = read(trees[0], "rev-list", "--topo-order", "--skip=99", "--max-count=2", "HEAD").splitlines()
    assert len(boundary) == 2 and heads[3] == heads[4]
    contexts = []
    split = None
    if "--selected-files" not in sys.argv and "--branches" not in sys.argv:
        split = split_oracle(trees[1], git, env)
        root, = read(trees[0], "rev-list", "--max-parents=0", "HEAD").splitlines()
        contexts.append(context(trees[0], root, None, "map.txt"))
        if stats:
            merge, first, other_parent = read(trees[1], "rev-list", "--parents", "-1", tip + "^1").split()
            assert first != other_parent
            contexts.append(context(trees[1], tip, merge, "docs/guide.txt", "src/guide.txt", "안내.txt"))
            contexts.append(context(trees[1], merge, first, "east.txt"))
    return branches, heads, anchor, stats, boundary, contexts, second, details, split


def check_report(proc, restart, expected):
    assert proc.stdout.strip(), ("Missing ManagerPractice report", proc.returncode)
    data = json.loads(proc.stdout)
    report = data["primary"]
    assert proc.returncode == 0 and data["ok"] is True and report["ok"] is True, report.get("reason")
    assert data["secondary"] is None and report["restart"] is restart
    assert ("branches" in report) == ("--branches" in sys.argv)
    assert report["roots"] == (0 if practice.WINDOWS else 1)
    assert report["tracking"] is (sys.platform == "darwin")
    assert report["preview"] is (sys.platform == "darwin")
    assert report["refs"] and report["overview"] and report["tabChooser"]
    assert report["columns"] and report["drafts"]
    assert report["linked"] and report["combined"] and report["signals"]
    assert report["checkpoint"] is (sys.platform == "darwin")
    assert report["revision"] is True and report["changes"] is (sys.platform == "darwin")
    assert report["patchPreview"] is (sys.platform == "darwin")
    assert report["selectedFiles"] is ("--selected-files" in sys.argv)
    ids = report["ids"]
    assert len(ids) == len(set(ids)) == 6
    atlas, north, south, one, two, three = ids
    assert report["tabs"] == [atlas, north, south, one, three, two]
    assert report["spaces"] == [[three, one], report["tabs"]]
    assert report["viewing"] == atlas == report["target"]
    branches, heads, anchor, stats, boundary, contexts, _, details, split = expected
    if details:
        # Previous reading hints and the other saved tabs must not supply
        # a checked branch, SHA, subject or time across process restarts.
        observed = [dict(row, id=repo) if not restart or repo == atlas else dict(id=repo, checked=False)
                    for repo, row in zip(ids, details)]
        assert report["worktreeHeads"] == observed
        assert report["refreshedHeads"] == (heads if restart else None)
    else:
        assert report["worktreeHeads"] is None
    comparison = report["splitInspection"]
    if split and not restart:
        assert comparison["commit"] == split["commit"] and len(comparison["comparisons"]) == 2
        for observed, edge in zip(comparison["comparisons"], split["comparisons"]):
            assert observed["parent"] == edge["parent"] and observed["numbers"] == edge["numbers"]
            assert observed["bytes"] == edge["bytes"]
            if observed["sha256"] is not None:
                assert observed["sha256"] == edge["sha256"]
    else:
        assert comparison is None
    # Restart revisits root Details but does not repeat the statistics tour.
    previews = contexts[:1] if restart else contexts
    assert isinstance(report["contexts"], list) and len(report["contexts"]) == len(previews)
    for preview in previews:
        assert preview in report["contexts"]
    assert report["combinedHeads"] == {
        "viewer": one, "viewerHead": heads[3], "target": atlas, "boundary": boundary,
    }
    assert report["linkedHeads"] == (None if restart else [
        {"checkout": two, "sha": heads[4]}, {"checkout": one, "sha": heads[3]},
    ])
    if stats and not restart:
        observed = report["fileStatistics"]
        assert observed["commit"] == stats[0] and observed["localReads"] == 0
        assert observed["tableReads"] == 1 and observed["sortReads"] == 0
        assert observed["staleDenied"] and observed["cancelled"] and observed["parentReads"] == 2
        assert len(observed["observed"]) == len(stats[1])
        assert {row[0]: row[2:] for row in observed["observed"]} == stats[1]
        assert observed["tour"] is report["selectedFiles"]
        lower = observed["following"]
        if report["selectedFiles"]:
            assert lower["reads"] == 1 and lower["explicitMerge"] and lower["noMulti"]
            # The fixture contains one exact move with two visible endpoints.
            paths = dict(stats[1])
            moved = paths.pop("old.txt → new.txt")
            paths.update({"old.txt": moved, "new.txt": moved})
            assert len(lower["observed"]) == len(paths)
            assert {row[0]: row[2:] for row in lower["observed"]} == paths
        else:
            assert lower is None
    else:
        assert report["fileStatistics"] is None
    if not restart:
        assert [row["id"] for row in report["opened"]] == ids
        assert [row["branch"] for row in report["opened"]] == branches
        assert [row["head"] for row in report["opened"]] == heads
    reading = report["reading"]
    assert reading["sha"] == anchor and 900 <= reading["first"] <= 995
    assert 0 <= reading["pixel"] < 30
    return report


def check_saved(state, report):
    # Check the persisted lists independently. A renderer can show a correct
    # in-memory layout while saving a different list or losing an old anchor.
    saved = json.loads(state.read_bytes())
    for field in ("tabs", "target", "viewing"):
        assert saved[field] == report[field], field
    assert saved.get("columns") is None
    tracked = saved["members"][saved["viewing"]].get("tracking")
    if report["tracking"]:
        assert len(tracked["parents"]) == 1 and len(tracked["registered"]) == 1
    else:
        assert tracked is None
    draft, = saved["drafts"]["records"]
    assert draft["target"] == saved["target"]
    sample = "  길 안내\n<draft> · " + unicodedata.normalize("NFD", "한글") + "\n"
    assert draft["message"] == sample and draft["basis"]["head"] == practice.HEADS["Map 1k"]
    linked = saved["linked"]
    group, = linked["groups"]
    assert linked["pending"] is None and len(group["members"]) == 2
    by_repo = {member["repo"]: member["sha"] for member in group["members"]}
    assert by_repo[report["viewing"]] == report["reading"]["sha"]
    assert set(by_repo) == {report["ids"][0], report["ids"][3]}
    if report["checkpoint"]:
        record, = saved["checkpoints"]["entries"]
        root, = record["stamp"]["roots"]
        assert root["tip"] == practice.HEADS["Map 1k"] and root["name"] == "HEAD"
    else:
        assert "checkpoints" not in saved
    pair, day = saved["spaces"]
    assert [pair["members"], day["members"]] == report["spaces"]
    assert saved["active"] == day["id"] and pair["id"] != day["id"]
    assert pair["lastViewed"] == pair["members"][1] and day["lastViewed"] == saved["viewing"]
    reading = saved["members"][saved["viewing"]]["reading"]
    positions = saved["members"][saved["viewing"]]["other_scopes"]
    assert any(p["scope"] == "refs/remotes/origin/main" and p["sha"] != reading["sha"] for p in positions)
    assert reading["offset"] == 995 and reading["sha"] == report["reading"]["sha"]
    assert reading["scope"] == "HEAD" and reading["first"] == report["reading"]["first"]


def check_draft_pin(saved, report, heads, original_draft):
    # Two siblings share the same Git commit. Only review-1 was chosen,
    # and its reference belongs to the saved Map draft outside those tabs.
    book = saved["bookmarks"]["data"]
    draft, = saved["drafts"]["records"]
    if report["restart"]:
        assert draft == original_draft
        assert book["pin_revision"] == 2 and book.get("pins", []) == []
        return
    pin, = book["pins"]
    assert book["pin_revision"] == 1 and pin["target"] == report["target"] == draft["target"]
    assert pin["owner"] and pin["owner"] == draft["reference_id"]
    assert pin["binding"] == book["marks"][0]["key"]["binding"]
    mark = pin["mark"]
    assert mark["status"] == "saved" and mark["id"] not in {row["id"] for row in book["marks"]}
    # The earlier bookmark test selected a seven-day default. The reference
    # still has its own initial 24-hour deadline.
    assert mark["expires"] - mark["created"] == 86_400_000
    assert mark["created"] <= book["high_water_ms"] < mark["expires"]
    key = mark["key"]
    assert key["repo"] == report["ids"][3] != pin["target"]
    assert key["binding"] != pin["binding"] and key["sha"] == heads[3] == heads[4]
    assert key["scope"] == "HEAD" and key["branch"] == "review-1"


def check_rejection(env, state):
    # Keep the valid profile for inspection. Only the disposable QA session
    # gets an invalid document, and a failed launch must not replace it.
    backup = state.with_suffix(".saved")
    state.rename(backup)
    invalid = b'{"version":1,"members":['
    try:
        with state.open("xb") as stream:
            stream.write(invalid)
        refused = launch(env)
        assert refused.returncode != 0 and not refused.stdout.strip()
        assert b"Cannot open the local workspace profile." in refused.stderr
        assert state.read_bytes() == invalid
    finally:
        backup.replace(state)


def verify():
    root = practice.dogfood_root()
    root.mkdir(parents=True, mode=0o700, exist_ok=True)
    base = Path(tempfile.mkdtemp(dir=root, prefix="organizer-check-"))
    home = base / "home"
    home.mkdir()
    env = practice.isolated(home)
    # The launch scripts also need the system shell and Python. The launcher
    # narrows PATH again for every Git and native app subprocess.
    env.update(PATH=os.environ["PATH"], SUPER_GIT_DOGFOOD_ROOT=str(base))
    setup = launch(env, "--setup-only")
    assert setup.returncode == 0
    profile = practice.external_path(Path(setup.stdout.decode().strip()))
    assert profile.is_relative_to(base) and profile.name == "profile"
    state = profile / "workspace.json"
    assert not state.exists()
    repos = profile.parent / "repos"
    before = organizer.digest(repos)
    # Include the real index time, which Git can alter even if a subsequent
    # command restores identical bytes. Only the disposable shadow may move.
    index = repos / "Map 1k" / ".git" / "index"
    initial_stat = index.stat()
    def same_index():
        info = index.stat()
        return (info.st_dev, info.st_ino, info.st_mtime_ns) == (
            initial_stat.st_dev, initial_stat.st_ino, initial_stat.st_mtime_ns)

    expected = oracle(profile, home)
    reports = []
    original_bookmark = None
    original_draft = None
    flags = ["--timing"] if sys.argv[1:] == ["--timing"] else []
    for restart in (False, True):
        # The setup and corrupt-profile control stay unchanged. Make the
        # trace discoverable even if the app never publishes its report.
        proc = launch(env, *flags)
        if flags:
            import manager_timing
            traces = list(profile.parent.parent.glob("manager-timing-*.jsonl"))
            assert len(traces) == 1 + int(restart)
            for trace in traces:
                if not manager_timing.summary(trace)["reported_ok"]:
                    print("Incomplete Manager check", base.name, trace.name, file=sys.stderr)
        reports.append(check_report(proc, restart, expected))
        if flags:
            assert all(manager_timing.summary(trace)["reported_ok"] for trace in traces)
        assert state.is_file() and organizer.digest(repos) == before and same_index()
        check_saved(state, reports[-1])
        # Compare the actual native record with the independent Git anchor.
        # A restart, a second save, and a visit cannot reset its deadline.
        persisted = json.loads(state.read_bytes())
        if "--selected-files" in sys.argv or "--branches" in sys.argv:
            assert reports[-1]["bookmark"] is None and "bookmarks" not in persisted
            assert "reference_id" not in persisted["drafts"]["records"][0]
        else:
            section = persisted["bookmarks"]
            assert section["version"] == 3
            check_draft_pin(persisted, reports[-1], expected[1], original_draft)
            book = section["data"]
            assert book["default_duration"] == "7d"
            permanent, mark = book["marks"]
            assert permanent["status"] == "saved" and permanent["duration"] == "forever"
            assert permanent["expires"] is None and permanent["id"] != mark["id"]
            assert permanent["key"]["sha"] == expected[6] != expected[2]
            assert permanent["key"]["binding"] == mark["key"]["binding"]
            assert "duration" not in mark
            assert mark["status"] == "saved" and mark["expires"] - mark["created"] == 86_400_000
            assert mark["created"] <= book["high_water_ms"] < mark["expires"]
            key = mark["key"]
            assert key["sha"] == expected[2] and key["repo"] == reports[-1]["viewing"]
            assert key["scope"] == "HEAD" and key["branch"] == "main"
            assert reports[-1]["bookmark"] == {
                "id": mark["id"], "sha": key["sha"], "permanent": permanent["id"],
            }
            if restart:
                assert book["marks"] == original_bookmark and book["revision"] == 8
            else:
                assert book["revision"] == 6
                original_bookmark = book["marks"]
                original_draft, = persisted["drafts"]["records"]
    first, restored = reports
    for field in ("ids", "tabs", "spaces", "target", "viewing", "reading"):
        assert first[field] == restored[field], field
    check_rejection(env, state)
    assert organizer.digest(repos) == before
    evidence = {"runs": reports, "unchanged": before, "indexUnchanged": same_index(), "invalidProfileRejected": True}
    with (base / "evidence.json").open("x", encoding="utf-8") as stream:
        json.dump(evidence, stream, indent=2)
    print(f"ManagerPractice verified six checkouts, two spaces, restart and profile refusal. Evidence: {base}")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O so all assertions are checked.")
    if sys.argv[1:] not in ([], ["--timing"]):
        if sys.argv[1:] not in (["--selected-files"], ["--branches"]) or sys.platform != "darwin":
            raise SystemExit("Choose the standard timing check or a separate macOS trial.")
    os.umask(0o077)
    verify()
