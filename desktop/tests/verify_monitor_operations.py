"""Check version refusal, approved writes and recovery on a disposable linked checkout."""

from collections import Counter
import json
import os
from pathlib import Path
import shlex
import subprocess

import monitor_index
from discovery_fixture import snapshot
from dogfood import qa_output
from fixture import git
from verify_commit import BIN, MESSAGE, execute
from verify_discovery_parity import family
from verify_filter_safety import executable
from verify_monitor_settings import BOTH, Checks


def old_git(checks, stage, commit):
    # Simulate an older Git parser. Never run a legacy binary that could
    # interpret the literal "false" as a hook filename.
    output = checks.root.parent
    stub = output / "legacy"
    stub.mkdir()
    log = output / "legacy-calls"
    executable(stub / "git", f"""\
record={shlex.quote(str(log))}
for arg do
    if [ "$arg" = --no-lazy-fetch ]; then
        echo rejected >> "$record"
        echo 'unknown option: --no-lazy-fetch' >&2
        exit 129
    fi
done
echo fallback >> "$record"
exit 125
""")
    env = dict(checks.env, PATH=str(stub) + os.pathsep + checks.env["PATH"])
    before = snapshot(checks.root)
    request = {"path": stage["path"]}
    for helper, payload in (
        ("desktop-catalog", request),
        ("desktop-reader", dict(request, include_changes=True)),
        ("desktop-overview", request),
        ("desktop-stage", dict(action="preview", input=stage)),
        ("desktop-commit", dict(action="preview", input=commit)),
    ):
        result = subprocess.check_output([BIN / helper], input=json.dumps(payload).encode(),
                                         env=env, cwd=checks.home, timeout=20)
        assert not json.loads(result)["ok"], helper
    assert log.read_text().splitlines() == ["rejected"] * 5
    assert snapshot(checks.root) == before


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    checks = Checks(output, allow_writes=True)
    main, tree = family(checks.root / "routes", False)
    git(main, "config", "user.name", "Atlas Demo")
    git(main, "config", "user.email", "demo@example.invalid")
    git(tree, "-c", "core.fsmonitor=false", "update-index", "--untracked-cache")
    admin = Path(git(tree, "rev-parse", "--absolute-git-dir").decode().strip())
    monitor_index.record_sources(output, {tree: admin})
    config = main / ".git/config"
    config.write_bytes(config.read_bytes() + BOTH.encode())
    settings = config.read_bytes()
    page = checks.read("desktop-reader", dict(path=str(tree), include_changes=True), status=True)
    assert page["git_dir"] == str(admin)
    index = admin / "index"
    assert b"UNTR" in index.read_bytes()
    target = {key: page[key] for key in ("path", "family", "git_dir", "instance", "member_id", "branch", "head")}
    stage = dict(target, selected=["sketch.txt"])
    commit = dict(stage, message=MESSAGE, scope="selected", instance=page["instance"])
    old_git(checks, stage, commit)

    def oracle(*args):
        return git(tree, "--no-lazy-fetch", "-c", "core.fsmonitor=false",
                   "-c", "core.untrackedCache=false", *args)

    def preview(tool, data):
        plan = checks.read(tool, dict(action="preview", input=data), status=True)
        assert not plan["review"]["blockers"]
        return execute(data, plan["plan_id"])

    def approve(tool, request):
        response = subprocess.check_output([BIN / tool], input=json.dumps(request).encode(),
                                           env=checks.env, cwd=checks.home, timeout=45)
        reply = json.loads(response)
        assert reply["ok"], tool
        assert not checks.sentinel.exists() and not (output / "unsafe").exists()
        return reply["data"]

    # Reads and previews retain the real cache bytes. Allow an index
    # replacement only when staging this exact selection is confirmed.
    primary = main / ".git/index"
    original_primary = primary.read_bytes()
    original_files = snapshot(tree)
    refs = snapshot(main / ".git/refs")
    logs = snapshot(main / ".git/logs")
    ref = Path("heads") / target["branch"]
    original_index = index.read_bytes()
    guide = oracle("show", ":guide.md")
    token = preview("desktop-stage", stage)
    assert index.read_bytes() == original_index
    config.write_bytes(settings + b"[core]\n fsmonitor = ./other-monitor\n")
    checks.read("desktop-stage", token, refused=True)
    config.write_bytes(settings)
    assert index.read_bytes() == original_index
    approve("desktop-stage", preview("desktop-stage", stage))
    staged = index.read_bytes()
    assert staged != original_index
    # Git creates and releases a verification lock alongside the target
    # branch. Only that directory's mtime can change during an approved add.
    after_stage = snapshot(main / ".git/refs")
    assert refs.keys() == after_stage.keys()
    for path, values in refs.items():
        if path == ref.parent:
            assert values[:2] == after_stage[path][:2] and values[3:] == after_stage[path][3:]
        else:
            assert values == after_stage[path], path
    assert snapshot(main / ".git/logs") == logs
    assert oracle("rev-parse", "HEAD").decode().strip() == target["head"]
    assert oracle("show", ":sketch.txt") == (tree / "sketch.txt").read_bytes()
    assert oracle("show", ":guide.md") == guide
    assert snapshot(tree) == original_files

    token = preview("desktop-commit", commit)
    config.write_bytes(settings + b"[core]\n untrackedCache = keep\n")
    checks.read("desktop-commit", token, refused=True)
    config.write_bytes(settings)
    assert snapshot(main / ".git/refs") == after_stage
    receipt = approve("desktop-commit", preview("desktop-commit", commit))
    assert oracle("rev-parse", "HEAD").decode().strip() == receipt["commit"]
    assert oracle("rev-parse", "HEAD^").decode().strip() == target["head"] == receipt["parent"]
    assert oracle("diff-tree", "--no-commit-id", "--name-only", "-r", "-z", "HEAD") == b"sketch.txt\0"
    assert oracle("show", "HEAD:sketch.txt") == (tree / "sketch.txt").read_bytes()
    assert oracle("show", ":guide.md") == guide
    assert oracle("status", "--porcelain=v1", "-z", "-uall") == b"MM guide.md\0"
    receipt_target = {key: value for key, value in target.items() if key != "member_id"}
    recovered = checks.read("desktop-commit", dict(receipt_target, action="reconcile",
                                                   plan_id=receipt["plan_id"]))
    assert recovered == receipt
    assert index.read_bytes() == staged and primary.read_bytes() == original_primary
    assert config.read_bytes() == settings and snapshot(tree) == original_files
    assert oracle("rev-parse", "refs/heads/main").decode().strip() == target["head"]
    after_commit = snapshot(main / ".git/refs")
    assert after_commit.keys() == refs.keys()
    assert all(after_commit[path] == item for path, item in refs.items() if path not in (ref, ref.parent))
    calls = Counter((output / "commands").read_text().splitlines())
    assert calls["commit-tree"] == 1 and calls["update-ref"] == 2
    assert all(calls[key] for key in ("write-tree", "hash-object", "add", "status", "diff"))
    result = dict(commit=receipt["commit"], parent=receipt["parent"], recovery=True,
                  config_unchanged=True, working_files_unchanged=True, prior_cache=True,
                  cache_after_stage=b"UNTR" in staged, stale_denials=2, legacy_denials=5, commands=calls)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print("Verified unsupported Git refusal, review drift, exact stage and commit, and receipt recovery.")


if __name__ == "__main__":
    run(qa_output())
