"""Exercise the Open Folder completion and explicit search choice offscreen."""

import json
import os
import shlex
import shutil
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import CHECKOUT, qa_output
from fixture import git
from verify import APP, PROBE, read
from verify_filter_safety import executable
from verify_work_log import MAIN, MESSAGE, REMOTE, TABS, create


def check_boundary(output, root):
    # Verify the bundled reader itself stops at the first path query.
    # A UI-level refusal alone would not detect reading an outer log.
    tools = output / "tools"
    tools.mkdir()
    calls = output / "reader-check"
    git_path = shutil.which("git")
    assert git_path and os.path.isabs(git_path)
    executable(tools / "git", f"""\
case " $* " in
    *" --show-toplevel "*) kind=resolve ;;
    *) kind=unexpected ;;
esac
echo "$kind" >> {shlex.quote(str(calls))}
exec {shlex.quote(git_path)} "$@"
""")
    home = str(root / ".home")
    env = dict(PATH=str(tools) + os.pathsep + os.environ["PATH"], HOME=home, XDG_CONFIG_HOME=home,
               GIT_CONFIG_NOSYSTEM="1", TMPDIR=str(output))
    inner = root / MAIN / "nested"
    request = dict(path=str(inner / "docs"), expected_checkout=str(inner), include_changes=True)
    payload = subprocess.check_output([APP.parent / "desktop-reader"], input=json.dumps(request),
                                      cwd=home, env=env, text=True, timeout=15)
    assert json.loads(payload)["ok"] is False
    assert calls.read_text().splitlines() == ["resolve"]


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    parent = root / "Harbor projects"
    child = parent / "별빛 부두"
    checkout(child)
    (child / "docs").mkdir()
    (root / "broken").mkdir()
    (root / "broken/.git").write_text("gitdir: missing-test-marker\n")
    (root / "hidden-admin/docs").mkdir(parents=True)
    # Git may skip a malformed nested marker and find the healthy
    # ancestor. Never replace the user's selection with that ancestor.
    (root / MAIN / "nested/.git").mkdir(parents=True)
    (root / MAIN / "nested/docs").mkdir()
    (root / "hidden-admin/.git").symlink_to(child / ".git", target_is_directory=True)
    (root / "bare").mkdir()
    git(root / "bare", "init", "-q", "--bare", "-b", "main")
    before = snapshot(root)
    check_boundary(output, root)
    home = str(root / ".home")

    def launch(actions, binary=PROBE, initial=False):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_DESKTOP_HOME": str(state), "SUPER_GIT_HOME": str(output / "cli"),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens), "SELECTION_PROBE": "1",
            "STARTED": str(time.time()), "ACTIONS": actions,
        }
        command = [binary, "--check", "--workspace"]
        if initial:
            command += ["--tabs", *(root / name for name in TABS)]
        reply = subprocess.check_output(command, env=env, cwd=home, timeout=90, text=True)
        assert snapshot(root) == before, "Open Folder changed a working tree or Git metadata"
        return reply

    def screen(name):
        return read(screens / (name + ".json"))

    def preserved(before_screen, *names):
        prior = screen(before_screen)
        assert prior["mgrTarget"] == str(root / MAIN) and prior["message"] == MESSAGE
        assert prior["files"] == ["draft.txt"] and prior["query"] == "Atlas Demo"
        assert prior["refScope"] == REMOTE and prior["selectedRows"] == [77, 81]
        assert prior["folderScroll"] > 0
        for name in names:
            page = screen(name)
            for key in ("mgrTabs", "mgrTab", "mgrTarget", "mgrGroups", "mgrRegistered", "mgrRoots",
                        "refScope", "viewing", "target", "actualHead", "actualBranch", "message", "files",
                        "working", "changes", "query", "selectedRows", "folderScroll", "rowPaths", "rows"):
                assert page[key] == prior[key], (name, key)
            assert "scanRoots" not in page
            assert "missing-test-marker" not in json.dumps(page)
        return prior

    launch(f"start|type {MESSAGE}|typed|pick 0|draft|ref-quick|remote|cue-pick 5|anchor", initial=True)
    saved = read(state / "session.json")
    assert saved["target"]["path"] == str(root / MAIN)
    prepare = "resume|find Atlas Demo|filtered|multi 77,81|reading"
    launch(prepare + "|folder-pick Harbor projects|offer|folder-details|plain|folder-cancel|back|"
           "folder-pick broken|bad|folder-details|diagnostic|folder-cancel|again|"
           "folder-pick bare|bare|folder-cancel|resume-bare|"
           "folder-pick hidden-admin|blocked|folder-cancel|resume-blocked|"
           "folder-pick hidden-admin/docs|symlink-parent|folder-cancel|resume-link|"
           "folder-pick atlas/nested/docs|invalid-parent|folder-cancel|resume-nested|"
           "folder-pick absent|missing|folder-cancel|resume-missing")
    preserved("reading", "offer", "plain", "back", "bad", "diagnostic", "again", "bare", "resume-bare",
              "blocked", "resume-blocked", "symlink-parent", "resume-link", "invalid-parent",
              "resume-nested", "missing", "resume-missing")
    assert screen("offer")["folderCanFind"] and not screen("offer")["folderDetails"]
    assert "No checkout marker" in screen("plain")["folderDetails"]
    assert "status 128" in screen("diagnostic")["folderDetails"]
    assert not screen("back")["folderTitle"] and screen("back")["logCopy"]
    for name in ("bad", "bare", "blocked", "symlink-parent", "invalid-parent", "missing"):
        item = screen(name)
        assert item["folderTitle"] and item["folderCanChoose"] and not item["folderCanFind"]
    assert read(state / "session.json") == saved
    assert REMOTE in launch("", binary=CHECKOUT / "desktop/trial.command")

    # Only the discovery button may enumerate children. Its results start
    # unchecked. Leaving the review must not register or open the candidate.
    launch("resume-again|find Atlas Demo|query|multi 77,81|original|"
           "folder-pick Harbor projects|offered|folder-search|results|m-scan-back|manager|m-done|returned")
    preserved("original", "offered", "returned")
    results = screen("results")
    assert results["scanRoots"] == [str(parent)] and results["scanNew"] == [str(child)]
    assert not results["scanChecked"] and not results["scanCanRegister"]
    assert read(state / "session.json")["drafts"] == saved["drafts"]

    # Selecting an ordinary subdirectory inside a valid checkout still
    # opens that checkout. The existing draft stays with its pinned owner.
    launch("prior|folder-pick Harbor projects/별빛 부두/docs|inside|folder-pick atlas|restored")
    inside, restored = screen("inside"), screen("restored")
    assert inside["rowPaths"] == [str(child)] and not inside["folderTitle"]
    assert inside["mgrTabs"][-1] == str(child) and inside["mgrTarget"] == str(root / MAIN)
    assert restored["navHead"] == expected[MAIN]["head"] and restored["refScope"] == REMOTE
    assert restored["message"] == MESSAGE and read(state / "session.json")["drafts"] == saved["drafts"]
    evidence = dict(ref=REMOTE, start=expected[MAIN]["head"], kept_rows=[77, 81],
                    scroll=screen("reading")["folderScroll"], blocked=6, discovered=1,
                    unchecked=True, outer_log_reads=0, entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print("Verified Open Folder refusal, log, scroll and draft preservation, diagnostics and opt-in discovery.")


if __name__ == "__main__":
    run(qa_output())
