"""Check Manager Branches grants through the packaged private pipe, without a GUI."""

from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from verify_reader import fingerprint, practice
import organizer


def verify():
    base = practice.dogfood_root()
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix="branch-worker-", dir=base))
    home = run / "home"
    home.mkdir(mode=0o700)
    env = practice.isolated(home)
    env.pop("GIT_CONFIG_GLOBAL")
    env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
               GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
    counts = dict(snapshots=0, denied=0, unchanged=0, unknown=0)

    def example():
        # Never reuse a manual example or infer a folder from an active session.
        launch = dict(env, SUPER_GIT_DOGFOOD_ROOT=str(run), PATH=os.environ["PATH"])
        process = subprocess.run([HERE.parent / "ManagerBranches.command", "--check", "--fresh", "--setup-only"],
                                 cwd=home, env=launch, stdin=subprocess.DEVNULL, capture_output=True, timeout=120)
        assert process.returncode == 0, "Private branch fixture setup failed."
        profile = Path(process.stdout.decode("utf-8").rstrip("\n"))
        assert profile.name == "profile" and profile.parent.name.startswith("practice-check-")
        assert profile.parent.parent == run / "branch-manager/organizer/v1"
        organizer.private(profile)
        repos = profile.parent / "repos"
        assert organizer.digest(repos) == (profile.parent / "examples.sha256").read_text(encoding="ascii")
        return repos

    @contextmanager
    def unchanged(root):
        before = fingerprint(root.parent)
        try:
            yield
        finally:
            assert before == fingerprint(root.parent), "A worker changed the synthetic example."
            counts["unchanged"] += 1

    def worker(source, operation):
        process = subprocess.run([organizer.BRANCH_APP, "--worker"], cwd=home, env=env,
                                 input=json.dumps([source, operation]).encode(), capture_output=True, timeout=45)
        assert process.returncode == 0 and not process.stderr
        return json.loads(process.stdout)

    def family(root, direction):
        response = worker({"Folder": str(root / direction / "Garden")}, {"Family": {"boundary": str(root)}})
        assert set(response) == {"Ok"}
        entries = response["Ok"]
        assert entries[0]["main"] and len(entries) == (3 if direction == "north" else 2)
        return entries

    def inspect(source, members, base=None, *, deny=False):
        reply = worker(source, {"Branches": dict(members=members, base=base)})
        if deny:
            # Invalid JSON, a failed process or an empty snapshot is not a refusal.
            assert set(reply) == {"Err"} and reply["Err"].startswith("Unavailable.")
            assert "/" not in reply["Err"] and run.name not in reply["Err"]
            counts["denied"] += 1
            return
        assert set(reply) == {"Ok"}
        counts["snapshots"] += 1
        return reply["Ok"]

    def grant(root, checkout):
        return {"Member": dict(id=1, checkout=checkout, boundary=str(root) if root else None)}

    root = example()
    with unchanged(root):
        north = family(root, "north")
        south = family(root, "south")
        main, first, second = sorted(north, key=lambda c: c["branch"])
        source = grant(root, first)
        initial = inspect(source, north)
        rows = {r["branch"]: r for r in initial["rows"]}
        assert len(rows) == len(initial["rows"]) == 128
        assert initial["base"] == "main" and initial["baseSha"] == rows["main"]["sha"]
        assert rows["review-1"]["status"] == "dirty" and rows["review-2"]["locked"]
        assert rows["main"]["status"] == rows["review-2"]["status"] == "clean"
        assert rows["route/120"]["merged"] is False
        tip = rows["route/120"]["sha"]
        changed = inspect(source, north[::-1], ["route/120", tip])
        assert changed["base"] == "route/120" and changed["baseSha"] == tip
        assert [dict(r, merged=None) for r in changed["rows"]] == [
            dict(r, merged=None) for r in initial["rows"]]
        assert sum(r["merged"] is True for r in changed["rows"]) == 123

        other = inspect(grant(root, south[0]), south)
        for base in (["main", other["baseSha"]], ["main", tip], ["route/120", tip[:12]],
                     ["missing", tip], ["origin/main", initial["baseSha"]]):
            inspect(source, north, base, deny=True)
        for wrong in ({"Folder": main["path"]}, grant(None, first), grant(root.parent, first),
                      grant(root / "north", first), grant(root, south[0])):
            inspect(wrong, north, deny=True)
        for incomplete in ([first, second], [main, first], [main, first, first], [main, first, south[1]]):
            inspect(source, incomplete, deny=True)
        for field in ("identity", "instance", "member_id", "git_dir"):
            stale = dict(second, **{field: south[1][field]})
            inspect(source, [main, first, stale], deny=True)

        # Use a real scoped approval before checking a changed proof. A
        # direct-only success would not exercise discovery revalidation.
        batch = worker({"Folder": str(root)}, {"Scan": dict(prior=None, expected=None)})["Ok"]
        scoped, = [c for c in batch["entries"] if c["path"] == main["path"]]
        assert inspect(source, [scoped, first, second]) == initial
        scope = scoped["scope"]
        for wrong in (dict(scope, proof=scope["proof"] + "0"), dict(scope, root=str(root.parent))):
            inspect(source, [dict(scoped, scope=wrong), first, second], deny=True)

    # All drift is isolated in a second freshly generated example. Preserve
    # each original file and directory, including its inode, for comparison.
    drift = example()
    assert drift != root
    saved = drift.parent / "originals"
    saved.mkdir(mode=0o700)
    with unchanged(drift):
        original = family(drift, "south")
        old = inspect(grant(drift, original[0]), original)
    tree = drift / "south/Garden"
    tree.rename(saved / "Garden")
    shutil.copytree(saved / "Garden", tree, symlinks=True)
    with unchanged(drift):
        inspect(grant(drift, original[0]), original, deny=True)
        current = family(drift, "south")
        assert current[0]["instance"] != original[0]["instance"]
        assert inspect(grant(drift, current[0]), current) == old

    linked = current[1]
    admin = Path(linked["git_dir"])
    assert admin.parent == tree / ".git/worktrees" and linked["path"] == str(drift / "south/Third")
    head = admin / "HEAD"
    assert head.read_bytes() == b"ref: refs/heads/review-3\n"
    head.rename(saved / "HEAD")
    head.write_bytes((old["baseSha"] + "\n").encode("ascii"))
    with unchanged(drift):
        inspect(grant(drift, linked), current, deny=True)
        detached = family(drift, "south")
        selected = grant(drift, detached[1])
        report = inspect(selected, detached)
        row, = [r for r in report["rows"] if r["path"] == linked["path"]]
        assert not row["branch"] and row["merged"] is None and row["sha"] == old["baseSha"]
        assert row["status"] == "clean"
        inspect(selected, detached, ["", row["sha"]], deny=True)

    # A failed status proof must never turn the detached checkout clean.
    index = admin / "index"
    index.rename(saved / "index")
    data = bytearray((saved / "index").read_bytes())
    data[-1] ^= 1
    index.write_bytes(data)
    with unchanged(drift):
        report = inspect(selected, detached)
        row, = [r for r in report["rows"] if r["path"] == linked["path"]]
        assert row["status"] == "unknown"
        counts["unknown"] += 1

    # Both endpoints agree, but the new return pointer leaves the approved
    # root. The remaining main selection cannot grant the moved endpoint.
    outside = saved / "Third"
    (drift / "south/Third").rename(outside)
    pointer = admin / "gitdir"
    pointer.rename(saved / "gitdir")
    pointer.write_bytes(os.fsencode(outside / ".git") + b"\n")
    with unchanged(drift):
        inspect(grant(drift, detached[0]), detached, deny=True)
        refusal = worker({"Folder": str(tree)}, {"Family": {"boundary": str(drift)}})
        assert set(refusal) == {"Err"} and run.name not in refusal["Err"]
        counts["denied"] += 1
    assert organizer.digest(root) == (root.parent / "examples.sha256").read_text(encoding="ascii")
    print(json.dumps(counts, sort_keys=True))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 1 or sys.platform != "darwin" or not organizer.BRANCH_APP.is_file():
        raise SystemExit("Use Python with assertions and the packaged macOS Manager Branches app.")
    os.umask(0o077)
    verify()
