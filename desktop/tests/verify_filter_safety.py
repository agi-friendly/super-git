"""Check filter isolation in the bundled offline readers and review helpers."""

import json
import os
import shlex
import shutil
import subprocess

from discovery_fixture import snapshot
from dogfood import qa_output
from fixture import commit, digest, git
from verify_commit import BIN, MESSAGE, PICKS, create, execute, init_repo
from verify_overview import COUNTS, counts


READER = "desktop-reader"
OVERVIEW = "desktop-overview"
STAGE = "desktop-stage"
COMMIT = "desktop-commit"
RULE = "*.md filter=lfs\n*.txt filter=lfs\n"


def executable(path, contents):
    path.write_text("#!/bin/sh\nset -eu\n" + contents)
    path.chmod(0o700)


def driver(program, name="lfs"):
    # The fixture has no dependency on a real LFS installation. Use an
    # absolute sentinel even if a developer's PATH includes git-lfs.
    command = shlex.quote(str(program))
    return (f'[filter "{name}"]\n'
            f'    clean = {json.dumps(command + " clean -- %f", ensure_ascii=False)}\n'
            f'    smudge = {json.dumps(command + " smudge -- %f", ensure_ascii=False)}\n'
            f'    process = {json.dumps(command + " filter-process", ensure_ascii=False)}\n'
            '    required = true\n')


def install_shim(output, tools):
    # Simulate a disposable system installation only for unisolated Git
    # calls. Do not undo a child process's explicit config isolation.
    real = shutil.which("git")
    assert real and os.path.isabs(real)
    executable(tools / "git", f"""\
qa={shlex.quote(str(output))}
if [ -z "${{GIT_CONFIG_NOSYSTEM:-}}" ] && [ -z "${{GIT_CONFIG_SYSTEM:-}}" ]; then
    export GIT_CONFIG_SYSTEM="$qa/repos/.home/system"
fi
if [ -f "$qa/inject" ]; then
    mode=$(cat "$qa/inject")
    for arg do
        case "$mode:$arg" in
            system-attributes:GIT_ATTR_SYSTEM)
                : > "$qa/hit"
                echo "$qa/repos/.home/system-attributes"
                exit 0
                ;;
            no-attr-support:GIT_ATTR_SYSTEM)
                : > "$qa/hit"
                exit 129
                ;;
            no-tree-check:--source=*)
                : > "$qa/hit"
                exit 129
                ;;
            wrong-path:check-attr)
                : > "$qa/hit"
                cat >/dev/null
                printf 'elsewhere\\000filter\\000unspecified\\000'
                exit 0
                ;;
            malformed-scope:--show-scope)
                : > "$qa/hit"
                printf 'global\\000filter.lfs.clean'
                exit 0
                ;;
            warn-config:config|warn-index:ls-files|warn-status:status)
                : > "$qa/hit"
                echo 'warning: synthetic incomplete read' >&2
                ;;
            truncate:status)
                : > "$qa/hit"
                printf '??\\000'
                exit 0
                ;;
            late-stage:add|late-read:status|late-patch:diff|late-global:status)
                case " $* " in *" --cached "*) continue;; esac
                if [ ! -f "$qa/hit" ]; then
                    if [ "$mode" = late-global ]; then
                        cat "$qa/late-global" > "$qa/repos/city/.gitattributes"
                    else
                        cat "$qa/late-driver" >> "$qa/repos/city/.git/config"
                        cat "$qa/late-rules" > "$qa/repos/city/.gitattributes"
                    fi
                    : > "$qa/hit"
                fi
                ;;
        esac
    done
fi
exec {shlex.quote(real)} "$@"
""")


def changes_as_porcelain(rows):
    data = bytearray()
    for row in rows:
        data.extend((row["index"] + row["worktree"] + " " + row["path"] + "\0").encode())
        if row["original"] is not None:
            data.extend((row["original"] + "\0").encode())
    return bytes(data)


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = output / "repos"
    main, linked, sibling, other = create(root)
    home = root / ".home"
    xdg = home / "git"
    xdg.mkdir()
    tools = output / "tools"
    tools.mkdir()
    install_shim(output, tools)
    sentinel = output / "filter-ran"
    program = tools / "git-lfs"
    executable(program, f": > {shlex.quote(str(sentinel))}\nexit 1\n")
    global_config = home / ".gitconfig"
    local = main / ".git/config"
    info = main / ".git/info/attributes"
    info.parent.mkdir(exist_ok=True)
    system = home / "system"
    system.touch()
    config = driver(program)
    (output / "late-global").write_text(RULE)
    (output / "late-driver").write_text(driver(program, "late"))
    (output / "late-rules").write_text(RULE.replace("=lfs", "=late"))
    env = {
        "PATH": str(tools) + os.pathsep + os.environ["PATH"],
        "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(output / "state"),
        "TMPDIR": str(output), "GIT_ALLOW_PROTOCOL": "", "GIT_TERMINAL_PROMPT": "0",
    }
    version = subprocess.check_output(["git", "--version"], cwd=home, env=env, text=True).strip()
    cases = {}
    calls = 0

    def request(binary, payload, race=None):
        nonlocal calls
        before = snapshot(root)
        try:
            result = subprocess.run([BIN / binary], input=json.dumps(payload).encode(), env=env,
                                    cwd=home, stdout=subprocess.PIPE, timeout=30)
            reply = json.loads(result.stdout)
            if reply["ok"]:
                assert result.returncode == 0
            else:
                assert reply["error"]["message"]
            calls += 1
            return reply
        finally:
            assert not sentinel.exists(), (binary, "executed a filter")
            after = snapshot(root)
            if race:
                global_only = race == "late-global"
                rules = output / ("late-global" if global_only else "late-rules")
                extra = b"" if global_only else (output / "late-driver").read_bytes()
                assert (main / ".gitattributes").read_bytes() == rules.read_bytes()
                assert local.read_bytes() == original + extra
                # Only the controlled writer's two files and their parent
                # directory timestamps may differ from the original snapshot.
                for path in (local, main / ".gitattributes", main, main / ".git"):
                    before.pop(path.relative_to(root), None)
                    after.pop(path.relative_to(root), None)
            assert after == before, (binary, "changed Git or working files")

    def inspect(label, tree, reason=None, review=False):
        page = request(READER, {"path": str(tree), "include_changes": True})["data"]
        summary = request(OVERVIEW, {"path": str(tree)})["data"]
        assert page["head"] == summary["head"] == page["commits"][0]["sha"], label
        if reason is None:
            # Isolated Git is the independent oracle on ordinary paths only.
            expected = git(tree, "status", "--porcelain=v1", "-z", "-uall", "--renames")
            assert page["changes_error"] is None, (label, page["changes_error"])
            assert changes_as_porcelain(page["changes"]) == expected, label
            assert summary["status_error"] is None, label
            assert {key: summary[key] for key in COUNTS} == counts(tree), label
            cases[label] = "verified"
        else:
            assert page["changes"] is None and page["changes_error"], label
            assert summary["status_error"] and all(summary[key] is None for key in COUNTS), label
            for message in (page["changes_error"], summary["status_error"]):
                assert str(output) not in message, label
                if reason:
                    assert reason in message.lower(), (label, message)
            cases[label] = "blocked"
        approvals = {}
        if review:
            target = {key: page[key] for key in ("path", "family", "git_dir", "instance", "member_id", "branch", "head")}
            for tool, data in ((STAGE, dict(target, selected=["local.txt"])),
                               (COMMIT, dict(target, selected=PICKS, message=MESSAGE))):
                reply = request(tool, {"action": "preview", "input": data})
                if reason is not None:
                    assert not reply["ok"] or reply["data"]["review"]["blockers"], (label, tool)
                    continue
                assert reply["ok"], (label, tool, reply.get("error"))
                plan = reply["data"]
                review_data = plan["review"]
                assert not review_data["blockers"], label
                if tool == STAGE:
                    assert "Local notes" in review_data["patch"] and review_data["paths"] == ["local.txt"]
                else:
                    assert "Staged entrance" in review_data["staged_diff"]
                    assert "Working entrance" not in review_data["staged_diff"]
                    assert "Working entrance" in review_data["unstaged_diff"]
                approvals[tool] = execute(data, plan["plan_id"])
        return approvals

    inspect("baseline", main, review=True)
    global_config.write_text('[filter "lfs"]\n    clean = cat\n')
    inspect("global clean only", main, review=True)
    global_config.write_text(config)
    plans = inspect("global LFS", main, review=True)
    inspect("global LFS linked", linked, review=True)
    # Real repositories often keep line-ending policies and patterns for
    # assets not present in this checkout. Ordinary text must remain usable.
    attributes = main / ".gitattributes"
    attributes.write_text("*.md text\n*.txt -text\n")
    inspect("text attributes", main, review=True)
    attributes.write_text("*.md text\n*.bin filter=lfs diff=lfs merge=lfs -text\n")
    inspect("unmatched LFS pattern", main, review=True)
    attributes.unlink()
    global_config.unlink()
    (xdg / "config").write_text(driver(program, "custom"))
    inspect("XDG custom", linked, review=True)
    (xdg / "config").unlink()
    system.write_text(config)
    scoped = subprocess.check_output(["git", "config", "--show-scope", "--name-only",
                                      "--get-regexp", r"^filter\.lfs\.clean$"], cwd=home, env=env)
    assert scoped.split() == [b"system", b"filter.lfs.clean"]
    inspect("system LFS", linked, review=True)
    info.write_text(RULE)
    inspect("system LFS in use", linked, "filter", review=True)
    info.unlink()
    system.write_text("")

    global_config.write_text(config)
    info.write_text(RULE)
    inspect("common info linked", linked, "filter", review=True)
    for tool, approval in plans.items():
        assert not request(tool, approval)["ok"], ("stale approval", tool)
        cases["stale " + tool] = "blocked"
    info.unlink()

    for name, path, rules in (
        ("working", main / ".gitattributes", RULE),
        ("untracked", linked / ".gitattributes", "local.txt filter=lfs\n"),
        ("staged", linked / ".gitattributes", "route* filter=lfs\n"),
        ("macro", main / ".gitattributes", "[attr]asset filter=lfs\n*.md asset\n"),
        ("XDG attributes", xdg / "attributes", RULE),
    ):
        path.write_text(rules)
        inspect(name, main if path.parent != linked else linked, "filter", review=True)
        path.unlink()

    global_config.write_text(config + "[attr]\n    tree = HEAD\n")
    attributes.write_text(RULE)
    inspect("forced attribute tree", main, "filter", review=True)
    attributes.unlink()
    global_config.write_text(config)

    # Both the final file and its parent can redirect a private rule lookup.
    # Use benign content so an unsafe traversal would incorrectly appear safe.
    harmless = home / "plain-rules"
    harmless.write_text("*.md text\n")
    info.symlink_to(harmless)
    inspect("linked info file", linked, "filter")
    info.unlink()
    saved = info.parent.with_name("original-info")
    info.parent.rename(saved)
    info.parent.symlink_to(saved, target_is_directory=True)
    inspect("linked info directory", main, "filter")
    info.parent.unlink()
    saved.rename(info.parent)

    global_config.write_text('[include]\n    path = defaults\n')
    (home / "defaults").write_text(config + '[core]\n    attributesFile = ~/rules\n')
    (home / "rules").write_text(RULE)
    inspect("included custom attributes", linked, "filter", review=True)
    global_config.unlink()
    attributes.write_text(RULE)
    inspect("missing driver", main, "filter", review=True)
    attributes.write_text("*.md filter=unspecified\n")
    inspect("ambiguous rule without driver", main, "filter", review=True)
    attributes.unlink()
    global_config.write_text('[filter "broken"\n')
    for tool, payload in ((READER, {"path": str(main), "include_changes": True}),
                          (OVERVIEW, {"path": str(main)})):
        assert not request(tool, payload)["ok"], ("invalid config", tool)
    cases["invalid config"] = "blocked"
    global_config.unlink()
    for name in ("unspecified", "unset"):
        global_config.write_text(driver(program, name))
        attributes.write_text(f"*.md filter={name}\n")
        inspect("ambiguous driver " + name, main, "filter", review=True)
        attributes.unlink()
    global_config.unlink()
    original = local.read_bytes()
    local.write_bytes(original + config.encode())
    inspect("local driver", main, "filter", review=True)
    (home / "included-driver").write_text(config)
    local.write_bytes(original + b'[include]\n    path = ~/included-driver\n')
    inspect("included local driver", linked, "filter", review=True)
    local.write_bytes(original)
    global_config.write_text(config)

    # Omitting the original ignore and line-ending rules in a private Git
    # directory would silently turn these two clean paths into changes.
    normalized = root / "line endings"
    init_repo(normalized)
    # Record the CRLF worktree size at add time. Older Git can report a
    # modification on size alone when autocrlf changes after the commit.
    git(normalized, "config", "core.autocrlf", "true")
    route = normalized / "route.md"
    route.write_bytes(b"Octavia\r\n")
    git(normalized, "add", "--", route.name)
    git(normalized, "commit", "-qm", "Normalize the staged route")
    assert git(normalized, "cat-file", "blob", ":route.md") == b"Octavia\n"
    os.utime(route, (1, 1))
    exclusions = normalized / ".git/info/exclude"
    exclusions.parent.mkdir(exist_ok=True)
    exclusions.write_text("/hidden.txt\n")
    (normalized / "hidden.txt").write_text("Private fixture\n")
    assert not git(normalized, "status", "--porcelain=v1", "-z", "-uall")
    inspect("normalization and private ignores", normalized)

    # Attribute detection must not rely on one working copy, the list of
    # dirty paths, or a driver's spelling. No fixture setup uses the driver.
    nested = sibling / "notes"
    nested.mkdir()
    (nested / "evening.md").write_text("Nested\n")
    (nested / ".gitattributes").write_text(RULE)
    git(sibling, "add", "--", "notes")
    (nested / "evening.md").write_text("Updated\n")
    inspect("nested", sibling, "filter")
    (nested / ".gitattributes").unlink()
    inspect("index fallback", sibling, "filter")
    (nested / ".gitattributes").write_text("*.md -filter\n")
    inspect("working masks index", sibling, "filter")
    commit(other, "map.md", "Map to rename", 1)
    git(other, "mv", "map.md", "moved.md")
    assert b"R  moved.md\0map.md\0" in git(other, "status", "--porcelain=v1", "-z", "--renames")
    inspect("rename", other)
    (other / ".gitattributes").write_text("moved.md filter=lfs\n")
    inspect("renamed target", other, "filter")

    # The old side of a move and its sole rule now exist only in HEAD.
    git(other, "add", "--", ".gitattributes")
    git(other, "commit", "-qm", "Track a rule in the parent")
    git(other, "rm", "-q", ".gitattributes")
    git(other, "mv", "moved.md", "renamed.txt")
    inspect("HEAD-only rename source", other, "filter")

    # The retained pointer is synthetic. Never call Git LFS to create or
    # materialize the asset, even if it happens to be installed on the host.
    assets = root / "assets"
    init_repo(assets)
    commit(assets, "guide.md", "Islands", 1)
    asset = assets / "island.bin"
    content = b"payload"
    pointer = f"version https://git-lfs.github.com/spec/v1\noid sha256:{digest(content)}\nsize {len(content)}\n"
    asset.write_text(pointer)
    git(assets, "add", "--", asset.name)
    assert git(assets, "cat-file", "blob", ":" + asset.name) == pointer.encode()
    asset.write_bytes(content)
    (assets / ".gitattributes").write_text("*.bin filter=lfs diff=lfs merge=lfs -text\n")
    inspect("indexed LFS pointer", assets, "filter")

    special = root / "special"
    init_repo(special)
    for i, title in enumerate(("Base", "Alternate", "Current")):
        commit(special, "route.md", title, i)
    inspect("clean", special)
    git(special, "read-tree", "-m", "HEAD~2", "HEAD", "HEAD~1")
    inspect("conflict", special)
    (special / ".gitattributes").write_text(RULE)
    inspect("filtered conflict", special, "filter")
    head = git(main, "rev-parse", "HEAD").decode().strip()
    git(special, "update-index", "--add", "--cacheinfo", f"160000,{head},checkout")
    (special / ".gitattributes").unlink()
    inspect("gitlink", special, "submodule")

    hit = output / "hit"
    inject = output / "inject"
    (home / "system-attributes").write_text(RULE)
    for fault in ("system-attributes", "no-attr-support", "no-tree-check", "wrong-path",
                  "malformed-scope", "warn-config", "warn-index", "warn-status", "truncate"):
        inject.write_text(fault)
        inspect(fault, main, "")
        assert hit.exists(), fault
        hit.unlink()
    inject.unlink()
    for fault, tool in (("late-global", READER), ("late-read", READER),
                        ("late-stage", STAGE), ("late-patch", COMMIT)):
        inject.write_text(fault)
        if tool == READER:
            reply = request(tool, {"path": str(main), "include_changes": True}, race=fault)
            assert reply["data"]["changes"] is None and reply["data"]["changes_error"], fault
        else:
            reply = request(tool, {"action": "preview", "input": plans[tool]["input"]}, race=fault)
            assert not reply["ok"] or reply["data"]["review"]["blockers"], fault
        assert hit.exists(), fault
        hit.unlink()
        inject.unlink()
        local.write_bytes(original)
        attributes.unlink()
        cases[fault] = "blocked"

    result = dict(git=version, cases=cases, calls=calls, filter_executed=False, preserved=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {len(cases)} cases in {calls} helper calls with {version}. "
          "No filter ran. All helper calls preserved Git state.")


if __name__ == "__main__":
    run(qa_output())
