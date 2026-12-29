"""Exercise Manager's built-in monitor preferences without starting a monitor."""

from collections import Counter
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

import monitor_index
from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import git
from verify_commit import BIN, MESSAGE
from verify_discovery_parity import family
from verify_filter_safety import changes_as_porcelain, executable
from verify_overview import COUNTS, PIN


CATALOG = BIN / "desktop-catalog"
MONITOR = "[core]\n fsmonitor = true\n"
CACHE = "[core]\n untrackedCache = true\n"
BOTH = MONITOR + CACHE + "[extensions]\n worktreeConfig = true\n"


def install_guard(tools, output, *, allow_writes=False):
    # Never fix an unsafe invocation in the wrapper. Fail before Git runs
    # so a missing product guard cannot enable a developer's monitor.
    real = shutil.which("git")
    assert real and os.path.isabs(real)
    executable(tools / "git", f"""\
qa={shlex.quote(str(output))}
real={shlex.quote(real)}
allow_writes={int(allow_writes)}
python={shlex.quote(sys.executable)}
index_check={shlex.quote(str(Path(monitor_index.__file__).resolve()))}
""" + r"""
fail() {
    echo "$1" >> "$qa/unsafe"
    exit 101
}
check() {
    checkout=
    explicit_layout=0
    monitor=missing
    cache=missing
    lazy=${GIT_NO_LAZY_FETCH:-0}
    while [ "$#" -gt 0 ]; do
        case "$1" in
            -c)
                case "$2" in
                    core.fsmonitor=*) monitor=${2#*=} ;;
                    core.untrackedCache=*|core.untrackedcache=*) cache=${2#*=} ;;
                esac
                shift ;;
            -C) checkout=$2; shift ;;
            --git-dir|--work-tree) explicit_layout=1; shift ;;
            --git-dir=*|--work-tree=*) explicit_layout=1 ;;
            --no-lazy-fetch) lazy=1 ;;
            --no-replace-objects|--no-pager|--literal-pathspecs) ;;
            --version|version) return ;;
            *) break ;;
        esac
        shift
    done
    [ "$monitor" = false ] || fail monitor
    [ "$cache" = false ] || fail cache
    [ "$lazy" = 1 ] || fail lazy
    [ "${GIT_OPTIONAL_LOCKS:-}" = 0 ] || fail locks
    case "$1" in
        status|add)
            case "${GIT_DIR:-}" in "$qa/tmp/"*) ;; *) fail private-git ;; esac
            if [ "$1" = status ]; then
                # A command-line layout could supersede the verified environment.
                [ "$explicit_layout" = 0 ] || fail private-git
                "$python" -IB "$index_check" "$qa" "$checkout" || fail index
            else
                # Stage previews use a separate writable shadow and object store.
                case "${GIT_INDEX_FILE:-}" in "$qa/tmp/"*/index) ;; *) fail index ;; esac
                case "${GIT_OBJECT_DIRECTORY:-}" in "$qa/tmp/"*) ;; *) fail objects ;; esac
            fi ;;
        update-ref|commit-tree) [ "$allow_writes" = 1 ] || fail operation ;;
        fetch|push|fsmonitor--daemon) fail operation ;;
    esac
    # Keep only fixed operation types, never arguments or environment.
    case "$1" in
        status|diff|add|check-attr|ls-files|rev-parse|worktree|config) echo "$1" ;;
        update-ref|commit-tree|write-tree|hash-object) echo "$1" ;;
        *) echo other ;;
    esac >> "$qa/commands"
}
check "$@"
exec "$real" "$@"
""")


class Checks:
    def __init__(self, output, *, allow_writes=False):
        self.root = output / "repos"
        self.home, tools = output / "home", output / "tools"
        for path in (self.root, self.home, tools, output / "tmp"):
            path.mkdir()
        self.sentinel = output / "monitor-ran"
        self.command = tools / "synthetic-monitor"
        executable(self.command, f": > {shlex.quote(str(self.sentinel))}\nexit 1\n")
        install_guard(tools, output, allow_writes=allow_writes)
        self.env = {
            "PATH": str(tools) + os.pathsep + os.environ["PATH"],
            "HOME": str(self.home), "XDG_CONFIG_HOME": str(self.home),
            "TMPDIR": str(output / "tmp"), "SUPER_GIT_HOME": str(output / "cli"),
            "SUPER_GIT_DESKTOP_HOME": str(output / "state"),
            "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "", "GIT_TERMINAL_PROMPT": "0",
        }
        self.previous = None
        if "SUPER_GIT_MONITOR_BASE" in os.environ:
            base = Path(os.environ["SUPER_GIT_MONITOR_BASE"])
            if (not base.is_absolute() or not base.is_file() or base.is_symlink()
                    or not os.access(base, os.X_OK) or base.samefile(CATALOG)):
                raise SystemExit("Expected a separate, trusted baseline desktop-catalog executable.")
            self.previous = base
        self.calls = Counter()
        self.baseline_refusals = 0
        self.denied = 0

    def read(self, helper, request, *, refused=False, blocked=False, status=False):
        binary = BIN / helper
        output = self.root.parent
        before = snapshot(self.root)
        indexes = monitor_index.live_stamps(output)
        env = self.env
        if status:
            # Attribute the proof to this specific request. A status seen in
            # an earlier helper cannot vouch for this checkout or preview.
            commands = output / "commands"
            start = commands.stat().st_size if commands.exists() else 0
            env = dict(env, QA_STATUS_TARGET=request.get("input", request)["path"])
        try:
            result = subprocess.run([binary], env=env, cwd=self.home, input=json.dumps(request).encode(),
                                    capture_output=True, check=True, timeout=30)
        finally:
            unsafe = output / "unsafe"
            assert not unsafe.exists(), ("Missing protection", unsafe.read_text())
            assert not self.sentinel.exists(), "External monitor ran"
            assert snapshot(self.root) == before, ("Git or working files changed", binary.name)
            assert monitor_index.live_stamps(output) == indexes, "Source index identity changed"
        if status:
            with commands.open("rb") as stream:
                stream.seek(start)
                assert b"status" in stream.read().splitlines(), ("Missing status check", binary.name)
        assert not result.stderr
        self.calls[binary.name] += 1
        reply = json.loads(result.stdout)
        if refused or blocked:
            if blocked and reply["ok"]:
                reason = " ".join(reply["data"]["review"]["blockers"])
            else:
                assert not reply["ok"] and not reply.get("data"), binary.name
                reason = reply["error"]["message"]
            assert reason and str(self.root.parent) not in reason and self.command.name not in reason
            self.denied += 1
            return reason
        assert reply["ok"], (binary.name, reply.get("error"))
        return reply["data"]


def check_index_guard(output, tree, admin):
    # Exercise only the guard on scratch bytes. No Git process should ever
    # receive the deliberately mismatched copies or the live index path.
    live = admin / "index"
    original = live.read_bytes()
    modified = live.stat().st_mtime_ns
    with tempfile.TemporaryDirectory(dir=output / "tmp") as private:
        copy = Path(private) / "index"
        env = dict(GIT_DIR=private, GIT_WORK_TREE=str(tree), GIT_INDEX_FILE=str(copy))

        def reject(**overrides):
            try:
                monitor_index.check(output, str(tree), dict(env, **overrides))
            except AssertionError:
                return
            raise AssertionError("Invalid status index passed the guard")

        copy.write_bytes(original)
        os.utime(copy, ns=(modified, modified))
        monitor_index.check(output, str(tree), env)
        reject(GIT_INDEX_FILE=str(live))
        reject(QA_STATUS_TARGET=str(tree.parent))
        os.utime(copy, ns=(modified, modified - 1_000_000_000))
        reject()
        copy.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
        os.utime(copy, ns=(modified, modified))
        reject()


def check_identity(checks, root, tree, entries):
    direct = dict(path=str(tree))
    scoped = dict(direct, discovery_root=str(root))
    single = [row for row in entries if row["path"] == str(tree)]
    assert len(single) == 1 and single[0]["available"]
    assert checks.read(CATALOG, direct) == dict(selected=str(tree), entries=entries)
    assert checks.read(CATALOG, scoped) == dict(selected=str(tree), entries=single)
    assessment = checks.read(CATALOG, dict(scoped, assess=True))
    assert assessment["entries"] == single and not assessment["needs_review"]
    assert checks.read(CATALOG, dict(scoped, review_proof=assessment["proof"])) == assessment
    return assessment["proof"]


def compare_status(checks, tree, expected):
    page = checks.read("desktop-reader", dict(path=str(tree), include_changes=True), status=True)
    overview = checks.read("desktop-overview", dict(path=str(tree)), status=True)
    assert page["changes_error"] is None and overview["status_error"] is None
    assert changes_as_porcelain(page["changes"]) == expected
    assert page["head"] == overview["head"] == page["commits"][0]["sha"]
    assert all(page[key] == overview[key] for key in ("path", "git_dir", "family", "instance", "branch"))
    assert tuple(overview[key] for key in COUNTS) == (1, 1, 1, 0)
    return {key: page[key] for key in ("path", "git_dir", "family", "instance", "member_id", "branch", "head")}


def previews(checks, target, *, blocked=False):
    for tool, params in (
        ("desktop-stage", dict(selected=["sketch.txt"])),
        ("desktop-commit", dict(selected=["guide.md"], message=MESSAGE)),
    ):
        data = dict(target, **params)
        plan = checks.read(tool, dict(action="preview", input=data), blocked=blocked, status=not blocked)
        if blocked:
            assert "monitor" in plan.lower() or "untracked cache" in plan.lower()
            continue
        review = plan["review"]
        assert not review["blockers"], (tool, review["blockers"])
        if tool == "desktop-stage":
            assert review["paths"] == ["sketch.txt"] and "Untracked" in review["patch"]
            assert review["remaining_staged"] == ["guide.md"]
        else:
            assert review["staged_paths"] == ["guide.md"]
            assert "Staged revision" in review["staged_diff"] and "Working revision" not in review["staged_diff"]
            assert "Working revision" in review["unstaged_diff"]
        declined = dict(action="execute", input=data, plan_id=plan["plan_id"], confirmed=False)
        checks.read(tool, declined, refused=True)


def exercise(checks, style):
    root = checks.root / style
    main, linked = family(root, style == "relative")
    trees = (main, linked)
    git(main, "config", "user.name", "Harbor Demo")
    git(main, "config", "user.email", "demo@example.invalid")
    (main / "guide.md").write_text("Staged revision\n")
    git(main, "add", "--", "guide.md")
    (main / "guide.md").write_text("Working revision\n")
    (main / "sketch.txt").write_text("Untracked\n")
    expected = {}
    admins = {}
    for tree in trees:
        # Give the index a real untracked-cache extension before installing
        # any monitor option. Optional writes must not strip it during a read.
        git(tree, "-c", "core.fsmonitor=false", "update-index", "--untracked-cache")
        admin = Path(git(tree, "rev-parse", "--absolute-git-dir").decode().strip())
        admins[tree] = admin
        assert b"UNTR" in (admin / "index").read_bytes()
        expected[tree] = git(tree, "-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false",
                             "status", "--porcelain=v1", "-z", "-uall", "--renames")
        assert expected[tree] == b"MM guide.md\0?? sketch.txt\0"
    monitor_index.record_sources(checks.root.parent, admins)
    check_index_guard(checks.root.parent, linked, admins[linked])
    entries = checks.read(CATALOG, dict(path=str(main)))["entries"]
    assert len(entries) == 2 and entries[0]["main"] and not entries[1]["main"]
    config = main / ".git/config"
    pristine = config.read_bytes()
    previous = None
    # The rest of this fixture uses plain file writes for the deliberate
    # changes. All repository-aware Git calls now belong to the guarded app.
    for preference in (MONITOR, CACHE, "[core]\n fsmonitor = FALSE\n untrackedCache = False\n", BOTH):
        config.write_bytes(pristine + preference.encode())
        for tree in trees:
            proof = check_identity(checks, root, tree, entries)
            if checks.previous and preference in (MONITOR, CACHE, BOTH):
                for request in (dict(path=str(tree)), dict(path=str(tree), discovery_root=str(root))):
                    checks.read(checks.previous, request, refused=True)
                    checks.baseline_refusals += 1
            if tree == linked:
                if previous:
                    request = dict(path=str(tree), discovery_root=str(root), review_proof=previous)
                    checks.read(CATALOG, request, refused=True)
                previous = proof
            if preference == BOTH:
                target = compare_status(checks, tree, expected[tree])
                previews(checks, target)

    # Moving an untracked file must invalidate any cached name.
    (linked / "sketch.txt").rename(linked / "trail.txt")
    compare_status(checks, linked, expected[linked].replace(b"sketch.txt", b"trail.txt"))
    scoped = dict(path=str(linked), discovery_root=str(root))
    for bad in (
        f"fsmonitor = {checks.command}", f"fsmonitor = !{checks.command}",
        "fsmonitor = 1", "fsmonitor = yes", "fsmonitor = true # comment",
        "fsmonitor = true\n fsmonitor = false",
        f"fsmonitor = {checks.command}\n fsmonitor = false",
        "untrackedCache = 1", "untrackedCache = yes", "untrackedCache = keep",
        "untrackedCache = true\n untrackedCache = true",
        "fsmonitor = true\n hooksPath = unsafe",
    ):
        config.write_bytes(pristine + f"[core]\n {bad}\n".encode())
        checks.read(CATALOG, dict(path=str(main)), refused=True)
        checks.read(CATALOG, scoped, refused=True)
        checks.read(CATALOG, dict(scoped, assess=True), refused=True)
        checks.read(CATALOG, dict(scoped, review_proof=previous), refused=True)
    # A checkout may already be pinned when someone adds a monitor path.
    # Reading it must still suppress the command, and a prior registration
    # must not turn these newly unsafe settings into a reviewable write.
    for option in (f"fsmonitor = {checks.command}", "fsmonitor = true\n fsmonitor = false",
                   "untrackedCache = yes"):
        config.write_bytes(pristine + f"[core]\n {option}\n".encode())
        target = compare_status(checks, main, expected[main])
        previews(checks, target, blocked=True)
    config.write_bytes(pristine + BOTH.encode())
    override = Path(entries[1]["git_dir"]) / "config.worktree"
    for key in ("fsmonitor", "untrackedCache"):
        override.write_text(f"[core]\n {key} = true\n")
        checks.read(CATALOG, dict(path=str(linked)), refused=True)
        checks.read(CATALOG, scoped, refused=True)


def fetch_boundary(checks):
    # Use an ordinary bare source and a configured local tracking ref to
    # isolate the settings refusal from unrelated upstream or layout errors.
    tree, bare = checks.root / "port", checks.root / "port.git"
    checkout(tree)
    bare.mkdir()
    git(bare, "init", "-q", "--bare", "-b", "main", "--object-format=sha1")
    git(tree, "remote", "add", "origin", str(bare))
    git(tree, "config", "branch.main.remote", "origin")
    git(tree, "config", "branch.main.merge", "refs/heads/main")
    git(tree, "update-ref", "refs/remotes/origin/main", "HEAD")
    monitor_index.record_sources(checks.root.parent, {tree: tree / ".git"})
    page = checks.read("desktop-overview", dict(path=str(tree)), status=True)
    request = dict(action="preview", targets=[{key: page[key] for key in PIN}])
    assert checks.read("desktop-fetch", request)["state"] == "ready"
    config = tree / ".git/config"
    original = config.read_bytes()
    for setting in (MONITOR, CACHE):
        config.write_bytes(original + setting.encode())
        reason = checks.read("desktop-fetch", request, refused=True)
        assert "settings" in reason.lower()


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    checks = Checks(output)
    # Older Git versions may interpret a boolean as a monitor program.
    # Restrict fixture setup to Git with offline reads before enabling options.
    version = git(checks.home, "--no-lazy-fetch", "--version").decode().strip()
    for style in ("absolute", "relative"):
        exercise(checks, style)
    fetch_boundary(checks)
    commands = Counter((output / "commands").read_text().splitlines())
    assert all(commands[verb] for verb in ("add", "diff", "status", "ls-files", "worktree", "write-tree"))
    assert not commands["update-ref"] and not commands["commit-tree"]
    result = dict(git=version, calls=checks.calls,
                  refused=checks.denied, prior_refusals=checks.baseline_refusals, commands=commands,
                  external_monitor=False, unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {sum(checks.calls.values())} requests and {sum(commands.values())} guarded Git "
          "commands. No external monitor ran or Git state changed.")


if __name__ == "__main__":
    run(qa_output())
