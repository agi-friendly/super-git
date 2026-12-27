"""Exercise removal and staging previews without executing or undoing a plan."""

import json
import os
from pathlib import Path
import shutil
import subprocess

from discovery_fixture import snapshot
from dogfood import CHECKOUT, qa_output
from fixture import commit, git
from verify_commit import init_repo


BIN = Path(os.environ.get("CARGO_TARGET_DIR", CHECKOUT / "target")).resolve() / "debug"
IDENTITY_CHANGED = "Repository identity changed"
HIDDEN = "target_has_unverified_index_entries"


class Checks:
    def __init__(self, output):
        self.root = output / "repos"
        home = self.root / ".home"
        tmp = output / "tmp"
        home.mkdir(parents=True)
        tmp.mkdir()
        self.env = dict(
            PATH=os.environ["PATH"], HOME=str(home), XDG_CONFIG_HOME=str(home),
            TMPDIR=str(tmp), SUPER_GIT_HOME=str(home / "cli"),
            SUPER_GIT_DESKTOP_HOME=str(home / "desktop"), GIT_CONFIG_NOSYSTEM="1",
            GIT_CONFIG_GLOBAL=os.devnull, GIT_ALLOW_PROTOCOL="", GIT_NO_LAZY_FETCH="1",
            GIT_TERMINAL_PROMPT="0",
        )
        self.results = {}

    def read(self, name, cwd, args, request=None):
        # A refusal alone is insufficient. Neither the original nor the
        # replacement may receive a lock, receipt, index or working-file edit.
        before = snapshot(self.root)
        try:
            reply = subprocess.check_output(
                args, env=self.env, cwd=cwd, timeout=20,
                input=json.dumps(request).encode() if request is not None else None,
            )
        finally:
            assert snapshot(self.root) == before, f"{name} modified the fixture"
        data = json.loads(reply)
        self.results[name] = dict(ok=data["ok"], unchanged_entries=len(before))
        return data

    def removal(self, main, tree, expected):
        command = [BIN / "super-git", "preview", "worktree-remove", "--worktree", tree]
        reply = self.read(tree.name, main, command)
        assert reply["ok"], reply
        plan = reply["data"]
        assert plan["action"]["options"]["worktree"] == str(tree)
        execution = plan["execution"]
        codes = [item["code"] for item in execution["blocked_reasons"]]
        clean = expected is None
        self.results[tree.name].update(status=execution["status"], codes=codes)
        assert codes == ([] if clean else [expected]), (tree.name, codes)
        assert execution["status"] == ("preview_only" if clean else "blocked")
        assert execution["execute_supported"] is clean
        assert plan["target_state"]["working_tree"]["clean"] is clean
        conditions = {item["code"]: item["status"] for item in plan["preconditions"]}
        assert conditions["target_clean_including_ignored"] == ("passed" if clean else "blocked")

    def request(self, name, tree):
        page = self.read(name, self.root, [BIN / "examples/desktop-reader"],
                         dict(path=str(tree), metadata_only=True, include_changes=True))["data"]
        assert page["instance"] and page["path"] == str(tree)
        keys = ("path", "git_dir", "family", "branch", "head", "instance", "member_id")
        identity = {key: page[key] for key in keys}
        return dict(identity, selected=["guide.md"])

    def stage(self, name, data, reason=None):
        reply = self.read(name, self.root, [BIN / "examples/desktop-stage"],
                          dict(action="preview", input=data))
        if reason:
            assert not reply["ok"] and "data" not in reply, name
            assert reason in reply["error"]["message"], reply
            self.results[name]["refusal"] = reason
            return
        assert reply["ok"], reply
        plan = reply["data"]
        assert plan["plan_id"] and not plan["review"]["blockers"]
        assert plan["review"]["paths"] == data["selected"]
        assert plan["review"]["remaining_staged"] == ["notes.md"]
        assert "+Working addition" in plan["review"]["patch"]
        self.results[name]["plan_id"] = plan["plan_id"]
        return plan


def verify_removal(checks, main):
    for label, flag, expected in (
        ("clean", None, None),
        ("visible", None, "target_has_unstaged_changes"),
        ("assume", "--assume-unchanged", HIDDEN),
        ("skip", "--skip-worktree", HIDDEN),
    ):
        tree = checks.root / label
        git(main, "worktree", "add", "-q", "-b", label, str(tree))
        if flag:
            git(tree, "update-index", flag, "--", "guide.md")
        if expected:
            (tree / "guide.md").write_bytes(b"Private local work\n")
            assert git(tree, "show", "HEAD:guide.md") != (tree / "guide.md").read_bytes()
        status = git(tree, "status", "--porcelain=v1", "--ignored", "-z")
        assert status == (b" M guide.md\0" if label == "visible" else b""), label
        entry = git(tree, "ls-files", "-v", "-z", "--", "guide.md")
        tag = {"assume": b"h", "skip": b"S"}.get(label, b"H")
        assert entry == tag + b" guide.md\0", label
        checks.removal(main, tree, expected)
        checks.results[label].update(git_tag=tag.decode(), git_status_empty=not status)

    # A real sparse checkout has nothing to lose at an omitted path.
    # Start empty so the fixture never needs to remove a working file.
    sparse = checks.root / "sparse"
    git(main, "worktree", "add", "-q", "-b", "sparse", "--no-checkout", str(sparse))
    git(sparse, "sparse-checkout", "set", "--no-cone", "/kept.md")
    git(sparse, "read-tree", "-mu", "HEAD")
    assert git(sparse, "ls-files", "-v", "-z") == b"S guide.md\0H kept.md\0"
    assert not (sparse / "guide.md").exists() and (sparse / "kept.md").is_file()
    checks.removal(main, sparse, None)


def verify_instances(checks, main):
    (main / "notes.md").write_bytes(b"Unrelated staged notes\n")
    git(main, "add", "--", "notes.md")
    (main / "guide.md").write_bytes(b"Working addition\n")
    original = checks.request("original-reader", main)
    first = checks.stage("original-review", original)
    legacy = original.copy()
    del legacy["instance"]
    checks.stage("missing-instance", legacy, "missing field `instance`")
    checks.stage("empty-instance", dict(original, instance=""), IDENTITY_CHANGED)

    # Move only this disposable repository's metadata aside. Copying it
    # preserves branch, HEAD, index and file content at the original path.
    old = checks.root / "previous-admin"
    admin = main / ".git"
    admin.rename(old)
    shutil.copytree(old, admin)
    assert (old / "index").read_bytes() == (admin / "index").read_bytes()
    current = checks.request("replacement-reader", main)
    assert current["instance"] != original["instance"]
    assert current["member_id"] != original["member_id"]
    assert current == dict(original, instance=current["instance"], member_id=current["member_id"])
    checks.stage("stale-instance", original, IDENTITY_CHANGED)
    second = checks.stage("replacement-review", current)
    assert first["review"] == second["review"]
    assert first["plan_id"] != second["plan_id"]


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    checks = Checks(output)
    main = checks.root / "primary"
    init_repo(main)
    commit(main, "guide.md", "Original guide", 1)
    commit(main, "kept.md", "Original kept", 2)
    verify_removal(checks, main)
    verify_instances(checks, main)
    (output / "results.json").write_text(json.dumps(checks.results, indent=2) + "\n")
    print(f"Verified {len(checks.results)} read-only calls across CLI, reader and staging previews.")


if __name__ == "__main__":
    run(qa_output())
