"""Compare scoped history, detail, cues and link navigation with local Git."""

import json
import os
import re
import shlex
import shutil
from unittest.mock import patch

from dogfood import qa_output
from fixture import git
from ref_fixture import TABS, create
from verify_cues import Checks, rev
from verify_history_reader import check_object
from verify_overview import history_rows


REFS = "desktop-refs"
DETAIL = "desktop-ref-detail"
LOCATE = "desktop-ref-locate"
CHECKOUT = ("path", "git_dir", "family", "instance")
REMOTE = "refs/remotes/origin/main"
RELEASE = "refs/heads/release"
TAG = "refs/tags/release"
ASSET = "refs/tags/assets"
HEAD = {"kind": "head"}
ALL = {"kind": "all"}


def named(name):
    return {"kind": "ref", "name": name}


def catalog(tree):
    # Resolve objects and peel tags independently of the helper's result.
    kinds = {"heads": "local", "remotes": "remote", "tags": "tag"}
    raw = git(tree, "for-each-ref", "--sort=refname", "--format=%(refname)%00%(objectname)%00%(symref)",
              "refs/heads/", "refs/remotes/", "refs/tags/")
    refs = {}
    for line in raw.decode().splitlines():
        name, oid, symbolic = line.split("\0")
        tip = rev(tree, oid + "^{}")
        subject, timestamp = "", None
        if git(tree, "cat-file", "-t", tip) == b"commit\n":
            stamp, subject = git(tree, "show", "-s", "--format=%ct%x00%s", tip).decode().rstrip("\n").split("\0")
            timestamp = int(stamp)
        else:
            tip = None
        refs[name] = dict(name=name, object=oid, kind=kinds[name.split("/")[1]], symbolic=symbolic or None,
                          tip=tip, timestamp=timestamp, subject=subject)
    return refs


def walk(tree, starts):
    # Preserve the first occurrence on equal timestamps. Git's --all would
    # accidentally make refs/stash and private namespaces part of this view.
    tips = list(dict.fromkeys(oid for oid in starts if oid))
    if not tips:
        return []
    return history_rows(tree, *tips)


def cues(page, *shas):
    request = {k: page[k] for k in (*CHECKOUT, "branch", "scope", "offset")}
    return dict(request, head=page["head"] or "", shas=list(shas),
                prefixes=["shared", "winter.md", "guide.md", "places.md", "print.md"])


class Browser:
    def __init__(self, checks, tree):
        self.qa = checks
        self.tree = tree
        info = checks.read("desktop-reader", {"path": str(tree), "metadata_only": True})["data"]
        self.where = {key: info[key] for key in CHECKOUT}
        self.context = dict(self.where, head=info["head"], branch=info["branch"])
        self.refs = catalog(tree)

    def read(self, binary, request, reject=False):
        reply = self.qa.read(binary, request)
        assert reply["ok"] is (not reject), (binary, request.get("scope"), request.get("offset"))
        return reply.get("data")

    def pages(self, label, scope):
        starts = [self.context["head"]]
        if scope["kind"] == "all":
            starts.extend(r["tip"] for r in self.refs.values())
        elif scope["kind"] == "ref":
            starts = [self.refs[scope["name"]]["tip"]]
        rows = walk(self.tree, starts)
        assert len({row["sha"] for row in rows}) == len(rows)
        query = dict(self.context, scope=scope, offset=0)
        if rows:
            # A reachable selection from the final page is valid for restore
            # even when the current page alone cannot authorize a detail.
            query["selection"] = rows[-1]["sha"]
        for offset in range(0, max(1, len(rows)), 100):
            page = self.read(REFS, dict(query, offset=offset))
            if offset == 0:
                assert re.fullmatch("[0-9a-f]{64}", page["snapshot"])
                query["scope"] = dict(scope, snapshot=page["snapshot"])
            assert page["snapshot"] == query["scope"]["snapshot"]
            assert len(page["refs"]) == len(self.refs)
            assert {r["name"]: r for r in page["refs"]} == self.refs
            assert page["commits"] == rows[offset:offset + 100], (label, offset)
            assert page["next"] == (offset + 100 if len(rows) > offset + 100 else None)
            witness = rows[offset + 100] if page["next"] is not None else None
            assert page["next_sha"] == (witness["sha"] if witness else None)
            assert page["next_parents"] == (witness["parents"] if witness else None)
            assert "window" not in page
            assert page["selection_available"] is True
        self.qa.cases[label] = len(rows)
        return query, [r["sha"] for r in rows]

    def detail(self, label, page, sha, offset=0):
        data = self.read(DETAIL, dict(page, selection=sha, offset=offset))
        check_object(self.tree, data, sha, False)
        self.qa.cases[label] = "verified against Git"

    def locate(self, scope, sha, state):
        data = self.read(LOCATE, dict(self.where, scope=scope, sha=sha))
        assert data["state"] == state, (scope, state)
        if state == "available":
            assert data["subject"] == git(self.tree, "show", "-s", "--format=%s", sha).decode().strip()
            assert (data["head"], data["branch"]) == (self.context["head"], self.context["branch"])

    def reject_stale(self, label, page, sha):
        self.read(REFS, page, reject=True)
        self.read(DETAIL, dict(page, selection=sha), reject=True)
        self.qa.reject(label, cues(page, sha))


def verify_catalog_only(browser):
    # A catalog refresh must retain the same verified labels without
    # launching another history walk or looking up a patch.
    tools = browser.qa.root.parent / "catalog-tools"
    tools.mkdir()
    real = shutil.which("git")
    assert real and os.path.isabs(real)
    commands = tools / "commands"
    wrapper = tools / "git"
    wrapper.write_text(f"""#!/bin/sh
set -eu
for arg do
    case "$arg" in
        log|rev-list|diff|diff-tree|for-each-ref) echo "$arg" >> {shlex.quote(str(commands))} ;;
    esac
done
exec {shlex.quote(real)} "$@"
""")
    wrapper.chmod(0o700)
    query = dict(browser.context, scope=HEAD, offset=0)
    with patch.dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"]):
        page = browser.read(REFS, query)
        assert page["commits"] and "log" in commands.read_text().splitlines()
        commands.write_text("")
        labels = browser.read(REFS, dict(query, catalog_only=True))
        assert labels == dict(page, commits=[], next=None, next_sha=None, next_parents=None)
        assert commands.read_text().splitlines() == ["for-each-ref", "for-each-ref"]
    browser.qa.cases["catalog without log walk"] = len(labels["refs"])


def exercise(qa, atlas, linked, comet):
    browser = Browser(qa, atlas)
    verify_catalog_only(browser)
    refs = browser.refs
    assert browser.context["branch"] == "develop"
    assert refs["refs/remotes/origin/HEAD"]["symbolic"] == REMOTE
    assert refs[TAG]["tip"] != refs[TAG]["object"] and refs[ASSET]["tip"] is None
    head, current = browser.pages("checked-out branch", HEAD)
    combined, all_ids = browser.pages("all visible refs", ALL)
    remote, remote_ids = browser.pages("remote main", named(REMOTE))
    _, local = browser.pages("local main", named("refs/heads/main"))
    _, shadow = browser.pages("local origin/main", named("refs/heads/origin/main"))
    release_page, release = browser.pages("release branch", named(RELEASE))
    tag, tagged = browser.pages("annotated release tag", named(TAG))
    browser.pages("lightweight tag", named("refs/tags/v1.0"))
    browser.pages("symbolic remote", named("refs/remotes/origin/HEAD"))
    assert len({current[0], local[0], remote_ids[0], shadow[0], release[0], tagged[0]}) == 6
    assert len(current) > 101 and len(remote_ids) > len(current)
    assert tagged[0] in all_ids and tagged[0] not in release
    hidden = rev(atlas, "refs/stash")
    assert hidden not in all_ids

    # Match a row by subject, then retain its original page and full ID.
    merge = remote_ids[0]
    first, second = git(atlas, "show", "-s", "--format=%P", merge).decode().split()
    page = browser.read(REFS, remote)
    matches = [r["sha"] for r in page["commits"] if "earlier harbor maps" in r["subject"].lower()]
    assert matches == [second] and second not in current
    browser.detail("remote merge first-parent patch", remote, merge)
    browser.detail("subject match on second parent", remote, second)
    browser.detail("row 101", remote, remote_ids[100], 100)
    browser.detail("combined row 101", combined, all_ids[100], 100)
    browser.detail("tag-only commit", tag, tagged[0])
    qa.verify("remote cues", cues(remote, second, first, merge))
    qa.verify("all cues", cues(combined, all_ids[0], all_ids[99]))
    qa.verify("second page cues", cues(dict(remote, offset=100), remote_ids[100]))
    browser.locate(named(REMOTE), second, "available")
    browser.locate(named(REMOTE), remote_ids[100], "available")
    browser.locate(ALL, tagged[0], "available")
    browser.locate(named(RELEASE), tagged[0], "outside_history")
    browser.locate(ALL, hidden, "outside_history")
    browser.locate(ALL, "e" * 40, "missing_commit")

    for page, sha in ((head, second), (tag, release[0]), (combined, hidden),
                      (combined, refs[ASSET]["object"]), (combined, "e" * 40)):
        assert browser.read(REFS, dict(page, selection=sha))["selection_available"] is False
    for invalid in ("release", "origin/main", "--all", "HEAD~1", "refs/stash", ASSET, "refs/heads/absent"):
        browser.read(REFS, dict(remote, scope=named(invalid)), reject=True)
    for changed in ({"offset": 1}, {"scope": named(REMOTE), "offset": 100},
                    {"selection": second[:12]}, {"branch": "main"}, {"head": merge},
                    {"git_dir": linked.context["git_dir"]}, {"instance": comet.context["instance"]}):
        browser.read(REFS, dict(remote, **changed), reject=True)
    browser.read(DETAIL, dict(remote, selection=remote_ids[100]), reject=True)
    browser.read(DETAIL, dict(remote, selection=hidden), reject=True)
    browser.read(DETAIL, dict(remote, scope=named(REMOTE), selection=merge), reject=True)
    browser.read(DETAIL, dict(remote, selection=merge, proof={}), reject=True)
    browser.read(LOCATE, dict(browser.where, scope=remote["scope"], sha=merge), reject=True)
    qa.reject("wrong cue page", cues(remote, remote_ids[100]))
    qa.reject("unsigned cue scope", cues(dict(remote, scope=named(REMOTE)), merge))
    qa.reject("mixed cue scopes", dict(cues(remote, merge), upstream=REMOTE, upstream_tip=merge))
    substituted = dict(remote["scope"], snapshot=combined["scope"]["snapshot"])
    browser.reject_stale("scope substitution", dict(remote, scope=substituted), second)

    # Retagging the same peeled commit still changes which tag was reviewed.
    git(atlas, "update-ref", TAG, tagged[0], refs[TAG]["object"])
    browser.reject_stale("retagged", tag, tagged[0])
    # Changes outside a single ref do not invalidate that ref's cursor.
    browser.detail("independent ref after retag", remote, second)
    browser.reject_stale("catalog changed", combined, second)
    git(atlas, "update-ref", REMOTE, first, merge)
    browser.reject_stale("remote advanced or rewound", remote, first)
    browser.locate(named(REMOTE), merge, "outside_history")
    git(atlas, "update-ref", "-d", RELEASE, release[0])
    browser.read(REFS, dict(remote, scope=named(RELEASE)), reject=True)
    browser.reject_stale("deleted branch", release_page, release[0])
    browser.read(LOCATE, dict(browser.where, scope=named(RELEASE), sha=release[0]), reject=True)


def edge_cases(qa, empty, comet):
    unborn = Browser(qa, empty)
    assert unborn.context["head"] is None
    unborn.pages("unborn HEAD", HEAD)
    unborn.pages("empty union", ALL)
    # An unborn branch may coexist with a tag-only root.
    tree = git(empty, "write-tree").decode().strip()
    orphan = git(empty, "commit-tree", tree, "-m", "Standalone release").decode().strip()
    git(empty, "update-ref", TAG, orphan)
    unborn = Browser(qa, empty)
    unborn.pages("unborn HEAD with tag", HEAD)
    page, ids = unborn.pages("unborn union with tag", ALL)
    assert ids == [orphan]
    unborn.detail("unborn tag detail", page, orphan)
    qa.verify("unborn tag cues", cues(page, orphan))

    old = comet.context["head"]
    detached = git(comet.tree, "commit-tree", "HEAD^{tree}", "-p", old, "-m", "Detached work").decode().strip()
    git(comet.tree, "update-ref", "--no-deref", "HEAD", detached, old)
    checkout = Browser(qa, comet.tree)
    assert checkout.context["branch"] is None
    page, ids = checkout.pages("detached union", ALL)
    assert ids[0] == detached
    checkout.detail("detached detail", page, detached)
    # A broken visible ref must not silently yield an incomplete catalog.
    (comet.tree / ".git/refs/heads/broken").write_text("f" * 40 + "\n")
    checkout.read(REFS, dict(page, scope=ALL), reject=True)


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    create(root)
    qa = Checks(root)
    atlas, comet, linked, empty = (root / name for name in TABS)
    peer = Browser(qa, linked)
    peer.pages("linked HEAD", HEAD)
    other = Browser(qa, comet)
    exercise(qa, atlas, peer, other)
    edge_cases(qa, empty, other)
    (output / "results.json").write_text(json.dumps(qa.cases, indent=2) + "\n")
    print(f"Verified {len(qa.cases)} scoped history cases and read-only Git fingerprints.")


if __name__ == "__main__":
    run(qa_output())
