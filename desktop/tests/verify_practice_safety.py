"""Check fresh Practice identities and refusal paths through the packaged app."""

import json
import os
import shutil
import subprocess

from dogfood import CHECKOUT, qa_output
from fixture import git
from legacy_launcher import APP, OWNER
from verify_locate import snapshot


COMMAND = CHECKOUT / "desktop/practice.command"
TABS = ("Map 1k", "Harbor 10k", "Routes 100k")


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    home, data = output / "home", output / "sample data"
    home.mkdir()
    old = data / "practice"
    (old / "state").mkdir(parents=True)
    (old / "state/session.json").write_text('{"draft":"Keep the previous practice session"}')
    previous = snapshot(old)
    profile = data / "demos/practice-history-v1"
    repos, session = profile / "repos", profile / "state/session.json"
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_DOGFOOD_ROOT": str(data), "SUPER_GIT_DESKTOP_HOME": str(home / "workspace"),
        "SUPER_GIT_HOME": str(home / "cli"), "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1",
        "GIT_TERMINAL_PROMPT": "0",
    }

    def launch(refusal=None):
        before = snapshot(profile) if refusal else None
        result = subprocess.run([COMMAND, "--check"], cwd=home, env=env, capture_output=True,
                                text=True, timeout=180)
        assert snapshot(old) == previous and not (home / "workspace").exists()
        if refusal:
            assert result.returncode > 0 and result.stderr and "Traceback" not in result.stderr, refusal
            assert snapshot(profile) == before, refusal
        else:
            result.check_returncode()
        return result.stdout

    def helper(name, request):
        response = subprocess.check_output([APP.parent / name], cwd=home, env=env, timeout=20,
                                           input=json.dumps(request), text=True)
        reply = json.loads(response)
        assert reply["ok"], (name, reply.get("error"))
        return reply["data"]

    first = launch()
    before = [snapshot(repos / name) for name in TABS]
    state = json.loads(session.read_text())
    assert state["space"] == [str(repos / name) for name in TABS]
    entries = state["manager"]["entries"]
    assert len(entries) == 3
    locations = {entry["location"]["path"]: entry["location"] for entry in entries if entry["available"]}
    for name in TABS:
        tree = repos / name
        path = str(tree)
        catalog = helper("desktop-catalog", {"path": path})
        assert catalog["selected"] == path and len(catalog["entries"]) == 1
        row = catalog["entries"][0]
        assert row["main"] and row["available"]
        page = helper("desktop-reader", {"path": path, "metadata_only": True})
        for field, stored in (("path", "path"), ("git_dir", "gitDir"), ("family", "family"),
                              ("instance", "instance"), ("member_id", "memberId"), ("branch", "branch")):
            assert row[field] and row[field] == page[field] == locations[path][stored], (name, field)
        keys = git(tree, "config", "--local", "--name-only", "--list").decode().lower().splitlines()
        assert not {"gc.auto", "maintenance.auto", "core.hookspath"}.intersection(keys), name

    head = git(repos / TABS[0], "rev-parse", "HEAD").decode().strip()
    assert head in first and head in launch()
    # A copied legacy visit cannot inherit trust from a current Manager row.
    # Use its own state directory so this check cannot alter the fresh profile.
    copy = output / "legacy-state"
    copy.mkdir()
    visit = state["visits"][0]["location"]
    assert visit["path"] == state["manager"]["viewing"] == state["space"][0]
    del visit["instance"]
    visit.pop("memberId", None)
    (copy / "session.json").write_text(json.dumps(state))
    settings = dict(env, SUPER_GIT_DEMO_ROOT=str(repos), SUPER_GIT_DESKTOP_HOME=str(copy))
    rejected = subprocess.check_output([APP, "--check"], cwd=home, env=settings, text=True, timeout=30)
    assert "Older saved checkout without a local identity" in rejected and head not in rejected

    # A rejected, never-visited shortcut has no Git directory at all.
    # It must not fall back to a fresh registration of the folder at this path.
    saved = json.loads(session.read_text())
    row = saved["manager"]["entries"][1]
    row["available"] = False
    row["location"] = dict(path=row["location"]["path"], gitDir="", family="",
                           name=TABS[1], branch="Unknown")
    saved["manager"]["viewing"] = row["location"]["path"]
    shortcut = output / "shortcut-state"
    shortcut.mkdir()
    (shortcut / "session.json").write_text(json.dumps(saved))
    settings["SUPER_GIT_DESKTOP_HOME"] = str(shortcut)
    refused = subprocess.check_output([APP, "--check"], cwd=home, env=settings, text=True, timeout=30)
    assert "Unverified checkout" in refused and "Older saved checkout" not in refused
    stored = json.loads((shortcut / "session.json").read_text())
    assert stored["manager"]["entries"][1] == row and stored["target"] == saved["target"]
    assert stored["visits"] == saved["visits"]

    # Prove that the launcher rejects an incomplete profile rather than
    # rebuilding it or following a link to the original, still-valid data.
    for item in (profile / OWNER, session, repos / TABS[1]):
        held = output / item.name
        item.rename(held)
        launch("missing " + item.name)
        item.symlink_to(held, target_is_directory=held.is_dir())
        launch("linked " + item.name)
        item.unlink()
        held.rename(item)

    # An otherwise intact checkout with a different admin directory must
    # not be adopted under the same path, even with identical Git contents.
    admin = repos / TABS[2] / ".git"
    original = output / "original-admin"
    admin.rename(original)
    shutil.copytree(original, admin)
    launch("replaced Git directory")
    admin.rename(output / "replacement-admin")
    original.rename(admin)
    assert head in launch()
    assert [snapshot(repos / name) for name in TABS] == before
    print("Practice verified: 3 catalog and reader identities, 7 launcher refusals, legacy visit and unverified shortcut refused.")


if __name__ == "__main__":
    run(qa_output())
