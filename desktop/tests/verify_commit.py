"""Black-box checks of the bundled commit helper against disposable Git checkouts."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import subprocess
import sys
import time

import fixture


BIN = Path("target/Super Git Incremental.app/Contents/MacOS").resolve()
MESSAGE = "Describe the evening route\n\n저녁 버스와 연결되는 산책길을 표시합니다."
PICKS = ["guide.md", "route notes.md"]
AUTHOR = "Guide Editor <editor@example.invalid>"


def init_repo(tree):
    tree.mkdir()
    fixture.git(tree, "init", "-q", "-b", "main", "--object-format=sha1")
    fixture.git(tree, "config", "user.name", "Guide Editor")
    fixture.git(tree, "config", "user.email", "editor@example.invalid")


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    main, target, sibling, other = (root / name for name in ("city", "City Review", "notes", "other"))
    for repo in (main, other):
        init_repo(repo)
        fixture.commit(repo, "guide.md", "City guide", 1)
    fixture.git(main, "worktree", "add", "-q", "-b", "review", str(target))
    fixture.git(main, "worktree", "add", "-q", "-b", "notes", str(sibling))

    # Same HEAD and filenames make the checkout identity indispensable.
    trees = [main, target, sibling, other]
    for tree in trees:
        (tree / "guide.md").write_text("Staged entrance\n")
        (tree / "route notes.md").write_text("Staged notes\n")
        fixture.git(tree, "add", "--", *PICKS)
        (tree / "guide.md").write_text("Working entrance\n")
        (tree / "local.txt").write_text("Local notes\n")
    return trees


def snapshot(trees):
    return {tree.name: fixture.snapshot(tree) for tree in trees}


def invoke(home, binary, payload):
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_DESKTOP_HOME": str(home / "desktop"),
        "SUPER_GIT_HOME": str(home / "cli"),
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_TERMINAL_PROMPT": "0",
        "GIT_ALLOW_PROTOCOL": "",
        "GIT_NO_LAZY_FETCH": "1",
    }
    result = subprocess.run([BIN / binary], input=json.dumps(payload).encode(), env=env,
                            cwd=home, stdout=subprocess.PIPE, timeout=15)
    reply = json.loads(result.stdout)
    if reply["ok"]:
        assert result.returncode == 0
    else:
        assert reply["error"]["message"]
    return reply


def commit_input(tree):
    request = {"path": str(tree), "include_changes": True, "metadata_only": True}
    page = invoke(tree.parent / ".home", "desktop-reader", request)["data"]
    identity = {key: page[key] for key in ("path", "family", "git_dir", "branch", "head")}
    return dict(identity, selected=PICKS, message=MESSAGE)


def execute(draft, plan_id):
    return {"action": "execute", "input": draft, "plan_id": plan_id, "confirmed": True}


def race_to_commit(output, trees, request, staged_tree):
    main, target, sibling, _ = trees
    home = output / "repos" / ".home"
    draft = request["input"]
    pending = Path(draft["git_dir"]) / "super-git-commits" / "pending.json"
    before = snapshot(trees)
    (output / "before.json").write_text(json.dumps(before, indent=2) + "\n")
    # Two independent instances may confirm the same parent. Only one
    # process may advance the ref, even if both pass the initial inspection.
    with ThreadPoolExecutor(max_workers=2) as pool:
        calls = [pool.submit(invoke, home, "desktop-commit", request) for _ in range(2)]
        results = [call.result() for call in calls]
    successes = [result for result in results if result["ok"]]
    assert len(successes) == 1, results
    receipt = successes[0]["data"]
    commit = receipt["commit"]
    completed = pending.with_name(request["plan_id"] + ".json")
    assert json.loads(completed.read_text()) == receipt
    assert receipt["parent"] == draft["head"] and receipt["tree"] == staged_tree
    assert receipt["branch"] == draft["branch"] and receipt["plan_id"] == request["plan_id"]
    assert not pending.exists() and not (Path(draft["git_dir"]) / "index.lock").exists()
    assert fixture.git(target, "rev-parse", "HEAD").decode().strip() == commit
    assert fixture.git(target, "show", "-s", "--format=%P", commit).decode().strip() == draft["head"]
    assert fixture.git(target, "show", "-s", "--format=%T", commit).decode().strip() == staged_tree
    assert fixture.git(target, "show", "-s", "--format=%an <%ae>", commit).decode().strip() == AUTHOR
    body = fixture.git(target, "cat-file", "commit", commit).split(b"\n\n", 1)[1]
    assert body == (MESSAGE + "\n").encode()
    assert fixture.git(target, "show", "HEAD:guide.md") == b"Staged entrance\n"
    assert fixture.git(target, "status", "--porcelain=v1", "-z") == b" M guide.md\0?? local.txt\0"
    after = snapshot(trees)
    (output / "after.json").write_text(json.dumps(after, indent=2) + "\n")

    # A branch update is visible from every linked tree. Permit exactly that
    # ref delta while preserving each raw index, staged blob, HEAD file and work file.
    for tree in (main, target, sibling):
        state = before[tree.name]
        old = f"refs/heads/review {draft['head']} "
        assert state["refs"].count(old) == 1
        state["refs"] = state["refs"].replace(old, f"refs/heads/review {commit} ")
    assert before == after
    return receipt


def check_lost_receipt(output, home, target):
    # Simulate storage failure after the candidate is durable. Make the final
    # receipt path unavailable without touching the Git index or refs.
    draft = commit_input(target)
    review = invoke(home, "desktop-commit", {"action": "preview", "input": draft})["data"]
    plan = review["plan_id"]
    pending = Path(draft["git_dir"]) / "super-git-commits/pending.json"
    destination = pending.with_name(plan + ".json")
    before = fixture.snapshot(target)
    with ThreadPoolExecutor(max_workers=1) as pool:
        result = pool.submit(invoke, home, "desktop-commit", execute(draft, plan))
        until = time.monotonic() + 10
        while not pending.exists() and not result.done() and time.monotonic() < until:
            time.sleep(0.001)
        assert pending.exists()
        destination.mkdir()
        failure = result.result()
    assert not failure["ok"] and "uncertain" in failure["error"]["message"]
    receipt = json.loads(pending.read_text())
    assert receipt["parent"] == draft["head"]
    head = fixture.git(target, "rev-parse", "HEAD").decode().strip()
    assert receipt["commit"] == head != draft["head"]
    assert receipt["tree"] == fixture.git(target, "rev-parse", "HEAD^{tree}").decode().strip()
    assert not invoke(home, "desktop-commit", execute(draft, plan))["ok"]
    assert fixture.git(target, "rev-parse", "HEAD").decode().strip() == head
    after = fixture.snapshot(target)
    for field in ("index", "files", "staged"):
        assert before[field] == after[field]
    (output / "uncertain.json").write_text(json.dumps(receipt, indent=2) + "\n")


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    trees = create(root)
    main, target, sibling, other = trees
    home = root / ".home"
    denied = []

    def unchanged(label, request):
        before = snapshot(trees)
        result = invoke(home, "desktop-commit", request)
        assert snapshot(trees) == before, f"{label} changed Git state"
        return result

    def preview(draft):
        response = unchanged("preview", {"action": "preview", "input": draft})
        assert response["ok"], response
        data = response["data"]
        assert data["plan_id"] and not data["review"]["blockers"], data["review"]["blockers"]
        return data

    def reject(label, request):
        response = unchanged(label, request)
        assert response["ok"] is False, f"{label} unexpectedly succeeded"
        denied.append(label)

    def blocked(label, draft):
        result = unchanged(label, {"action": "preview", "input": draft})
        if result["ok"]:
            assert result["data"]["review"]["blockers"], f"{label} preview allowed"
            reject(label, execute(draft, result["data"]["plan_id"]))
        else:
            denied.append(label)

    draft = commit_input(target)
    assert draft["path"] == str(target) and draft["branch"] == "review"
    staged_tree = fixture.git(target, "write-tree").decode().strip()
    plan = preview(draft)
    review = plan["review"]
    assert sorted(review["staged_paths"]) == PICKS
    assert "Staged entrance" in review["staged_diff"] and "Staged notes" in review["staged_diff"]
    assert "Working entrance" not in review["staged_diff"]
    assert "Working entrance" in review["unstaged_diff"] and "local.txt" in review["excluded"]

    request = execute(draft, plan["plan_id"])
    missing = request.copy()
    del missing["confirmed"]
    reject("confirmation missing", missing)
    reject("confirmation false", dict(request, confirmed=False))
    reject("plan changed", dict(request, plan_id="0" * 64))
    reject("unexpected command", dict(request, command="status"))
    reject("message changed", dict(request, input=dict(draft, message="Unreviewed")))
    reject("selection changed", dict(request, input=dict(draft, selected=PICKS[:1])))
    reject("different linked checkout", dict(request, input=commit_input(sibling)))
    reject("unrelated checkout", dict(request, input=commit_input(other)))
    blocked("subset", dict(draft, selected=PICKS[:1]))
    blocked("untracked selection", dict(draft, selected=PICKS + ["local.txt"]))
    blocked("duplicate selection", dict(draft, selected=PICKS + PICKS[:1]))
    blocked("blank message", dict(draft, message=" \n"))

    # Hold someone else's lock and verify that failure cannot remove it.
    lock = Path(draft["git_dir"]) / "index.lock"
    lock.write_bytes(b"occupied")
    reject("busy index", request)
    assert lock.read_bytes() == b"occupied"
    lock.unlink()

    pending = Path(draft["git_dir"]) / "super-git-commits" / "pending.json"
    pending.parent.mkdir(exist_ok=True)
    assert not pending.exists()
    pending.write_bytes(b"{}")
    reject("unresolved previous attempt", request)
    assert pending.read_bytes() == b"{}"
    pending.unlink()

    request = execute(draft, preview(draft)["plan_id"])
    receipt = race_to_commit(output, trees, request, staged_tree)
    denied.append("concurrent replay")
    reject("replay", request)
    blocked("nothing staged", dict(commit_input(target), selected=[]))

    # Keep both status columns identical across content changes.
    draft = commit_input(other)
    status = fixture.git(other, "status", "--porcelain=v1", "-z")
    request = execute(draft, preview(draft)["plan_id"])
    (other / "guide.md").write_text("Changed after review\n")
    assert fixture.git(other, "status", "--porcelain=v1", "-z") == status
    reject("working bytes changed", request)
    request = execute(draft, preview(draft)["plan_id"])
    (other / "route notes.md").write_text("New staged notes\n")
    fixture.git(other, "add", "route notes.md")
    assert fixture.git(other, "status", "--porcelain=v1", "-z") == status
    reject("index bytes changed", request)

    request = execute(draft, preview(draft)["plan_id"])
    fixture.git(other, "branch", "alternate")
    fixture.git(other, "symbolic-ref", "HEAD", "refs/heads/alternate")
    reject("branch changed at same SHA", request)
    draft = commit_input(other)
    request = execute(draft, preview(draft)["plan_id"])
    moved = fixture.git(other, "commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Concurrent work")
    fixture.git(other, "update-ref", "HEAD", moved.decode().strip(), draft["head"])
    reject("HEAD changed", request)
    draft = commit_input(other)
    request = execute(draft, preview(draft)["plan_id"])
    fixture.git(other, "config", "user.email", "changed@example.invalid")
    reject("author changed", request)
    fixture.git(other, "switch", "-q", "--detach", "HEAD")
    blocked("detached", draft)

    draft = commit_input(sibling)
    request = execute(draft, preview(draft)["plan_id"])
    operation = Path(draft["git_dir"]) / "CHERRY_PICK_HEAD"
    operation.write_text(draft["head"] + "\n")
    reject("operation started", request)
    blocked("in-progress operation", draft)
    operation.unlink()
    hooks = main / ".git" / "hooks"
    hooks.mkdir(exist_ok=True)
    hook = hooks / "pre-commit"
    hook.write_text("#!/bin/sh\nexit 1\n")
    hook.chmod(0o755)
    reject("hook added after review", request)
    blocked("commit hook present", draft)
    hook.unlink()
    fixture.git(main, "config", "commit.gpgSign", "true")
    fixture.git(main, "config", "gpg.program", "/usr/bin/false")
    blocked("signing required", draft)

    fixture.git(main, "config", "commit.gpgSign", "false")

    # A failure to lock the branch during the final transaction must leave
    # the index, working copy and the other writer's lock alone.
    request = execute(draft, preview(draft)["plan_id"])
    ref_lock = main / ".git" / "refs" / "heads" / "notes.lock"
    ref_lock.write_bytes(b"occupied")
    reject("busy branch", request)
    assert ref_lock.read_bytes() == b"occupied"
    assert not (Path(draft["git_dir"]) / "index.lock").exists()
    ref_lock.unlink()

    conflict = root / "conflict"
    init_repo(conflict)
    for step, subject in enumerate(("Base", "Alternate", "Current")):
        fixture.commit(conflict, "guide.md", subject, step)
    fixture.git(conflict, "read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1")
    trees.append(conflict)
    assert fixture.git(conflict, "ls-files", "--unmerged")
    blocked("unmerged index", dict(commit_input(conflict), selected=["guide.md"]))

    unborn = root / "unborn"
    init_repo(unborn)
    (unborn / "guide.md").write_text("First guide\n")
    fixture.git(unborn, "add", "guide.md")
    trees.append(unborn)
    blocked("unborn", dict(commit_input(unborn), head="0" * 40, selected=["guide.md"]))

    check_lost_receipt(output, home, sibling)
    report = dict(receipt, denied=denied)
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified one linked worktree commit, exact tree and parent, and {len(denied)} refusals.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_commit.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
