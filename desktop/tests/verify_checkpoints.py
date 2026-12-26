"""Compare review checkpoints with Git reachability on isolated local histories."""

from copy import deepcopy
import json
from pathlib import Path
import re
import shutil
import sys

from checkpoint_fixture import REMOTE, TABS, advance, advance_many, create
from fixture import git
from verify_cues import Checks, rev
from verify_refs import ALL, HEAD, REFS, TAG, Browser, named


BINARY = "desktop-checkpoint"
ALIAS = "refs/remotes/origin/HEAD"
TRACKING = named(REMOTE)


def roots(browser, scope):
    # Retain each ref's raw object and symbolic target. Two names pointing
    # to one commit are separate continuity obligations, but one walk tip.
    result = []
    if scope["kind"] != "ref" and browser.context["head"]:
        oid = browser.context["head"]
        branch = browser.context["branch"]
        result.append(dict(name="HEAD", object=oid, tip=oid,
                           symbolic=f"refs/heads/{branch}" if branch else None))
    for name, ref in browser.refs.items():
        if ref["tip"] and (scope == ALL or name == scope.get("name")):
            result.append({key: ref[key] for key in ("name", "object", "tip", "symbolic")})
    return result


def reachable(tree, records, exclude=()):
    tips = list(dict.fromkeys(r["tip"] for r in records))
    if not tips:
        return []
    if exclude:
        tips.extend(["--not", *dict.fromkeys(r["tip"] for r in exclude)])
    return git(tree, "rev-list", "--topo-order", *tips, "--").decode().splitlines()


def inspect(browser, label, scope, state, baseline=None, *, incomplete=False):
    request = dict(browser.context, scope=scope, offset=0)
    page = browser.read(REFS, request)
    payload = {"request": request}
    if baseline is not None:
        payload["baseline"] = baseline
    data = browser.read(BINARY, payload)
    assert data["snapshot"] == page["snapshot"], label
    assert data["state"] == state, (label, data["state"])
    current = data["current"]
    actual = roots(browser, scope)
    if actual and not incomplete:
        assert current["version"] == 1 and current["roots"] == actual, label
        for field in ("key", "witness"):
            assert re.fullmatch("[0-9a-f]{64}", current[field]), label
    else:
        assert current is None, label
    if state in ("current", "new"):
        assert current["key"] == baseline["key"]
        # Verify both the complete set difference and the order of the
        # limited walk. Timestamp cutoffs and first-page filtering miss rows.
        now = set(reachable(browser.tree, actual))
        old = set(reachable(browser.tree, baseline["roots"]))
        ids = data["new_ids"]
        assert len(ids) == len(set(ids)) and set(ids) == now - old, label
        assert ids == reachable(browser.tree, actual, baseline["roots"]), label
        assert bool(ids) == (state == "new"), label
    else:
        assert data["new_ids"] == [], label
        if state == "unverified":
            assert data["reason"], label
    browser.qa.cases[label] = {"state": state, "new": len(data["new_ids"])}
    return current


def reject(browser, label, request):
    browser.read(BINARY, {"request": request}, reject=True)
    browser.qa.cases[label] = {"state": "rejected"}


def check_binding(qa, atlas, linked, comet, empty):
    a = Browser(qa, atlas)
    head = inspect(a, "initial HEAD", HEAD, "unset")
    all_refs = inspect(a, "initial union", ALL, "unset")
    remote = inspect(a, "initial remote", TRACKING, "unset")
    inspect(a, "same scope", ALL, "current", all_refs)
    assert len({head["key"], all_refs["key"], remote["key"]}) == 3
    inspect(a, "different scope", HEAD, "unverified", all_refs)
    inspect(a, "alias sharing a tip", named(ALIAS), "unverified", remote)
    inspect(a, "same short ref name", named("refs/heads/origin/main"), "unverified", remote)
    inspect(Browser(qa, comet), "other family", ALL, "unverified", all_refs)
    vacant = Browser(qa, empty)
    inspect(vacant, "unborn HEAD", HEAD, "empty")
    inspect(vacant, "empty union", ALL, "empty")
    inspect(vacant, "foreign record in empty union", ALL, "unverified", all_refs)

    other = Browser(qa, linked)
    assert other.context["family"] == a.context["family"]
    own = inspect(other, "linked baseline", TRACKING, "unverified", remote)
    assert own["key"] != remote["key"]
    inspect(other, "linked reset", TRACKING, "current", own)
    # Simulate a recreated checkout with the same canonical paths, branch,
    # family, repository instance and Git objects but a new admin directory.
    admin = Path(other.context["git_dir"])
    assert admin.parent == atlas / ".git/worktrees"
    held = qa.root / "retired-admin"
    admin.rename(held)
    shutil.copytree(held, admin)
    replacement = Browser(qa, linked)
    assert replacement.context == other.context
    changed = inspect(replacement, "reused linked admin", TRACKING, "unverified", own)
    assert changed["key"] != own["key"]

    for field, value in (("version", 2), ("key", "0" * 64), ("witness", "0" * 64), ("roots", [])):
        inspect(a, "invalid " + field, ALL, "unverified", dict(all_refs, **{field: value}))
    damaged = deepcopy(remote)
    damaged["roots"][0]["tip"] = "--all"
    inspect(a, "modified root", TRACKING, "unverified", damaged)
    inspect(a, "incomplete record", ALL, "unverified", {"version": 1})
    request = dict(a.context, scope=TRACKING, offset=0)
    stamp = a.read(REFS, request)["snapshot"]
    pinned = dict(request, scope=dict(TRACKING, snapshot=stamp))
    assert a.read(BINARY, {"request": pinned})["current"] == remote
    reject(a, "wrong checkout", dict(request, git_dir=other.context["git_dir"]))
    reject(a, "page restriction", dict(pinned, offset=100))
    reject(a, "selection restriction", dict(request, selection=a.context["head"]))
    reject(a, "short ref", dict(request, scope=named("origin/main")))
    reject(a, "private namespace", dict(request, scope=named("refs/stash")))
    return head, all_refs, remote, pinned


def check_advances(qa, atlas, head, all_refs, remote, pinned):
    merge, left, right, fork = advance(qa.root)
    old = remote["roots"][0]["tip"]
    assert rev(atlas, fork + "^") == old
    assert set(git(atlas, "show", "-s", "--format=%P", merge).decode().split()) == {left, right}
    assert git(atlas, "show", "-s", "--format=%ct %s", left) == git(atlas, "show", "-s", "--format=%ct %s", right)
    assert int(git(atlas, "show", "-s", "--format=%ct", fork)) < int(git(atlas, "show", "-s", "--format=%ct", old))

    a = Browser(qa, atlas)
    reject(a, "stale snapshot", pinned)
    inspect(a, "HEAD unchanged by tracking movement", HEAD, "current", head)
    newer = inspect(a, "merge and backdated rows", TRACKING, "new", remote)
    union = inspect(a, "merge counted once across aliases", ALL, "new", all_refs)
    assert qa.cases["merge and backdated rows"]["new"] == qa.cases["merge counted once across aliases"]["new"] == 4
    inspect(a, "accepted new checkpoint", TRACKING, "current", newer)
    inspect(a, "old checkpoint remains independent", TRACKING, "new", remote)

    assert len(advance_many(qa.root, count=105)) == 105
    a = Browser(qa, atlas)
    now = inspect(a, "range crossing row 100", TRACKING, "new", newer)
    assert qa.cases["range crossing row 100"]["new"] == 105
    combined = inspect(a, "combined long range", ALL, "new", union)
    assert qa.cases["combined long range"]["new"] == 105

    # A branch can move forward to a commit already covered by the union.
    git(atlas, "update-ref", "HEAD", rev(atlas, "refs/heads/main"), head["roots"][0]["tip"])
    a = Browser(qa, atlas)
    moved = inspect(a, "checkout fast-forward", HEAD, "new", head)
    combined = inspect(a, "covered fast-forward", ALL, "current", combined)
    git(atlas, "update-ref", "HEAD", head["roots"][0]["tip"], moved["roots"][0]["tip"])
    a = Browser(qa, atlas)
    inspect(a, "HEAD rewind", HEAD, "unverified", moved)
    inspect(a, "covered rewind", ALL, "unverified", combined)
    git(atlas, "update-ref", REMOTE, rev(atlas, "refs/heads/release"), now["roots"][0]["tip"])
    a = Browser(qa, atlas)
    reset = inspect(a, "divergent tracking rewrite", TRACKING, "unverified", now)
    inspect(a, "review after explicit reset", TRACKING, "current", reset)


def check_roots(qa, atlas):
    a = Browser(qa, atlas)
    initial = inspect(a, "before additional roots", ALL, "unset")
    hidden = rev(atlas, "refs/stash")
    assert hidden not in reachable(atlas, initial["roots"])
    git(atlas, "update-ref", "refs/heads/visible", hidden)
    a = Browser(qa, atlas)
    expanded = inspect(a, "newly reachable old commit", ALL, "new", initial)
    assert reachable(atlas, expanded["roots"], initial["roots"]) == [hidden]
    duplicate = "refs/heads/duplicate"
    git(atlas, "update-ref", duplicate, hidden)
    a = Browser(qa, atlas)
    redundant = inspect(a, "new root already covered", ALL, "current", expanded)
    git(atlas, "update-ref", "-d", duplicate, hidden)
    a = Browser(qa, atlas)
    inspect(a, "deleted redundant root", ALL, "unverified", redundant)
    reject(a, "deleted named root", dict(a.context, scope=named(duplicate), offset=0))

    alias = inspect(a, "record symbolic alias", named(ALIAS), "unset")
    mirror = "refs/remotes/origin/mirror"
    git(atlas, "update-ref", mirror, rev(atlas, REMOTE))
    git(atlas, "symbolic-ref", ALIAS, mirror)
    inspect(Browser(qa, atlas), "alias redirected to same tip", named(ALIAS), "unverified", alias)
    tag = inspect(a, "record annotated tag", named(TAG), "unset")
    entry = a.refs[TAG]
    git(atlas, "update-ref", TAG, entry["tip"], entry["object"])
    inspect(Browser(qa, atlas), "retagged same commit", named(TAG), "unverified", tag)


def check_incomplete(qa, comet):
    browser = Browser(qa, comet)
    baseline = inspect(browser, "small checkout", HEAD, "unset")
    oid = rev(comet, "HEAD")
    git(comet, "branch", "alternate", oid)
    git(comet, "symbolic-ref", "HEAD", "refs/heads/alternate")
    browser = Browser(qa, comet)
    baseline = inspect(browser, "same tip different branch", HEAD, "unverified", baseline)

    boundary = comet / ".git/shallow"
    boundary.write_text(oid + "\n")
    inspect(browser, "shallow history", HEAD, "unverified", baseline, incomplete=True)
    boundary.unlink()
    marker = comet / ".git/objects/pack/fixture.promisor"
    marker.write_bytes(b"")
    inspect(browser, "partial history", HEAD, "unverified", baseline, incomplete=True)
    marker.unlink()
    blob = rev(comet, "HEAD:sky.md")
    loose = comet / ".git/objects" / blob[:2] / blob[2:]
    held = qa.root / "held-blob"
    loose.rename(held)
    inspect(browser, "unavailable blob", HEAD, "unverified", baseline, incomplete=True)
    held.rename(loose)
    inspect(browser, "recovered complete history", HEAD, "current", baseline)
    graft = comet / ".git/info/grafts"
    graft.parent.mkdir(exist_ok=True)
    graft.write_text(oid + "\n")
    reject(browser, "overridden parent graph", dict(browser.context, scope=HEAD, offset=0))


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    create(root)
    qa = Checks(root)
    atlas, comet, linked, empty = (root / name for name in TABS)
    baseline = check_binding(qa, atlas, linked, comet, empty)
    check_advances(qa, atlas, *baseline)
    check_roots(qa, atlas)
    check_incomplete(qa, comet)
    (output / "results.json").write_text(json.dumps(qa.cases, indent=2) + "\n")
    print(f"Verified {len(qa.cases)} checkpoint cases and complete read-only fingerprints.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_checkpoints.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
