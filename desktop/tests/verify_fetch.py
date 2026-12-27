"""Verify the offline review and explicitly approved file-transport update."""

import json
import os
import re
import shlex
import shutil
import subprocess

from dogfood import qa_output
from fetch_fixture import TABS, advance, create, repair
from fixture import git
from verify_commit import BIN, invoke
from verify_locate import snapshot as fingerprint
from verify_overview import PIN, history


ATLAS, COMET, BEACON, REVIEW = TABS
PAIR = (ATLAS, REVIEW)
FETCH = "desktop-fetch"
PACK = re.compile(r"\.git/objects/pack/pack-[a-f0-9]{40}\.(?:pack|idx)")


def owner(name):
    return ATLAS if name == REVIEW else name


def expected(root, names):
    """Map (family folder, approved ref) to the real bare tip at this step."""
    updates = {}
    for name in names:
        family = owner(name)
        branch = "review" if name == REVIEW else "main"
        source = root / "remotes" / (family + ".git")
        oid = git(source, "rev-parse", "--verify", "refs/heads/" + branch).decode().strip()
        updates[(family, "refs/remotes/origin/" + branch)] = oid
    return updates


def snapshot(root, names=TABS):
    """Capture all client files and logical refs, plus the untouched bare sources."""
    clients = {}
    for name in names:
        tree = root / name
        refs = {}
        raw = git(tree, "for-each-ref", "--format=%(refname) %(objectname) %(symref)")
        for line in raw.decode().splitlines():
            ref, oid, symbolic = line.split(" ", 2)
            # origin/HEAD may resolve to a new object without changing its target.
            refs[ref] = symbolic or oid
        clients[name] = {
            "head": git(tree, "rev-parse", "HEAD").decode().strip(),
            "refs": refs,
            "status": git(tree, "status", "--porcelain=v1", "-z", "-uall").hex(),
            "entries": git(tree, "ls-files", "--stage", "-z").hex(),
            "files": {str(p): v for p, v in fingerprint(tree).items() if v[-1] is not None},
        }
    return {"clients": clients, "remotes": {str(p): v for p, v in fingerprint(root / "remotes").items()}}


def check_updates(root, before, approved, *, orphan_packs=()):
    """Permit only approved tracking refs, their logs and newly imported packs."""
    after = snapshot(root, before["clients"])
    assert after["remotes"] == before["remotes"], "bare source changed"
    for name, old in before["clients"].items():
        now = after["clients"][name]
        for key in ("head", "status", "entries"):
            assert now[key] == old[key], (name, key)
        refs = old["refs"].copy()
        allowed = set()
        for (family, ref), oid in approved.items():
            if owner(name) != family:
                continue
            if name == family and refs.get(ref) != oid:
                allowed.update((".git/" + ref, ".git/logs/" + ref))
            refs[ref] = oid
        assert now["refs"] == refs, f"unexpected ref change in {name}"
        for path in old["files"].keys() | now["files"].keys():
            if path in allowed:
                continue
            if (allowed or name in orphan_packs) and path not in old["files"] and PACK.fullmatch(path):
                continue
            assert old["files"].get(path) == now["files"].get(path), (name, path)
    return after


def targets(root, names):
    result = []
    for name in names:
        page = invoke(root / ".home", "desktop-overview", {"path": str(root / name)})["data"]
        assert page["tracking"] in ("remote", "missing")
        result.append({key: page[key] for key in PIN})
    return result


def prepared(root, names):
    group = targets(root, names)
    request = {"action": "preview", "targets": group}
    before = fingerprint(root)
    result = invoke(root / ".home", FETCH, request)
    assert fingerprint(root) == before, "preview touched the fixture"
    assert result["ok"], result.get("error")
    plan = result["data"]
    assert plan["state"] == "ready" and plan["remote"] == "origin" and plan["updates"] == []
    assert plan["source"] == str(root / "remotes" / (owner(names[0]) + ".git"))
    assert re.fullmatch("[0-9a-f]{64}", plan["plan_id"])
    return dict(action="execute", targets=group, approval=plan["plan_id"], confirmed=True)


def publish(root, request, approved):
    before = snapshot(root)
    result = invoke(root / ".home", FETCH, request)
    check_updates(root, before, approved)
    assert result["ok"], result.get("error")
    report = result["data"]
    assert report["remote"] == "origin" and report["plan_id"] == request["approval"]
    assert len(report["updates"]) == len(approved)
    family = next(iter(approved))[0]
    client = root / family
    assert report["source"] == str(root / "remotes" / (family + ".git"))
    counts = {}
    for update in report["updates"]:
        ref = update["upstream"]
        old = before["clients"][family]["refs"].get(ref)
        new = approved[(family, ref)]
        assert update["before"] == old and update["after"] == new
        if old != new:
            log = client / ".git/logs" / ref
            change = log.read_text().splitlines()[-1].split()[:2]
            assert change == [old or "0" * 40, new]
        revision = f"{old}..{new}" if old else new
        count = int(git(client, "rev-list", "--count", revision))
        assert update["count"] == count
        assert update["commits"] == history(client, revision)
        counts[ref] = count
    assert set(counts) == {ref for _, ref in approved}
    assert report["state"] == ("updated" if any(counts.values()) else "unchanged")
    return counts


def hostile_settings(root, request, reject):
    tree = root / ATLAS
    source = root / "remotes" / "atlas.git"
    marker = root / ".home" / "unexpected-command"
    sentinel = "printf invoked > " + shlex.quote(str(marker))
    # Use only local fixture paths, including the unsupported URL. No test
    # requires DNS, a credential store or access to an actual Git service.
    for name, key, value in (
        ("URL rewrite", f"url.{(root / 'remotes/comet.git').as_uri()}.insteadOf", str(source)),
        ("credential helper", "credential.helper", "!" + sentinel),
        ("upload program", "remote.origin.uploadpack", sentinel),
        ("destination override", "remote.origin.fetch", "+refs/heads/*:refs/heads/*"),
        ("file URL", "remote.origin.url", source.as_uri()),
        ("prune override", "fetch.prune", "true"),
        ("recurse override", "fetch.recurseSubmodules", "true"),
        ("follow tags", "remote.origin.tagOpt", "--tags"),
        ("mirror", "remote.origin.mirror", "true"),
        ("remote helper", "remote.origin.vcs", "disabled"),
        ("other local source", "remote.origin.url", str(root / "remotes/comet.git")),
        ("config include", "include.path", str(root / "redaction-probe")),
    ):
        config = tree / ".git/config"
        original = config.read_bytes()
        git(tree, "config", key, value)
        if name != "other local source":
            reject("unsafe preview " + name, {"action": "preview", "targets": request["targets"]})
        reject(name, request)
        config.write_bytes(original)

    for repo, hook in ((tree / ".git", "reference-transaction"), (source, "uploadpack")):
        hooks = repo / "hooks"
        hooks.mkdir(exist_ok=True)
        path = hooks / hook
        assert not path.exists()
        path.write_text("#!/bin/sh\n" + sentinel + "\n")
        path.chmod(0o755)
        reject("executable hook " + hook, request)
        path.unlink()
    config = source / "config"
    original = config.read_bytes()
    git(source, "config", "user.name", "Changed origin")
    reject("source config drift", request)
    config.write_bytes(original)
    git(source, "config", "uploadpack.packObjectsHook", sentinel)
    reject("source pack command", request)
    config.write_bytes(original)

    # An inherited selector must not silently retarget the review. A trace
    # destination would capture raw arguments if it leaked into a child.
    env = {
        "PATH": os.environ["PATH"], "HOME": str(root / ".home"),
        "GIT_DIR": str(root / "comet/.git"), "GIT_TRACE": str(marker),
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "file",
        "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "remote.origin.uploadpack",
        "GIT_CONFIG_VALUE_0": sentinel, "GIT_TERMINAL_PROMPT": "0",
    }
    before = fingerprint(root)
    preview = {"action": "preview", "targets": request["targets"]}
    reply = subprocess.check_output([BIN / FETCH], cwd=root / ".home", env=env,
                                    input=json.dumps(preview).encode(), timeout=15)
    assert json.loads(reply)["data"]["plan_id"] == request["approval"]
    assert not marker.exists() and fingerprint(root) == before


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    create(root)
    denied = []

    def reject(label, request, *, lock_failure=False):
        # An aborted ref transaction may leave verified but unreachable packs.
        # Reject any writes at all for every earlier failure.
        before = snapshot(root) if lock_failure else fingerprint(root)
        response = invoke(root / ".home", FETCH, request)
        if lock_failure:
            check_updates(root, before, {}, orphan_packs=(ATLAS,))
        else:
            assert fingerprint(root) == before, f"{label} changed the fixture"
        assert not response["ok"], label
        error = response["error"]
        assert error["outcome"] in ("failed", "unknown") and error["message"]
        for secret in (str(root), "redaction-probe", "unexpected-command", "file://", "fatal:"):
            assert secret not in json.dumps(error), label
        denied.append(label)

    group = prepared(root, PAIR)
    raw = group["targets"]
    missing = group.copy()
    del missing["confirmed"]
    reject("absent confirmation", missing)
    reject("refused confirmation", dict(group, confirmed=False))
    reject("approval mismatch", dict(group, approval="0" * 64))
    reject("selection changed", dict(group, targets=raw[:1]))
    reject("untrusted arguments", dict(group, command="status"))
    for label, choices in (
        ("empty selection", []), ("duplicate root", [raw[0], raw[0]]),
        ("mixed families", targets(root, (ATLAS, COMET))), ("too many", raw * 3),
    ):
        reject(label, dict(action="preview", targets=choices))

    foreign = targets(root, (COMET,))[0]
    for field in ("instance", "family", "git_dir", "member_id", "head", "upstream_tip"):
        broken = dict(raw[0], **{field: foreign[field]})
        reject("stale " + field, dict(action="preview", targets=[broken]))
    reject("local branch destination", dict(action="preview", targets=[dict(raw[0], upstream="refs/heads/main")]))
    legacy = {k: v for k, v in raw[1].items() if k != "member_id"}
    reject("unbound linked worktree", dict(action="preview", targets=[raw[0], legacy]))

    # Preserve every Git file, pointer, branch, tip and checkout name, but
    # replace the working directory itself. Exercise only offline reviews.
    linked, prior = root / REVIEW, output / "original-linked"
    linked.rename(prior)
    shutil.copytree(prior, linked)
    reject("replaced linked worktree", dict(action="preview", targets=raw))
    fresh = prepared(root, PAIR)
    replaced = fresh["targets"][1]
    assert replaced["member_id"] != raw[1]["member_id"]
    assert dict(replaced, member_id=raw[1]["member_id"]) == raw[1]
    assert fresh["approval"] != group["approval"]
    assert fresh["targets"][0] == raw[0]
    linked.rename(output / "replacement-linked")
    prior.rename(linked)
    assert prepared(root, PAIR) == group
    hostile_settings(root, group, reject)

    atlas = root / ATLAS
    # A real change to one member invalidates approval for the entire group.
    old_review = raw[1]["head"]
    git(atlas, "update-ref", "refs/heads/review", raw[0]["head"], old_review)
    reject("one checked-out branch moved", group)
    git(atlas, "update-ref", "refs/heads/review", old_review, raw[0]["head"])
    # A successful fetch must not erase an earlier unrelated FETCH_HEAD.
    (atlas / ".git/FETCH_HEAD").write_text(f"{old_review}\t\tprior local observation\n")
    bare = root / "remotes/atlas.git"
    # Neither a missing member nor a non-fast-forward may publish its sibling.
    branch = bare / "refs/heads/review"
    held = root / "held-review"
    branch.rename(held)
    reject("missing grouped branch", group)
    held.rename(branch)
    main = bare / "refs/heads/main"
    tip = main.read_bytes()
    main.write_text(raw[1]["upstream_tip"] + "\n")
    reject("remote rewind", group)
    main.write_bytes(tip)

    # Force contention on the last tracking ref in the one transaction.
    lock = atlas / ".git/refs/remotes/origin/review.lock"
    lock.parent.mkdir(parents=True, exist_ok=True)
    assert not lock.exists()
    lock.write_bytes(b"occupied")
    reject("one busy member", group, lock_failure=True)
    assert lock.read_bytes() == b"occupied"
    lock.unlink()

    first = publish(root, group, expected(root, PAIR))
    assert first == {"refs/remotes/origin/main": 2, "refs/remotes/origin/review": 1}
    unrelated = git(bare, "rev-parse", "refs/heads/unrelated").strip()
    assert unrelated not in git(atlas, "cat-file", "--batch-all-objects", "--batch-check=%(objectname)").split()
    assert git(atlas, "rev-list", "--left-right", "--count", "HEAD...@{upstream}").split() == [b"1", b"3"]
    reject("stale tracking tips", group)
    assert not any(publish(root, prepared(root, PAIR), expected(root, PAIR)).values())

    # Two distinct checkouts may explicitly track the same branch. One
    # approval covers a ref exactly once, even when its source advances.
    git(atlas, "config", "branch.review.merge", "refs/heads/main")
    shared = prepared(root, PAIR)
    advance(root)
    assert publish(root, shared, expected(root, (ATLAS,))) == {"refs/remotes/origin/main": 1}
    git(atlas, "config", "branch.review.merge", "refs/heads/review")

    comet = prepared(root, (COMET,))
    assert publish(root, comet, expected(root, (COMET,))) == {"refs/remotes/origin/main": 1}
    reject("missing remote main", prepared(root, (BEACON,)))
    repair(root)
    beacon = prepared(root, (BEACON,))
    assert publish(root, beacon, expected(root, (BEACON,))) == {"refs/remotes/origin/main": 1}

    # Simulate an upstream for which this clone has no cached tracking tip.
    review_ref = "refs/remotes/origin/review"
    review_tip = expected(root, (REVIEW,))[(ATLAS, review_ref)]
    git(atlas, "update-ref", "-d", review_ref, review_tip)
    initial = prepared(root, (REVIEW,))
    assert initial["targets"][0]["upstream_tip"] is None
    assert publish(root, initial, expected(root, (REVIEW,))) == {"refs/remotes/origin/review": 2}
    (output / "results.json").write_text(json.dumps({"first": first, "refused": denied}, indent=2) + "\n")
    print(f"Verified grouped tracking updates, deduplication, retry and {len(denied)} refusals.")


if __name__ == "__main__":
    run(qa_output())
