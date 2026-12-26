"""Check opt-in command summaries and historical proof against real local Git."""

from collections import Counter
import json
from pathlib import Path
import sys
from uuid import uuid4

from fixture import git
from verify_commit import MESSAGE, PICKS, create, execute, invoke, snapshot
from verify_locate import snapshot as filesystem_snapshot
from verify_receipt import COMMIT, check_publication, reflogs, same_commit_elsewhere


HISTORY = "desktop-history"
CHECKOUT = ("path", "git_dir", "family", "instance")
READS = {
    "git rev-parse", "git worktree list", "git ls-files", "git status", "git symbolic-ref",
    "git config", "git var", "git diff --cached", "git diff", "git diff-index",
    "git cat-file", "git check-ref-format", "git show-ref", "git hash-object --stdin",
    "git diff-tree",
}
WRITES = {"git read-tree", "git update-index", "git write-tree", "git commit-tree", "git update-ref --stdin"}


def trace(response, required, writing=False):
    # Only fixed labels and process statistics may cross this boundary. A
    # substring blacklist could miss a new argument or a quoted path.
    commands = response["commands"]
    assert isinstance(commands, list)
    allowed = READS | WRITES if writing else READS
    verbs = []
    for event in commands:
        assert set(event) == {"command", "exit_code", "elapsed_ms"}
        assert event["command"] in allowed, "Unexpected command or leaked argument"
        code = event["exit_code"]
        assert code is None or (type(code) is int and 0 <= code <= 255)
        assert type(event["elapsed_ms"]) is int and event["elapsed_ms"] >= 0
        verbs.append(event["command"])
    assert required.issubset(verbs), required.difference(verbs)
    if writing:
        for verb in ("git write-tree", "git commit-tree", "git update-ref --stdin"):
            matches = [event for event in commands if event["command"] == verb]
            assert len(matches) == 1 and matches[0]["exit_code"] == 0
        assert verbs.index("git write-tree") < verbs.index("git commit-tree") < verbs.index("git update-ref --stdin")
    return dict(Counter(verbs))


def check_object(tree, data, sha, verified):
    assert data["sha"] == sha and data["verified"] is verified
    assert data["tree"] == git(tree, "rev-parse", f"{sha}^{{tree}}").decode().strip()
    assert data["message"].encode() == git(tree, "cat-file", "commit", sha).split(b"\n\n", 1)[1]
    for field, fmt in (("subject", "%s"), ("author", "%an"), ("date", "%aI")):
        assert data[field] == git(tree, "show", "-s", "--format=" + fmt, sha).decode().rstrip("\n")
    parents = git(tree, "show", "-s", "--format=%P", sha).decode().split()
    assert data["parents"] == parents

    # Derive the file set and patch independently from the actual parent,
    # including the empty baseline for a root and first parent for a merge.
    args = ("diff", parents[0], sha) if parents else ("show", "--format=", "--root", sha)
    options = ("--no-renames", "--no-ext-diff", "--no-textconv", "--no-color")
    fields = git(tree, *args, *options, "--name-status", "-z", "--").decode().split("\0")
    assert fields.pop() == "" and len(fields) % 2 == 0
    expected = [{"path": path, "status": code} for code, path in zip(fields[::2], fields[1::2])]
    assert data["files"] == expected
    assert data["patch"].encode() == git(tree, *args, *options, "--full-index", "--patch", "--")


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    trees = create(root)
    main, target, _, other = trees
    home = root / ".home"
    summaries = {}
    cases = {}

    def read(binary, request):
        before = filesystem_snapshot(root)
        result = invoke(home, binary, request)
        assert before == filesystem_snapshot(root), f"{binary} changed the checkout"
        return result

    def page(tree):
        return read("desktop-reader", {"path": str(tree), "metadata_only": True})["data"]

    def check(label, tree, query, expected):
        result = read(HISTORY, query)
        if expected == "refused":
            assert not result["ok"], label
        else:
            assert result["ok"], label
            check_object(tree, result["data"], query["sha"], expected == "verified")
        cases[label] = expected

    initial = page(target)
    here = {key: initial[key] for key in CHECKOUT}
    work = str(uuid4())
    draft = dict(here, branch=initial["branch"], head=initial["head"],
                 selected=PICKS, message=MESSAGE, work_id=work)
    preview = {"action": "preview", "input": draft}
    quiet = read(COMMIT, preview)
    assert quiet["ok"] and "commands" not in quiet
    assert read(COMMIT, dict(preview, trace=False)) == quiet
    reviewed = read(COMMIT, dict(preview, trace=True))
    assert reviewed["ok"] and reviewed["data"] == quiet["data"]
    assert not reviewed["data"]["review"]["blockers"]
    summaries["preview"] = trace(reviewed, {"git ls-files", "git status", "git diff --cached", "git diff"})
    plan_id = reviewed["data"]["plan_id"]
    request = dict(execute(draft, plan_id), trace=True)

    invalid = read(COMMIT, dict(preview, trace=True, input=dict(draft, work_id="invalid")))
    assert not invalid["ok"] and invalid["commands"] == []
    declined = read(COMMIT, dict(request, confirmed=False))
    assert not declined["ok"] and declined["error"]["outcome"] == "not_applied"
    summaries["declined"] = trace(declined, {"git rev-parse"})
    expired = read(COMMIT, dict(request, input=dict(draft, message="Different draft")))
    assert not expired["ok"] and expired["error"]["outcome"] == "not_applied"
    summaries["expired"] = trace(expired, {"git status", "git diff --cached"})

    before, logs = snapshot(trees), reflogs(root)
    result = invoke(home, COMMIT, request)
    assert result["ok"]
    summaries["execute"] = trace(result, {"git status", "git cat-file"}, writing=True)
    receipt = result["data"]
    check_publication(root, trees, draft, receipt, before, logs)
    sha = receipt["commit"]
    assert git(target, "cat-file", "commit", sha).split(b"\n\n", 1)[1] == (MESSAGE + "\n").encode()
    assert git(target, "show", "HEAD:guide.md") == b"Staged entrance\n"

    active = dict(here, action="reconcile", work_id=work, plan_id=plan_id,
                  head=draft["head"], branch=draft["branch"], trace=True)
    recovered = read(COMMIT, active)
    assert recovered["ok"] and recovered["data"] == receipt
    summaries["reconcile"] = trace(recovered, {"git show-ref", "git cat-file"})
    proof = dict(work_id=work, plan_id=plan_id, parent=receipt["parent"],
                 branch=receipt["branch"], tree=receipt["tree"])
    plain = dict(here, sha=sha)
    bound = dict(plain, proof=proof)
    check("tip without proof", target, plain, "plain")
    check("tip with proof", target, bound, "verified")
    check("root commit", target, dict(here, sha=draft["head"]), "plain")
    check("explicit null proof", target, dict(plain, proof=None), "refused")
    check("abbreviated ID", target, dict(plain, sha=sha[:12]), "refused")
    check("revision expression", target, dict(plain, sha="HEAD~1"), "refused")
    check("tree is not a commit", target, dict(plain, sha=receipt["tree"]), "refused")
    check("missing object", target, dict(plain, sha="e" * len(sha)), "refused")
    check("wrong checkout", target, dict(bound, git_dir=page(main)["git_dir"]), "refused")
    for key, bad in (("work_id", str(uuid4())), ("plan_id", "0" * 64), ("parent", sha),
                     ("branch", "different"), ("tree", draft["head"])):
        check("wrong " + key, target, dict(plain, proof=dict(proof, **{key: bad})), "refused")

    records = Path(here["git_dir"]) / "super-git-commits"
    for suffix in ("json", "binding"):
        record = records / f"{plan_id}.{suffix}"
        moved = record.with_suffix(".held")
        record.rename(moved)
        check("missing " + suffix, target, bound, "refused")
        moved.rename(record)

    # Identical Git objects and even copied receipts cannot grant another
    # local checkout the original work group's proof.
    same_commit_elsewhere(root, target, other, receipt)
    twin = page(other)
    assert twin["head"] == sha and twin["instance"] != here["instance"]
    elsewhere = dict({key: twin[key] for key in CHECKOUT}, sha=sha)
    copied = Path(twin["git_dir"]) / "super-git-commits"
    copied.mkdir()
    for suffix in ("json", "binding"):
        name = f"{plan_id}.{suffix}"
        (copied / name).write_bytes((records / name).read_bytes())
    check("same ID in another clone", other, elsewhere, "plain")
    check("copied proof", other, dict(elsewhere, proof=proof), "refused")

    # A finished run remains inspectable after more work, but cannot serve
    # as the current tip for interrupted-run recovery.
    # The merge tree is identical to its second parent. Only the correct
    # first-parent comparison yields the expected modification and deletion.
    base = draft["head"]
    side = git(target, "commit-tree", base + "^{tree}", "-p", base, "-m", "Alternate").decode().strip()
    later = git(target, "commit-tree", base + "^{tree}", "-p", sha, "-p", side,
                "-m", "Merge the alternate route").decode().strip()
    git(target, "update-ref", "HEAD", later, sha)
    assert git(target, "show", "-s", "--format=%P", later).decode().split() == [sha, side]
    assert git(target, "diff", "--name-only", sha, later) and not git(target, "diff", side, later)
    check("merge against first parent", target, dict(here, sha=later), "plain")
    check("historical proof", target, bound, "verified")
    stale = read(COMMIT, active)
    assert not stale["ok"]
    summaries["advanced_reconcile"] = trace(stale, {"git rev-parse"})
    git(target, "update-ref", "HEAD", draft["head"], later)
    assert git(target, "cat-file", "-t", sha) == b"commit\n"
    check("unreachable with proof", target, bound, "refused")
    check("unreachable without proof", target, plain, "refused")

    report = {"commands": summaries, "history": cases}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified {len(summaries)} command summaries, opt-in behavior and {len(cases)} history cases.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_history_reader.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
