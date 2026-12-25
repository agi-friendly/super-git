"""Check selected staging and partial local commits using the bundled helpers."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
import time

from fixture import git
from verify_commit import commit_input, execute, init_repo, invoke, snapshot


STAGE = "desktop-stage"
COMMIT = "desktop-commit"
LITERAL = "route [1].md"
DECOY = "route 1.md"
DELETE = "old stop.md"
NEW = "night bus.md"
MIXED = "guide.md"
REPLACE = "schedule.md"
ADDED = "bridge.md"
UNRELATED = "queue.md"


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    main, target, sibling, other = (root / name for name in ("city", "City Review", "notes", "other"))
    for repo in (main, other):
        init_repo(repo)
        for name in (LITERAL, DECOY, DELETE, MIXED, REPLACE, UNRELATED):
            (repo / name).write_text(f"Base for {name}\n")
        git(repo, "add", "-A")
        git(repo, "commit", "-qm", "Map the city")
    git(main, "worktree", "add", "-q", "-b", "review", str(target))
    git(main, "worktree", "add", "-q", "-b", "notes", str(sibling))

    # Deliberately repeat the same HEAD, paths and content across all four
    # checkouts. The pinned target must be identified independently of them.
    trees = [main, target, sibling, other]
    for tree in trees:
        for name in (MIXED, REPLACE, ADDED, UNRELATED):
            (tree / name).write_text(f"Indexed {name}\n")
        git(tree, "add", "--", MIXED, REPLACE, ADDED, UNRELATED)
        for name in (MIXED, REPLACE, ADDED, LITERAL, DECOY, NEW, "personal.md"):
            (tree / name).write_text(f"Working {name}\n")
        (tree / DELETE).unlink()
    return trees


def entries(tree, commit=None):
    # Compare every path, mode and blob without writing a tree to the fixture.
    raw = (git(tree, "ls-tree", "-rz", commit) if commit
           else git(tree, "ls-files", "--stage", "-z"))
    result = {}
    for record in raw.decode().split("\0"):
        if not record:
            continue
        meta, path = record.split("\t", 1)
        mode, middle, last = meta.split()
        assert path not in result
        result[path] = (mode, last if commit else middle)
    return result


def staged(tree):
    paths = git(tree, "diff", "--cached", "--name-only", "--no-renames", "-z")
    return sorted(p.decode() for p in paths.split(b"\0") if p)


def draft(tree, tool, paths):
    data = commit_input(tree)
    data["selected"] = paths
    if tool == STAGE:
        del data["message"]
    else:
        data["scope"] = "selected"
    return data


class Checks:
    def __init__(self, root):
        self.trees = create(root)
        self.home = root / ".home"
        self.denied = []

    def unchanged(self, tool, request, label):
        before = snapshot(self.trees)
        reply = invoke(self.home, tool, request)
        assert snapshot(self.trees) == before, f"{tool} {label} modified a checkout"
        return reply

    def reject(self, tool, request, label):
        result = self.unchanged(tool, request, label)
        assert not result["ok"], f"{tool} accepted {label}"
        self.denied.append(f"{tool}: {label}")

    def preview(self, tool, data, blocked=None):
        request = {"action": "preview", "input": data}
        response = self.unchanged(tool, request, "preview")
        if blocked:
            if response["ok"]:
                plan = response["data"]
                assert plan["review"]["blockers"], f"{tool} allowed {blocked}"
                self.reject(tool, execute(data, plan["plan_id"]), blocked)
            else:
                self.denied.append(f"{tool}: {blocked}")
            return
        assert response["ok"], response
        plan = response["data"]
        assert not plan["review"]["blockers"], plan["review"]["blockers"]
        approved = execute(data, plan["plan_id"])
        if tool == STAGE and plan["review"]["overwrites"]:
            approved["replace_staged"] = True
        return approved, plan["review"]


def stage(checks, target, selected, overwrites):
    # Even unreachable tree and blob objects belong in the private preview.
    objects = ("cat-file", "--batch-all-objects", "--batch-check=%(objectname)")
    before_objects = git(target, *objects)
    request, review = checks.preview(STAGE, draft(target, STAGE, selected))
    assert git(target, *objects) == before_objects
    assert sorted(review["paths"]) == sorted(selected)
    assert sorted(review["overwrites"]) == sorted(overwrites)
    if overwrites:
        missing = request.copy()
        del missing["replace_staged"]
        checks.reject(STAGE, missing, "replacement permission missing")
        checks.reject(STAGE, dict(request, replace_staged=False), "replacement permission denied")
    assert sorted(review["remaining_staged"]) == sorted(set(staged(target)) - set(selected))
    assert "Working route 1.md" not in review["patch"]
    assert "Indexed queue.md" not in review["patch"]
    expected = entries(target)
    for path in selected:
        if path == DELETE:
            assert "Base for old stop.md" in review["patch"]
            del expected[path]
        else:
            assert f"Working {path}" in review["patch"]
            expected[path] = ("100644", git(target, "hash-object", "--", path).decode().strip())
    before = snapshot(checks.trees)
    admin = Path(request["input"]["git_dir"])
    old_index = (admin / "index").read_bytes()
    receipts = admin / "super-git-stage"
    existing = set(receipts.glob("*.json"))
    # Two confirmations arriving together may install this selection once.
    with ThreadPoolExecutor(max_workers=2) as pool:
        calls = [pool.submit(invoke, checks.home, STAGE, request) for _ in range(2)]
        replies = [call.result() for call in calls]
    successes = [reply for reply in replies if reply["ok"]]
    assert len(successes) == 1, replies
    checks.denied.append("desktop-stage: concurrent replay")
    result = successes[0]
    assert sorted(result["data"]["paths"]) == sorted(selected)
    assert result["data"]["plan_id"] == request["plan_id"]
    assert entries(target) == expected
    # Reading every staged blob independently detects a dangling object
    # reference after the helper has discarded its temporary object store.
    for name in set(selected) - {DELETE}:
        assert git(target, "cat-file", "blob", expected[name][1]) == (target / name).read_bytes()
    after = snapshot(checks.trees)
    assert result["data"]["previous_index"] == before[target.name]["index"]
    assert result["data"]["staged_index"] == after[target.name]["index"]
    assert not (receipts / "pending.json").exists()
    completed, = set(receipts.glob("*.json")) - existing
    record = json.loads(completed.read_text())
    assert record["receipt"] == result["data"]
    assert (receipts / record["backup"]).read_bytes() == old_index
    for key in ("index", "staged"):
        assert before[target.name].pop(key) != after[target.name].pop(key)
    assert before == after
    checks.reject(STAGE, request, "already staged replay")


def commit(checks, target, selected, version):
    data = draft(target, COMMIT, selected)
    request, review = checks.preview(COMMIT, data)
    remaining = sorted(set(staged(target)) - set(selected))
    assert sorted(review["remaining_staged"]) == remaining
    assert sorted(review["staged_paths"]) == sorted(selected)
    assert version in review["staged_diff"]
    assert "Indexed queue.md" not in review["staged_diff"]
    if MIXED in selected:
        assert "Working guide.md" not in review["staged_diff"]
    expected = entries(target, data["head"])
    index = entries(target)
    for path in selected:
        if path in index:
            expected[path] = index[path]
        else:
            del expected[path]
    before = snapshot(checks.trees)
    result = invoke(checks.home, COMMIT, request)
    assert result["ok"], result
    oid = result["data"]["commit"]
    assert git(target, "rev-parse", "HEAD").decode().strip() == oid
    assert git(target, "show", "-s", "--format=%P", oid).decode().strip() == data["head"]
    assert entries(target, oid) == expected
    assert staged(target) == remaining

    # The shared ref changes in every sibling's view. Only that ref may move.
    for tree in checks.trees[:3]:
        state = before[tree.name]
        old = f"refs/heads/review {data['head']} "
        assert state["refs"].count(old) == 1
        state["refs"] = state["refs"].replace(old, f"refs/heads/review {oid} ")
    assert snapshot(checks.trees) == before
    checks.reject(COMMIT, request, "already committed replay")
    return {"commit": oid, "parent": data["head"], "included": selected, "remaining": remaining}


def check_drift(checks, tree, sibling):
    for tool, folder in ((STAGE, "super-git-stage"), (COMMIT, "super-git-commits")):
        data = draft(tree, tool, [MIXED])
        request, _ = checks.preview(tool, data)
        missing = request.copy()
        del missing["confirmed"]
        checks.reject(tool, missing, "missing confirmation")
        checks.reject(tool, dict(request, input=dict(data, selected=[REPLACE])), "selection changed")
        checks.reject(tool, dict(request, input=draft(sibling, tool, [MIXED])), "other checkout")
        if tool == COMMIT:
            full = data.copy()
            del full["scope"]
            checks.preview(tool, full, "partial selection in legacy mode")
            checks.reject(tool, dict(request, input=full), "removed selected scope")
        else:
            checks.preview(tool, dict(data, selected=["*.md"]), "wildcard instead of exact path")
            checks.preview(tool, dict(data, selected=["../guide.md"]), "outside worktree")
        pending = Path(data["git_dir"]) / folder / "pending.json"
        pending.parent.mkdir(exist_ok=True)
        assert not pending.exists()
        pending.write_bytes(b"{}")
        checks.reject(tool, request, "uncertain prior outcome")
        assert pending.read_bytes() == b"{}"
        pending.unlink()

    def plans():
        return [(tool, checks.preview(tool, draft(tree, tool, [MIXED]))[0])
                for tool in (STAGE, COMMIT)]

    def refuse(stale, reason):
        for tool, request in stale:
            checks.reject(tool, request, reason)

    status = git(tree, "status", "--porcelain=v1", "-z")
    stale = plans()
    (tree / MIXED).write_text("Edited since preview\n")
    assert git(tree, "status", "--porcelain=v1", "-z") == status
    refuse(stale, "working bytes changed with same status")
    stale = plans()
    (tree / UNRELATED).write_text("New index version\n")
    git(tree, "add", "--", UNRELATED)
    assert git(tree, "status", "--porcelain=v1", "-z") == status
    refuse(stale, "unselected index bytes changed with same status")
    stale = plans()
    git(tree, "branch", "alternate")
    git(tree, "symbolic-ref", "HEAD", "refs/heads/alternate")
    refuse(stale, "branch changed at same parent")
    stale = plans()
    parent = git(tree, "rev-parse", "HEAD").decode().strip()
    new = git(tree, "commit-tree", "HEAD^{tree}", "-p", parent, "-m", "Concurrent work")
    git(tree, "update-ref", "HEAD", new.decode().strip(), parent)
    refuse(stale, "HEAD moved")


def check_late_edit(checks, tree, tool):
    # Hold the publication point open so the edit lands during execution,
    # after the initial approval, but before the ref can possibly move.
    git(tree, "config", "core.filesRefLockTimeout", "5000")
    data = draft(tree, tool, [MIXED])
    request, _ = checks.preview(tool, data)
    admin = Path(data["git_dir"])
    gate = admin / ("index.lock" if tool == STAGE else "super-git-commits/pending.json")
    branch_lock = checks.trees[0] / ".git" / "refs" / "heads" / "notes.lock"
    assert not gate.exists() and not branch_lock.exists()
    branch_lock.write_bytes(b"occupied")
    before = snapshot(checks.trees)
    with ThreadPoolExecutor(max_workers=1) as pool:
        future = pool.submit(invoke, checks.home, tool, request)
        until = time.monotonic() + 10
        while not gate.exists() and not future.done() and time.monotonic() < until:
            time.sleep(0.001)
        assert gate.exists(), f"{tool} never entered its transaction"
        edit = f"Late local edit during {tool}\n"
        (tree / MIXED).write_text(edit)
        assert branch_lock.read_bytes() == b"occupied"
        branch_lock.unlink()
        assert not future.result()["ok"]
    assert (tree / MIXED).read_text() == edit
    assert not gate.exists()
    after = snapshot(checks.trees)
    before[tree.name]["files"][MIXED] = after[tree.name]["files"][MIXED]
    assert after == before
    checks.denied.append(f"{tool}: late edit during execution")


def check_unsupported(checks, tree):
    (tree / "shortcut").symlink_to(MIXED)
    checks.preview(STAGE, draft(tree, STAGE, ["shortcut"]), "symlink")
    (tree / "photo").write_bytes(b"binary\0payload")
    checks.preview(STAGE, draft(tree, STAGE, ["photo"]), "binary content")
    conflict = tree.parent / "conflict"
    init_repo(conflict)
    for step in range(3):
        (conflict / MIXED).write_text(f"Revision {step}\n")
        git(conflict, "add", MIXED)
        git(conflict, "commit", "-qm", f"Revision {step}", step=step)
    git(conflict, "read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1")
    assert git(conflict, "ls-files", "--unmerged")
    checks.trees.append(conflict)
    for tool in (STAGE, COMMIT):
        checks.preview(tool, draft(conflict, tool, [MIXED]), "conflict")


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    checks = Checks(output / "repos")
    _, target, sibling, other = checks.trees
    stage(checks, target, [LITERAL, DELETE, NEW], [])
    first = commit(checks, target, [MIXED, LITERAL, DELETE], "Indexed guide.md")
    stage(checks, target, [REPLACE, ADDED], [REPLACE, ADDED])
    second = commit(checks, target, [REPLACE, ADDED, NEW], "Working schedule.md")
    assert staged(target) == [UNRELATED]
    assert git(target, "show", "HEAD:guide.md") == b"Indexed guide.md\n"
    assert git(target, "show", "HEAD:schedule.md") == b"Working schedule.md\n"
    assert git(target, "show", "HEAD:bridge.md") == b"Working bridge.md\n"
    check_drift(checks, other, sibling)
    check_late_edit(checks, sibling, STAGE)
    check_late_edit(checks, sibling, COMMIT)
    check_unsupported(checks, other)
    report = {"commits": [first, second], "denied": checks.denied}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified two selected stages, two partial commits and {len(checks.denied)} refusals.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_selective.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
