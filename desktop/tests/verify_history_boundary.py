"""Check HEAD continuity and local parent overrides against disposable Git histories."""

import json
import os
import shlex
import shutil
from unittest.mock import patch

from dogfood import qa_output
from fixture import git
from morning_fixture import dated_git
from verify_commit import init_repo, invoke
from verify_cues import Checks, rev
from verify_history_reader import CHECKOUT, check_object
from verify_locate import snapshot
from verify_overview import history_rows


def create(root):
    root.mkdir()
    (root / ".home").mkdir()
    main, linked = root / "city", root / "City Review"
    init_repo(main)
    # A merge of two independent lines lets a deeper second parent change
    # the first 100 rows even when the main tip and total page count agree.
    stream = []
    for i in range(1, 140):
        branch = "main" if i <= 127 else "side"
        parent = "" if i in (1, 128) else f"from :{i - 1}\n"
        stream.append(
            f"commit refs/heads/{branch}\nmark :{i}\n"
            f"committer Atlas Demo <demo@example.invalid> {1735689600 + i} +0000\n"
            f"data {len(str(i))}\n{i}\n{parent}\n"
        )
    dated_git(main, 1, "Atlas Demo", "fast-import", "--quiet", data="".join(stream).encode())
    side = rev(main, "side")
    tip = dated_git(main, 2, "Atlas Demo", "commit-tree", "HEAD^{tree}", "-p", "HEAD",
                    "-p", side, "-m", "Merge the routes")
    orphan = dated_git(main, 3, "Atlas Demo", "commit-tree", "HEAD^{tree}", "-m", "Separate route")
    git(main, "update-ref", "HEAD", tip)
    git(main, "branch", "alternate")
    git(main, "worktree", "add", "-q", "-b", "review", str(linked))
    for tree in (main, linked):
        (tree / "guide.md").write_text("Indexed\n")
        git(tree, "add", "--", "guide.md")
        (tree / "guide.md").write_text("Working\n")
        (tree / "notes.txt").write_text("Untracked\n")
    return main, linked, side, orphan


def open_request(tree):
    return dict(path=str(tree), expected_checkout=str(tree), include_changes=True)


def identity(page):
    return {key: page[key] for key in CHECKOUT}


def continuation(page):
    return dict(path=page["path"], family=page["family"], git_dir=page["git_dir"],
                expected_member_id=page["member_id"], cursor=page["next"])


def checkpoint(page):
    scope = dict(kind="head", snapshot=page["snapshot"])
    return dict(request=dict(identity(page), head=page["head"], branch=page["branch"],
                             scope=scope, offset=0))


def reject(qa, name, binary, query):
    response = qa.read(binary, query)
    assert not response["ok"] and "data" not in response, name
    assert response["error"]["message"], name
    qa.cases[name] = "refused"


def pages(qa, tree, label, count, branch):
    rows = history_rows(tree, "HEAD")
    assert len(rows) == len({row["sha"] for row in rows}) == count
    assert len(rows[0]["parents"]) == 2
    first = qa.read("desktop-reader", dict(open_request(tree), selection=rows[-1]["sha"]))["data"]
    assert first["selection_available"] and first["head"] == rows[0]["sha"]
    assert first["branch"] == branch and first["commits"] == rows[:100]
    cursor = first["next"]
    assert cursor["offset"] == 100 and cursor["snapshot"] == first["snapshot"]
    assert cursor["next_sha"] == rows[100]["sha"] and cursor["next_parents"] == rows[100]["parents"]
    second = qa.read("desktop-reader", continuation(first))["data"]
    assert second["snapshot"] == first["snapshot"] and second["next"] is None
    assert second["commits"] == rows[100:] and second["branch"] == branch
    result = qa.read("desktop-checkpoint", checkpoint(first))["data"]
    assert result["snapshot"] == first["snapshot"]
    if git(tree, "rev-parse", "--is-shallow-repository") == b"true\n":
        assert result["state"] == "unverified" and result["current"] is None
    else:
        symbolic = f"refs/heads/{branch}" if branch else None
        assert result["current"]["roots"] == [
            dict(name="HEAD", object=first["head"], tip=first["head"], symbolic=symbolic)
        ]
    qa.cases[label] = dict(rows=count, checkpoint=result["state"])
    return first


def reject_stale(qa, page, label):
    reject(qa, label + " cursor", "desktop-reader", continuation(page))
    reject(qa, label + " checkpoint", "desktop-checkpoint", checkpoint(page))


def check_continuity(qa, main, linked, side):
    shallow = main / ".git/shallow"
    shallow.write_text(side + "\n")
    limited = pages(qa, main, "shallow", 129, "main")
    shallow.rename(qa.root / "retired-shallow")
    reject_stale(qa, limited, "deeper graph")
    full = pages(qa, main, "complete", 140, "main")
    assert full["head"] == limited["head"] and full["commits"] != limited["commits"]

    # Moving the boundary near the root leaves row 101 untouched. Its ID
    # and parents alone cannot establish continuity of the rest of the walk.
    original = history_rows(main, "HEAD")
    shallow.write_text(rev(main, "HEAD~110") + "\n")
    shorter = history_rows(main, "HEAD")
    assert shorter[:101] == original[:101] and len(shorter) < len(original)
    reject_stale(qa, full, "changed depth below row 101")
    shallow.rename(qa.root / "retired-deep-boundary")

    request = continuation(full)
    cursor = full["next"]
    for key in ("snapshot", "member_id", "next_sha", "next_parents"):
        missing = cursor.copy()
        del missing[key]
        reject(qa, "missing " + key, "desktop-reader", dict(request, cursor=missing))
    for key, value in (("offset", 0), ("offset", 1), ("offset", 200),
                       ("next_sha", side), ("next_parents", [side])):
        changed = dict(cursor, **{key: value})
        reject(qa, f"changed {key} {value}", "desktop-reader", dict(request, cursor=changed))

    git(main, "symbolic-ref", "HEAD", "refs/heads/alternate")
    reject_stale(qa, full, "same SHA on another branch")
    alternate = pages(qa, main, "alternate", 140, "alternate")
    git(main, "update-ref", "--no-deref", "HEAD", full["head"], full["head"])
    reject_stale(qa, alternate, "same SHA detached")
    pages(qa, main, "detached", 140, None)
    git(main, "symbolic-ref", "HEAD", "refs/heads/main")
    peer = pages(qa, linked, "linked", 140, "review")
    assert full["head"] == peer["head"] and full["member_id"] != peer["member_id"]
    reject(qa, "different checkout", "desktop-reader", dict(continuation(peer), cursor=cursor))
    return full, peer


def check_replaced_checkout(qa, linked, peer):
    # Reuse the same path, admin directory and Git objects. The cursor
    # must still reject a replacement even with a fresh checkout identity.
    held = qa.root / "retired-review"
    linked.rename(held)
    shutil.copytree(held, linked)
    current = pages(qa, linked, "replacement", 140, "review")
    assert identity(current) == identity(peer) and current["member_id"] != peer["member_id"]
    reject(qa, "replaced worktree", "desktop-reader", continuation(peer))
    reject(qa, "reused cursor", "desktop-reader", dict(continuation(current), cursor=peer["next"]))


def check_symbolic_alias(qa, main):
    # Both targets have the same short display name in worktree porcelain
    # after stripping refs/heads/. Only the first is a checked-out branch.
    tag = "refs/tags/series"
    branch = "refs/heads/" + tag
    for name in (tag, branch):
        git(main, "update-ref", name, rev(main, "HEAD"))
    git(main, "symbolic-ref", "HEAD", branch)
    page = pages(qa, main, "branch resembling a tag", 140, tag)
    git(main, "symbolic-ref", "HEAD", tag)
    assert rev(main, "HEAD") == page["head"]
    reject(qa, "tag as symbolic HEAD", "desktop-reader", open_request(main))
    reject(qa, "tag hiding branch switch", "desktop-reader", continuation(page))
    git(main, "symbolic-ref", "HEAD", "refs/heads/main")


def check_grafts(qa, main, linked, orphan, pages_before):
    # The common Git directory controls parent overrides for *both* checkouts.
    # An object existing locally does not make it reachable from either HEAD.
    endpoints = list(zip((main, linked), pages_before))
    for tree, page in endpoints:
        for sha, state in ((page["head"], "available"), (orphan, "outside_history")):
            query = dict(identity(page), sha=sha)
            assert qa.read("desktop-locate", query)["data"]["state"] == state
            if state == "available":
                check_object(tree, qa.read("desktop-history", query)["data"], sha, False)
            else:
                reject(qa, tree.name + " unreachable detail", "desktop-history", query)
            qa.cases[tree.name + " " + state] = state

    grafts = main / ".git/info/grafts"
    grafts.parent.mkdir(exist_ok=True)
    grafts.write_text(f"{pages_before[0]['head']} {orphan}\n")
    for tree, page in endpoints:
        label = tree.name + " graft"
        reject(qa, label + " open", "desktop-reader", open_request(tree))
        reject_stale(qa, page, label)
        for name, sha in (("tip", page["head"]), ("orphan", orphan)):
            query = dict(identity(page), sha=sha)
            reject(qa, f"{label} {name} locate", "desktop-locate", query)
            reject(qa, f"{label} {name} detail", "desktop-history", query)
    grafts.rename(qa.root / "retired-grafts")
    for tree, page in endpoints:
        pages(qa, tree, tree.name + " restored", 140, page["branch"])


def check_during_read(qa, main, linked, side, orphan, peer):
    # Finish a real Git log, then change the common graph before the helper
    # receives EOF. This tests the final check without a timing-dependent sleep.
    tools = qa.root.parent / "tools"
    tools.mkdir()
    real = shutil.which("git")
    assert real and os.path.isabs(real)
    wrapper = tools / "git"
    tip = dict(identity(peer), sha=peer["head"])
    for action, binary, request in (
        ("open", "desktop-reader", open_request(linked)),
        ("continue", "desktop-reader", continuation(peer)),
        ("locate", "desktop-locate", tip),
        ("details", "desktop-history", tip),
    ):
        for name, content in (("shallow", side), ("info/grafts", f"{peer['head']} {orphan}")):
            marker = main / ".git" / name
            assert not marker.exists()
            label = f"{action} during {marker.name} change"
            wrapper.write_text(f"""#!/bin/sh
set -euC
{shlex.quote(real)} "$@"
for arg do
    if [ "$arg" = log ] && [ ! -f {shlex.quote(str(marker))} ]; then
        printf '%s\\n' {shlex.quote(content)} > {shlex.quote(str(marker))}
        break
    fi
done
""")
            wrapper.chmod(0o700)
            before = snapshot(qa.root)
            with patch.dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"]):
                response = invoke(qa.root / ".home", binary, request)
            after = snapshot(qa.root)
            assert marker.read_text() == content + "\n", label
            # Only the injected file and its parent's mtime may differ.
            del after[marker.relative_to(qa.root)]
            folder = marker.parent.relative_to(qa.root)
            assert before.pop(folder)[:2] == after.pop(folder)[:2] and before == after, label
            assert not response["ok"] and "data" not in response, label
            assert "history" in response["error"]["message"].lower(), label
            marker.rename(tools / f"{action}-{marker.name}")
            qa.cases[label] = "refused"


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    qa = Checks(output / "repos")
    main, linked, side, orphan = create(qa.root)
    initial = check_continuity(qa, main, linked, side)
    check_grafts(qa, main, linked, orphan, initial)
    check_during_read(qa, main, linked, side, orphan, initial[1])
    check_replaced_checkout(qa, linked, initial[1])
    check_symbolic_alias(qa, main)
    report = dict(cases=qa.cases, fingerprint_entries=len(snapshot(qa.root)))
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified {len(qa.cases)} history boundary cases and per-read Git fingerprints.")


if __name__ == "__main__":
    run(qa_output())
