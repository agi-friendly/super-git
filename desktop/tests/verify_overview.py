"""Check the bundled Repo Space overview and incoming readers with local Git only."""

from datetime import datetime, timezone
import json
from pathlib import Path

from dogfood import qa_output
from fixture import commit, git
from morning_fixture import TABS, create
from verify_commit import init_repo, invoke
from verify_history_reader import check_object
from verify_locate import snapshot


OVERVIEW = "desktop-overview"
INCOMING = "desktop-incoming"
IDENTITY = ("path", "git_dir", "family", "instance", "member_id")
PIN = IDENTITY + ("branch", "head", "upstream", "upstream_tip")
COUNTS = ("staged", "unstaged", "untracked", "conflicts")


def counts(tree):
    # Use porcelain v2 as an independent oracle for the reader's v1 parser.
    raw = git(tree, "status", "--porcelain=v2", "-z", "--untracked-files=all")
    records = iter(raw.split(b"\0"))
    result = dict.fromkeys(COUNTS, 0)
    for row in records:
        if not row:
            continue
        if row.startswith(b"? "):
            result["untracked"] += 1
        elif row.startswith(b"u "):
            result["conflicts"] += 1
        else:
            assert row[:1] in (b"1", b"2")
            x, y = row.split(b" ", 2)[1].decode()
            result["staged"] += x != "."
            result["unstaged"] += y != "."
            if row.startswith(b"2 "):
                next(records)  # original name of the moved file
    return result


def history_rows(tree, *args):
    # Read all display fields independently from Git, including the original
    # time zones. NUL framing preserves tabs and commits with empty subjects.
    fmt = "--format=%H%x00%P%x00%an%x00%aI%x00%cn%x00%cI%x00%cs%x00%ct%x00%s"
    raw = git(tree, "log", "--topo-order", "-z", fmt, *args, "--")
    fields = raw.decode().split("\0")
    assert fields.pop() == "" and len(fields) % 9 == 0
    rows = []
    for i in range(0, len(fields), 9):
        sha, parents, author, authored, committer, committed, date, stamp, subject = fields[i:i + 9]
        rows.append(dict(sha=sha, parents=parents.split(), author=author, authored_at=authored,
                         committer=committer, committed_at=committed, date=date,
                         timestamp=int(stamp), subject=subject))
    return rows


def history(tree, revision):
    return history_rows(tree, "-50", revision)


def compare(tree, page):
    upstream = git(tree, "rev-parse", "--symbolic-full-name", "@{upstream}").decode().strip()
    assert page["upstream"] == upstream
    assert page["upstream_tip"] == git(tree, "rev-parse", upstream).decode().strip()
    sides = git(tree, "rev-list", "--count", "--left-right", "HEAD...@{upstream}")
    assert (page["ahead"], page["behind"]) == tuple(map(int, sides.split()))
    assert page["incoming"] == history(tree, "HEAD..@{upstream}")
    assert page["comparison_error"] is None
    # The reflog records a local ref update. Neither the commit date nor the
    # current wall clock is an acceptable fallback when the log is missing.
    entry = git(tree, "reflog", "show", "-1", "--date=unix", "--format=%gD", upstream).decode().strip()
    updated = int(entry.rsplit("@{", 1)[1][:-1]) if entry else None
    assert page["ref_updated_at"] == updated


def incoming(page, index=0):
    return {key: page[key] for key in PIN} | {"sha": page["incoming"][index]["sha"]}


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    create(root)
    atlas, comet, beacon, review = (root / name for name in TABS)
    cases = {}

    def read(label, binary, request, reject=False):
        # Snapshot separately around each call. Only deliberate fixture edits
        # between calls may move a ref or change a file, index or reflog.
        before = snapshot(root)
        response = invoke(root / ".home", binary, request)
        assert snapshot(root) == before, f"{label} changed the fixture"
        assert response["ok"] is (not reject), label
        cases[label] = "refused" if reject else "verified"
        return response.get("data")

    def overview(label, tree, tracking, branch="main", operation=None):
        page = read(label, OVERVIEW, {"path": str(tree)})
        assert page["path"] == str(tree) and page["instance"] and page["family"] and page["member_id"]
        assert page["git_dir"] == git(tree, "rev-parse", "--absolute-git-dir").decode().strip()
        assert page["branch"] == branch and page["operation"] == operation
        assert page["tracking"] == tracking, label
        assert page["status_error"] is None
        assert {key: page[key] for key in COUNTS} == counts(tree)
        if tracking == "unborn":
            assert page["head"] is None and not page["recent"]
        else:
            assert page["head"] == git(tree, "rev-parse", "HEAD").decode().strip()
            assert page["recent"] == history(tree, "HEAD")
        if tracking in ("remote", "local"):
            compare(tree, page)
        else:
            assert page["ahead"] is None and page["behind"] is None
            assert page["incoming"] == [] and page["upstream_tip"] is None
            assert page["ref_updated_at"] is None
        return page

    def detail(label, page, index=0):
        request = incoming(page, index)
        result = read(label, INCOMING, request)
        check_object(Path(page["path"]), result, request["sha"], False)
        return result

    def refuse(label, request):
        read(label, INCOMING, request, reject=True)

    a = overview("diverged", atlas, "remote")
    b = overview("behind", comet, "remote")
    c = overview("ahead", beacon, "remote")
    update = int(datetime(2026, 12, 24, 14, tzinfo=timezone.utc).timestamp())
    for page, expected in ((a, (1, 3)), (b, (0, 2)), (c, (2, 0))):
        assert (page["ahead"], page["behind"]) == expected
        assert page["ref_updated_at"] == update
        for index in range(len(page["incoming"])):
            detail(f"{page['name']} incoming {index + 1}", page, index)
    assert len(a["recent"]) == 50
    assert all(c[key] == 0 for key in COUNTS)
    first, second = a["incoming"][0], b["incoming"][0]
    assert all(first[key] == second[key] for key in ("subject", "author", "timestamp"))
    assert first["sha"] != second["sha"]

    missing = overview("missing tracking ref", review, "missing", "review")
    assert missing["upstream"] == "refs/remotes/origin/review" and missing["comparison_error"]
    assert a["family"] == missing["family"] and a["instance"] == missing["instance"]
    assert a["git_dir"] != missing["git_dir"]
    assert a["member_id"] != missing["member_id"]
    notes = root / "Atlas Notes"
    overview("no upstream", notes, "none", "notes")
    git(notes, "config", "branch.notes.remote", ".")
    for ref in ("refs/heads/main", "refs/heads/review"):
        git(notes, "config", "--add", "branch.notes.merge", ref)
    ambiguous = overview("ambiguous upstream", notes, "unknown", "notes")
    assert ambiguous["comparison_error"]
    empty = root / "empty"
    initial = overview("unborn", empty, "unborn")
    pinned = {key: a[key] for key in IDENTITY}
    assert read("pinned", OVERVIEW, pinned) == a
    read("incomplete checkout identity", OVERVIEW, {k: v for k, v in pinned.items() if k != "member_id"}, reject=True)
    read("sibling generation", OVERVIEW, dict(pinned, member_id=missing["member_id"]), reject=True)
    for key in ("family", "instance", "git_dir"):
        read("wrong overview " + key, OVERVIEW, dict(pinned, **{key: b[key]}), reject=True)

    request = incoming(a)
    ancestor = git(atlas, "merge-base", "HEAD", "@{upstream}").decode().strip()
    for label, oid in (("abbreviation", first["sha"][:12]), ("revision option", "--help"),
                       ("current tip", a["head"]), ("shared ancestor", ancestor),
                       ("other checkout tip", missing["head"]), ("other repository", second["sha"])):
        refuse(label, dict(request, sha=oid))
    for key in ("branch", "head", "instance", "git_dir", "family", "member_id", "upstream_tip"):
        forged = missing[key] if key == "branch" else b[key]
        assert forged != request[key]
        refuse("wrong incoming " + key, dict(request, **{key: forged}))
    refuse("unexpected proof", dict(request, proof={}))
    refuse("missing identity", {k: v for k, v in request.items() if k != "instance"})

    # Keep the chosen SHA reachable while changing exactly one pinned end.
    head = git(atlas, "commit-tree", "HEAD^{tree}", "-p", a["head"], "-m", "Later edit").decode().strip()
    git(atlas, "update-ref", "HEAD", head, a["head"])
    refuse("HEAD advanced", request)
    a = overview("new local tip", atlas, "remote")
    request = incoming(a, -1)
    tip = a["upstream_tip"]
    for step in range(48):
        tip = git(atlas, "commit-tree", tip + "^{tree}", "-p", tip, "-m", f"Later note {step}").decode().strip()
    git(atlas, "update-ref", a["upstream"], tip, a["upstream_tip"], step=3000)
    refuse("tracking tip advanced", request)
    a = overview("bounded incoming", atlas, "remote")
    assert a["behind"] == 51 and len(a["incoming"]) == 50
    detail("incoming row 50", a, -1)
    refuse("incoming row 51", dict(incoming(a), sha=request["sha"]))

    # A newly configured upstream can point to the very same object.
    previous = incoming(b)
    git(comet, "update-ref", "--create-reflog", "refs/heads/supply", b["upstream_tip"])
    git(comet, "config", "branch.main.remote", ".")
    git(comet, "config", "branch.main.merge", "refs/heads/supply")
    local = overview("local upstream", comet, "local")
    assert local["upstream_tip"] == b["upstream_tip"]
    refuse("old upstream name", previous)
    known_detail = detail("local incoming", local)
    (comet / ".git/logs/refs/heads/supply").rename(root / "saved-reflog")
    local = overview("no reflog", comet, "local")
    assert local["ref_updated_at"] is None
    git(comet, "branch", "-m", "renamed")
    refuse("branch renamed", incoming(local))
    local = overview("renamed branch", comet, "local", "renamed")

    # A filter or external diff command must never be run by either reader.
    # If invoked, the sentinel would be visible in the isolated home snapshot.
    noisy = 'printf invoked > "$HOME/unexpected-filter"; exit 1'
    (comet / ".gitattributes").write_text("*.md filter=noisy diff=noisy\n")
    for key in ("filter.noisy.clean", "diff.noisy.textconv", "diff.external"):
        git(comet, "config", key, noisy)
    # The app opens its ordinary log before presenting the overview. Both
    # startup and detail helpers must survive persistent Trace2 settings.
    (root / ".home" / ".gitconfig").write_text(
        f'[trace2]\n    eventTarget = "{root / ".home" / "unexpected-events"}"\n')
    startup = read("startup filter blocked", "desktop-reader", {"path": str(comet), "include_changes": True})
    assert startup["changes"] is None and "filter" in startup["changes_error"].lower()
    assert startup["commits"] == history(comet, "HEAD")
    filtered = read("filter blocked", OVERVIEW, {"path": str(comet)})
    assert filtered["status_error"] and "filter" in filtered["status_error"].lower()
    assert all(filtered[key] is None for key in COUNTS)
    assert filtered["incoming"] == local["incoming"]
    assert read("filter-safe detail", INCOMING, incoming(local)) == known_detail

    # Deliberately remove comparison completeness. A shallow walk is not a
    # zero count, and no cached incoming row should be offered from it.
    (atlas / ".git/shallow").write_text(a["head"] + "\n")
    shallow = read("shallow comparison", OVERVIEW, pinned)
    assert shallow["comparison_error"] and shallow["incoming"] == []
    assert shallow["ahead"] is None and shallow["behind"] is None
    refuse("shallow detail", incoming(a))

    git(beacon, "switch", "-q", "--detach", "HEAD")
    detached = overview("detached", beacon, "detached", None)
    git(beacon, "config", "core.fsmonitor", noisy)
    assert read("monitor suppressed", OVERVIEW, {"path": str(beacon)}) == detached
    git(beacon, "config", "status.relativePaths", "invalid-boolean")
    broken = read("status failure", OVERVIEW, {"path": str(beacon)})
    assert broken["status_error"] and all(broken[key] is None for key in COUNTS)
    assert broken["recent"] == detached["recent"]

    conflict = root / "conflict"
    init_repo(conflict)
    for step in range(3):
        commit(conflict, "route.md", f"Revision {step}", step)
    git(conflict, "read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1")
    (conflict / ".git/MERGE_HEAD").write_bytes(git(conflict, "rev-parse", "HEAD~1"))
    assert overview("merge conflict", conflict, "none", operation="merging")["conflicts"] == 1

    empty.rename(root / "retired")
    old = {key: initial[key] for key in IDENTITY}
    read("missing folder", OVERVIEW, old, reject=True)
    init_repo(empty)
    read("reused folder", OVERVIEW, old, reject=True)
    (output / "results.json").write_text(json.dumps(cases, indent=2) + "\n")
    print(f"Verified {len(cases)} overview and incoming cases, including complete checkout fingerprints.")


if __name__ == "__main__":
    run(qa_output())
