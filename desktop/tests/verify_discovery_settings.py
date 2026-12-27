"""Compare direct and bounded catalog reads on the same disposable Git metadata."""

import json
import os
from pathlib import Path

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import git
from verify_commit import BIN, invoke


CURRENT = BIN / "desktop-catalog"
# Reset the common config between cases so one unsupported preference cannot
# mask the effect of another. The final case also creates both config.worktree files.
PREFERENCES = (
    ("editor base", "branch.work/topic.vscode-merge-base", "origin/main"),
    ("branch description", "branch.main.description", "Review the evening route"),
    ("pull preference", "pull.rebase", "true"),
    ("fetch preference", "fetch.prune", "true"),
    ("remote preference", "remote.origin.prune", "true"),
    ("monitor disabled", "core.fsmonitor", "false"),
    ("worktree extension", "extensions.worktreeConfig", "true"),
    ("worktree identities", "extensions.worktreeConfig", "true"),
)


def previous_catalog():
    source = os.environ.get("SUPER_GIT_LOG_PROBE")
    if source is None:
        return None
    probe = Path(source)
    helper = probe.parent / "desktop-catalog"
    # Only invoke the neighboring catalog helper, never the older UI or its session.
    if (not probe.is_absolute() or not probe.is_file() or probe.is_symlink()
            or not helper.is_file() or helper.is_symlink() or not os.access(helper, os.X_OK)
            or helper.samefile(CURRENT)):
        raise SystemExit("Supply an absolute path to a separate, trusted trial 18 Probe with its catalog helper.")
    return helper


def run(output):
    previous = previous_catalog()
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = output / "repos"
    home = root / ".home"
    home.mkdir(parents=True)
    checks = []
    reads = 0

    def read(binary, folder, scope=None):
        nonlocal reads
        request = {"path": str(folder)}
        if scope is not None:
            request["discovery_root"] = str(scope)
        before = snapshot(root)
        try:
            response = invoke(home, binary, request)
        finally:
            assert snapshot(root) == before, ("Catalog changed the fixture", folder.name)
        reads += 1
        return response

    def refuse(binary, folder, scope, reason):
        reply = read(binary, folder, scope)
        assert not reply["ok"] and not reply.get("data")
        assert reason in reply["error"]["message"], (folder.name, reason)
        assert str(root) not in reply["error"]["message"]

    for style in ("absolute", "relative"):
        scope = root / style
        main, linked = scope / "North Coast", scope / "야간 검토"
        checkout(main)
        option = "--relative-paths" if style == "relative" else "--no-relative-paths"
        git(main, "worktree", "add", option, "-q", "-b", "work/topic", str(linked))
        marker = linked / ".git"
        pointer = marker.read_text().rstrip("\r\n")
        assert pointer.startswith("gitdir: ")
        assert Path(pointer[8:]).is_absolute() == (style == "absolute")
        admin = Path(git(linked, "rev-parse", "--absolute-git-dir").decode().strip())
        assert admin.parent == main / ".git/worktrees"
        for folder in (main, linked):
            (folder / "draft.txt").write_bytes(b"staged version\n")
            git(folder, "add", "--", "draft.txt")
            (folder / "draft.txt").write_bytes(b"later edit\n")

        config = main / ".git/config"
        pristine = config.read_bytes()
        baseline = read(CURRENT, main)["data"]["entries"]
        assert [entry["path"] for entry in baseline] == [str(main), str(linked)]
        assert [entry["main"] for entry in baseline] == [True, False]
        assert [entry["branch"] for entry in baseline] == ["main", "work/topic"]
        assert baseline[0]["instance"] == baseline[1]["instance"]
        assert baseline[0]["family"] == baseline[1]["family"]
        assert baseline[1]["git_dir"] == str(admin)
        assert all(entry["available"] for entry in baseline)
        # Verify the original Git layout is readable in each build before
        # attributing any later refusal to a particular configuration.
        for folder, entry in zip((main, linked), baseline):
            clean = {"selected": str(folder), "entries": [entry]}
            assert read(CURRENT, folder, scope)["data"] == clean
            if previous:
                assert read(previous, folder, scope)["data"] == clean

        for label, key, value in PREFERENCES:
            config.write_bytes(pristine)
            git(main, "config", key, value)
            if label == "worktree identities":
                git(main, "config", "--worktree", "user.email", "route@example.invalid")
                git(linked, "config", "--worktree", "user.name", "Route Reviewer")
                assert (main / ".git/config.worktree").is_file()
                assert (admin / "config.worktree").is_file()
            for folder, entry in zip((main, linked), baseline):
                direct = {"selected": str(folder), "entries": baseline}
                scoped = {"selected": str(folder), "entries": [entry]}
                assert read(CURRENT, folder)["data"] == direct, (style, label)
                assert read(CURRENT, folder, scope)["data"] == scoped, (style, label)
                if previous:
                    assert read(previous, folder)["data"] == direct, (style, label)
                    reason = "invalid Git metadata" if label == "worktree identities" else "settings"
                    refuse(previous, folder, scope, reason)
                checks.append(dict(layout=style, setting=label, main=entry["main"],
                                   direct=True, discovery=True, prior_refusal=previous is not None))

        # Inject only inert strings in these new files. Never pass suspicious
        # settings to the direct reader or to another Git setup command.
        local = admin / "config.worktree"
        identity = local.read_bytes()
        for setting in ('[include]\n path = other', '[credential]\n helper = unavailable',
                        '[core]\n worktree = ../alternate', '[user]\n signingkey = ignored'):
            local.write_text(setting + "\n")
            refuse(CURRENT, linked, scope, "settings")
        local.unlink()
        local.symlink_to(main / ".git/config.worktree")
        refuse(CURRENT, linked, scope, "Symbolic")
        local.unlink()
        local.write_bytes(identity)
        refuse(CURRENT, linked, linked, "outside the discovery root")

        # Keep the original Git-generated pointers intact for all config checks.
        local.unlink()
        (main / ".git/config.worktree").unlink()
        for setting in ('[includeIf "gitdir:*"]\n path = other', '[credential]\n helper = unavailable',
                        '[core]\n hooksPath = unavailable', '[core]\n fsmonitor = unavailable',
                        '[fetch]\n prune = unexpected', '[pull]\n rebase = !unexpected',
                        '[branch "main"]\n vscode-merge-base = !unexpected'):
            config.write_bytes(pristine + b"\n" + setting.encode() + b"\n")
            for folder in (main, linked):
                refuse(CURRENT, folder, scope, "settings")
        config.write_bytes(pristine)
        reverse = admin / "gitdir"
        original = reverse.read_bytes()
        reverse.write_text(str(main / ".git") + "\n")
        refuse(CURRENT, linked, scope, "return path")
        reverse.write_bytes(original)

    report = dict(settings=len(PREFERENCES), verified=len(checks), reads=reads, unchanged=True,
                  prior_catalog=previous is not None, cases=checks)
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified {len(checks)} settings and checkout combinations, {reads} unchanged catalog reads.")


if __name__ == "__main__":
    run(qa_output())
