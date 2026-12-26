"""Check typed execution outcomes and read-only receipt recovery in the macOS bundle."""

from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
import time

from fixture import git
from verify_commit import MESSAGE, PICKS, create, execute, invoke, snapshot
from verify_locate import snapshot as filesystem_snapshot


COMMIT = "desktop-commit"
IDENTITY = ("path", "git_dir", "family", "instance", "branch", "head")


def reflogs(root):
    return {p: p.read_bytes() for p in root.rglob("logs/**/*") if p.is_file()}


def check_publication(root, trees, draft, receipt, before, old_logs):
    """Only the pinned branch moves, as observed by all its sibling worktrees."""
    target = Path(draft["path"])
    parent, commit = draft["head"], receipt["commit"]
    branch = "refs/heads/" + draft["branch"]
    assert receipt["branch"] == draft["branch"] and receipt["parent"] == parent
    assert git(target, "rev-parse", "HEAD").decode().strip() == commit
    assert git(target, "show", "-s", "--format=%P", commit).decode().strip() == parent
    assert git(target, "rev-parse", "HEAD^{tree}").decode().strip() == receipt["tree"]
    for tree in trees[:3]:
        state = before[tree.name]
        old = f"{branch} {parent} "
        assert state["refs"].count(old) == 1
        state["refs"] = state["refs"].replace(old, f"{branch} {commit} ")
    assert snapshot(trees) == before

    logs = reflogs(root)
    for path in (Path(draft["git_dir"]) / "logs/HEAD", trees[0] / ".git/logs" / branch):
        previous = old_logs.pop(path)
        current = logs.pop(path)
        assert current.startswith(previous + f"{parent} {commit} ".encode())
        assert current[len(previous):].count(b"\n") == 1
    assert old_logs == logs


def same_commit_elsewhere(root, target, other, receipt):
    # Reproduce the exact Git objects and branch spelling in a separate
    # repository. A copied receipt must still fail the local identity check.
    git(other, "branch", "-m", receipt["branch"])
    assert git(other, "write-tree").decode().strip() == receipt["tree"]
    raw = root / "candidate.raw"
    raw.write_bytes(git(target, "cat-file", "commit", receipt["commit"]))
    oid = git(other, "hash-object", "-t", "commit", "-w", str(raw)).decode().strip()
    assert oid == receipt["commit"]
    git(other, "update-ref", "HEAD", oid, receipt["parent"])


def obstruct_receipt(home, request, directory):
    # A storage failure after the ref moves cannot authorize a retry.
    pending = directory / "pending.json"
    completed = directory / (request["plan_id"] + ".json")
    assert not pending.exists() and not completed.exists()
    with ThreadPoolExecutor(max_workers=1) as pool:
        future = pool.submit(invoke, home, COMMIT, request)
        until = time.monotonic() + 10
        while not pending.exists() and not future.done() and time.monotonic() < until:
            time.sleep(0.001)
        assert pending.exists(), "execution never wrote intent"
        completed.mkdir()
        response = future.result()
    assert not response["ok"] and response["error"]["outcome"] == "uncertain"
    candidate = json.loads(pending.read_text())
    assert candidate["plan_id"] == request["plan_id"]
    return candidate


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    trees = create(root)
    main, target, sibling, other = trees
    home = root / ".home"
    cases = {}

    def read(request, binary=COMMIT):
        # Reconcile must never repair a receipt, refresh an index, add a
        # reflog entry or create even an unreachable object.
        before = filesystem_snapshot(root)
        result = invoke(home, binary, request)
        assert filesystem_snapshot(root) == before, f"{binary} wrote to disk"
        return result

    def identity(tree):
        page = read({"path": str(tree), "metadata_only": True}, "desktop-reader")["data"]
        assert page["path"] == str(tree) and page["instance"]
        return {key: page[key] for key in IDENTITY}

    def prepare(tree):
        location = identity(tree)
        draft = dict(location, message=MESSAGE, selected=PICKS)
        preview = read({"action": "preview", "input": draft})
        assert preview["ok"] and not preview["data"]["review"]["blockers"]
        plan = preview["data"]["plan_id"]
        query = dict(location, action="reconcile", plan_id=plan)
        return execute(draft, plan), query, Path(draft["git_dir"]) / "super-git-commits"

    def refuse(label, request, outcome):
        before = snapshot(trees), reflogs(root)
        result = invoke(home, COMMIT, request)
        assert not result["ok"] and result["error"]["outcome"] == outcome, (label, result)
        assert (snapshot(trees), reflogs(root)) == before, label
        cases[label] = outcome

    def recover(label, request, expected=None):
        result = read(request)
        if expected is None:
            assert not result["ok"], label
            cases[label] = "refused"
        else:
            assert result["ok"] and result["data"] == expected, label
            cases[label] = "verified"

    # A refused operation must distinguish a safe new review from an
    # uncertain write without parsing the text of the error message.
    request, query, directory = prepare(target)
    refuse("confirmation declined", dict(request, confirmed=False), "not_applied")
    recover("no receipt before publication", query)
    foreign = identity(other)
    mismatch = dict(request["input"], instance=foreign["instance"])
    assert not read({"action": "preview", "input": mismatch})["ok"]
    cases["wrong instance preview"] = "refused"
    refuse("wrong execution instance", dict(request, input=mismatch), "uncertain")
    lock = Path(query["git_dir"]) / "index.lock"
    assert not lock.exists()
    lock.write_bytes(b"another writer")
    refuse("busy checkout", request, "uncertain")
    assert lock.read_bytes() == b"another writer"
    lock.unlink()
    stale, _, _ = prepare(sibling)
    (sibling / "guide.md").write_text("Working copy changed\n")
    refuse("working copy drift", stale, "not_applied")
    stale, _, _ = prepare(sibling)
    (sibling / "route notes.md").write_text("Revised staging\n")
    git(sibling, "add", "--", "route notes.md")
    refuse("staged version drift", stale, "not_applied")

    before, logs = snapshot(trees), reflogs(root)
    result = invoke(home, COMMIT, request)
    assert result["ok"], result
    receipt = result["data"]
    assert set(receipt) == {"plan_id", "branch", "parent", "tree", "commit"}
    assert receipt["plan_id"] == query["plan_id"]
    assert not (directory / "pending.json").exists()
    check_publication(root, trees, request["input"], receipt, before, logs)
    completed = directory / (query["plan_id"] + ".json")
    binding = completed.with_suffix(".binding")
    assert json.loads(completed.read_text()) == receipt
    token = binding.read_text().strip()
    assert len(token) == 64 and all(c in "0123456789abcdef" for c in token)
    recover("complete", query, receipt)
    recover("repeat read", query, receipt)
    refuse("completed plan replay", request, "uncertain")

    for file, name in ((completed, "receipt"), (binding, "binding")):
        original = file.read_bytes()
        file.unlink()
        recover(f"missing {name}", query)
        file.write_bytes(b"0" * 64)
        recover(f"corrupt {name}", query)
        file.write_bytes(original)
    original = completed.read_bytes()
    for key in ("tree", "parent", "commit", "branch", "plan_id"):
        altered = dict(receipt, **{key: "0" * len(receipt[key])})
        completed.write_text(json.dumps(altered))
        recover(f"changed receipt {key}", query)
    completed.write_bytes(original)

    pending = directory / "pending.json"
    assert not pending.exists()
    pending.write_bytes(original)
    recover("completed and pending both present", query)
    pending.unlink()
    for key in ("path", "git_dir", "family", "instance", "branch"):
        assert foreign[key] != query[key]
        recover(f"mismatched {key}", dict(query, **{key: foreign[key]}))
    recover("wrong original parent", dict(query, head=receipt["commit"]))
    recover("missing instance", {k: v for k, v in query.items() if k != "instance"})
    recover("invalid plan ID", dict(query, plan_id="../pending"))
    # Intact proof is still insufficient if the actual tree has disappeared.
    tree_id = receipt["tree"]
    loose = main / ".git" / "objects" / tree_id[:2] / tree_id[2:]
    held = root / "held-tree"
    loose.rename(held)
    recover("tree object unavailable", query)
    held.rename(loose)
    recover("original record intact", query, receipt)

    same_commit_elsewhere(root, target, other, receipt)
    copied = Path(foreign["git_dir"]) / "super-git-commits"
    copied.mkdir()
    for file in (completed, binding):
        (copied / file.name).write_bytes(file.read_bytes())
    twin = dict(foreign, branch=receipt["branch"], action="reconcile", plan_id=receipt["plan_id"])
    recover("copied proof at identical commit", twin)

    # The recorded commit remains reachable as a parent. Recovery requires
    # the exact current tip, even for a descendant with an identical tree.
    next_tip = git(target, "commit-tree", receipt["tree"], "-p", receipt["commit"], "-m", "Later work")
    git(target, "update-ref", "HEAD", next_tip.decode().strip(), receipt["commit"])
    recover("HEAD advanced", query)
    refuse("replay after HEAD advanced", request, "uncertain")

    interrupted, lookup, records = prepare(sibling)
    before, logs = snapshot(trees), reflogs(root)
    candidate = obstruct_receipt(home, interrupted, records)
    check_publication(root, trees, interrupted["input"], candidate, before, logs)
    cases["receipt write failed after publication"] = "uncertain"
    recover("pending candidate is insufficient", lookup)
    refuse("interrupted plan replay", interrupted, "uncertain")
    assert json.loads((records / "pending.json").read_text()) == candidate

    (output / "results.json").write_text(json.dumps(cases, indent=2) + "\n")
    print(f"Verified {len(cases)} receipt cases, exact publication effects and read-only recovery.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_receipt.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
