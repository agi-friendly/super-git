"""Compare the bundled Changes helper with Git and expire real whole-file reviews."""

import json
import os
import shlex
import subprocess
from pathlib import Path

from changes_fixture import (BINARY, DELETED, LARGE, MIXED, ORIGINAL, OTHER, RENAMED,
                             UNTRACKED, create, snapshot, version)
from dogfood import qa_output
from fixture import git
from verify_commit import BIN, execute
from verify_filter_safety import changes_as_porcelain, driver, executable


CHANGES = "desktop-changes"
READER = "desktop-reader"
STAGE = "desktop-stage"
COMMIT = "desktop-commit"


def identity(page):
    return {key: page[key] for key in ("path", "git_dir", "family", "instance", "member_id", "branch", "head")}


def query(page, path, side):
    row, = [r for r in page["changes"] if r["path"] == path]
    return dict(identity(page), change=row, side=side)


class Checks:
    def __init__(self, root, tools, mixed_only=False):
        self.root = root
        self.tools = tools
        self.target, self.sibling = create(root, mixed_only=mixed_only)
        self.home = root / ".home"
        self.results = {}

    def check(self, label, request, *, binary=CHANGES, refuse=False):
        assert label not in self.results
        env = {
            "PATH": os.environ["PATH"], "HOME": str(self.home), "XDG_CONFIG_HOME": str(self.home),
            "TMPDIR": str(self.home), "SUPER_GIT_DESKTOP_HOME": str(self.home / "desktop"),
            "SUPER_GIT_HOME": str(self.home / "cli"), "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_ALLOW_PROTOCOL": "", "GIT_TERMINAL_PROMPT": "0",
        }
        before = snapshot(self.root)
        result = subprocess.run([self.tools / binary], cwd=self.home, env=env,
                                input=json.dumps(request).encode(), stdout=subprocess.PIPE,
                                timeout=30, check=True)
        assert before == snapshot(self.root), f"{label} changed the Git or working files"
        reply = json.loads(result.stdout)
        if refuse:
            assert reply["ok"] is False and "data" not in reply, label
            message = reply["error"]["message"]
            assert message and "SENTINEL" not in message, label
            self.results[label] = "refused"
            return message
        assert reply["ok"] is True, (label, reply.get("error"))
        self.results[label] = "verified"
        data = reply["data"]
        if binary != CHANGES:
            return data
        assert set(data) == {"path", "side", "patch"}, label
        assert data["side"] == request["side"] and data["path"] == request["change"]["path"], label
        return data["patch"]

    def read(self, tree):
        request = dict(path=str(tree), include_changes=True, metadata_only=True)
        page = self.check(tree.name, request, binary=READER)
        status = git(tree, "status", "--porcelain=v1", "-z", "--untracked-files=all", "--renames")
        assert changes_as_porcelain(page["changes"]) == status
        return page

    def compare(self, page, path, side):
        tree = Path(page["path"])
        request = query(page, path, side)
        patch = self.check(f"{tree.name} {side} {path}", request)
        paths = [path]
        if request["change"]["original"]:
            paths.insert(0, request["change"]["original"])
        args = ["--cached"] if side == "staged" else []
        expected = git(tree, "--literal-pathspecs", "-c", "core.quotePath=false", "diff",
                       "--full-index", "--no-ext-diff", "--no-textconv", "--find-renames=50%",
                       *args, "--", *paths)
        assert expected and patch.encode() == expected, (tree.name, path, side)
        return patch


def compare_versions(qa):
    target = qa.target
    main = qa.read(target)
    linked = qa.read(qa.sibling)
    assert main["head"] == linked["head"] and main["instance"] == linked["instance"]
    assert main["member_id"] != linked["member_id"]
    assert git(target, "show", "HEAD:" + MIXED) == version("A0", "B0")
    assert git(target, "show", ":" + MIXED) == version("A1", "B0")
    assert (target / MIXED).read_bytes() == version("A2", "B1")
    staged = qa.compare(main, MIXED, "staged")
    working = qa.compare(main, MIXED, "unstaged")
    assert "-A0\n+A1\n" in staged and "A2" not in staged and "B1" not in staged
    assert "-A1\n+A2\n" in working and "-B0\n+B1\n" in working and working.count("\n@@ ") == 2
    assert "+Sibling\n" in qa.compare(linked, MIXED, "unstaged")
    assert ORIGINAL in qa.compare(main, RENAMED, "staged")
    assert "-Closed entrance" in qa.compare(main, DELETED, "unstaged")
    assert "Binary files" in qa.compare(main, BINARY, "unstaged")
    new = query(main, UNTRACKED, "unstaged")
    raw = qa.check("raw untracked", new)
    assert "Untracked" in raw and raw.endswith("+" + (target / UNTRACKED).read_text())
    assert "1 MiB" in qa.check("oversize patch", query(main, LARGE, "unstaged"), refuse=True)
    qa.check("no staged version", dict(new, side="staged"), refuse=True)
    qa.check("no working edit", query(main, RENAMED, "unstaged"), refuse=True)


def check_boundaries(qa):
    main = qa.read(qa.target)
    linked = qa.read(qa.sibling)
    request = query(main, MIXED, "unstaged")
    for key in ("git_dir", "branch", "member_id", "path"):
        qa.check(f"other checkout {key}", dict(request, **{key: linked[key]}), refuse=True)
    for key in ("instance", "family", "head"):
        qa.check("stale " + key, dict(request, **{key: "0" * len(main[key])}), refuse=True)
    qa.check("write flag", dict(request, confirmed=True), refuse=True)
    for path in ("routes", "../Map Review/" + MIXED, "*.md"):
        qa.check("nonliteral " + path, dict(request, change=dict(request["change"], path=path)), refuse=True)
    rename = query(main, RENAMED, "staged")
    qa.check("wrong source", dict(rename, change=dict(rename["change"], original=OTHER)), refuse=True)
    # A stale untracked row may still have the same status after replacement.
    outside = qa.root / "outside"
    outside.write_text("SENTINEL\n")
    file = qa.target / UNTRACKED
    new = query(main, UNTRACKED, "unstaged")
    file.write_bytes(b"x" * (1024 * 1024 + 1))
    assert "1 MiB" in qa.check("oversize untracked", new, refuse=True)
    file.write_bytes(b"\xff")
    assert "UTF-8" in qa.check("non-UTF-8 untracked", new, refuse=True)
    file.rename(qa.root / "non-text")
    file.symlink_to(outside)
    qa.check("linked file", new, refuse=True)
    git(qa.target, "add", "--", MIXED)
    qa.check("stale porcelain", query(main, MIXED, "staged"), refuse=True)
    (qa.target / LARGE).write_bytes(b"x" * (8 * 1024 * 1024 + 1))
    assert "8 MiB" in qa.check("oversize input", query(main, LARGE, "unstaged"), refuse=True)


def check_filters(qa):
    # An installed but unused driver remains harmless. Once an attribute
    # matches, neither side may silently compare raw bytes or run the driver.
    page = qa.read(qa.target)
    sentinel = qa.root / "filter-ran"
    program = qa.home / "SENTINEL"
    executable(program, f": > {shlex.quote(str(sentinel))}\nexit 1\n")
    (qa.home / ".gitconfig").write_text(driver(program))
    qa.compare(page, MIXED, "unstaged")
    (qa.target / ".gitattributes").write_text("*.md filter=lfs\n")
    for side in ("staged", "unstaged"):
        reason = qa.check("filtered " + side, query(page, MIXED, side), refuse=True)
        assert "filter" in reason.lower(), reason
    assert not sentinel.exists()


def check_drift(qa, change_index):
    page = qa.read(qa.target)
    stage = dict(identity(page), selected=[MIXED])
    commit = dict(stage, message="Update the first stop", scope="selected")
    plans = {}
    for binary, data in ((STAGE, stage), (COMMIT, commit)):
        plan = qa.check(binary + " preview", dict(action="preview", input=data), binary=binary)
        review = plan["review"]
        assert not review["blockers"] and review["remaining_staged"] == [OTHER]
        plans[binary] = execute(data, plan["plan_id"])
        if binary == STAGE:
            assert review["overwrites"] == [MIXED] and "-B0\n+B1\n" in review["patch"]
            assert "replace" in qa.check("replacement approval missing", plans[binary],
                                         binary=binary, refuse=True).lower()
            plans[binary]["replace_staged"] = True
        else:
            assert "-A0\n+A1\n" in review["staged_diff"] and "A2" not in review["staged_diff"]
    # The same paths are still MM. A status-only approval would miss either change.
    if change_index:
        # A different tool restages an unrelated file and leaves its edits on disk.
        working = (qa.target / OTHER).read_bytes()
        (qa.target / OTHER).write_bytes(b"Another staged version\n")
        git(qa.target, "add", "--", OTHER)
        (qa.target / OTHER).write_bytes(working)
        assert git(qa.target, "show", ":" + OTHER) == b"Another staged version\n"
    else:
        (qa.target / MIXED).write_bytes(version("A3", "B2"))
    assert changes_as_porcelain(page["changes"]) == git(qa.target, "status", "--porcelain=v1", "-z")
    for binary, request in plans.items():
        message = qa.check(binary + " after drift", request, binary=binary, refuse=True)
        assert "expired" in message.lower(), message
    assert git(qa.target, "show", ":" + MIXED) == version("A1", "B0")
    expected = version("A2", "B1") if change_index else version("A3", "B2")
    assert (qa.target / MIXED).read_bytes() == expected


def run(output, tools=BIN):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    qa = Checks(output / "repos", tools)
    before = snapshot(qa.root)
    (output / "before.json").write_text(json.dumps(before, sort_keys=True, indent=2) + "\n")
    compare_versions(qa)
    after = snapshot(qa.root)
    (output / "after.json").write_text(json.dumps(after, sort_keys=True, indent=2) + "\n")
    assert before == after
    # Leave this comparison fixture intact for independent inspection.
    boundaries = Checks(output / "boundaries", tools)
    check_boundaries(boundaries)
    filters = Checks(output / "filters", tools, mixed_only=True)
    check_filters(filters)
    report = dict(comparisons=qa.results, boundaries=boundaries.results, filters=filters.results)
    for name, change_index in (("working-drift", False), ("index-drift", True)):
        approvals = Checks(output / name, tools, mixed_only=True)
        check_drift(approvals, change_index)
        report[name] = approvals.results
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified {sum(map(len, report.values()))} Changes requests with unchanged Git fingerprints.")


if __name__ == "__main__":
    run(qa_output())
