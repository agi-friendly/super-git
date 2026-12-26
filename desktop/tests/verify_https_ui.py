"""Exercise the one-time HTTPS flow with an isolated app and a loopback origin."""

import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import time

from fixture import git
from https_fixture import Server, TABS
from verify import APP, PROBE, read
from verify_fetch import check_updates, expected, snapshot
from verify_fetch_ui import MESSAGE, SELECT_ALL, changes, check_return, check_review
from verify_locate import snapshot as fingerprint
from verify_overview_ui import feed


def launch_ui(output, server, actions="", overview=True):
    root, screens, state = output / "repos", output / "screens", output / "state"
    login = json.dumps({"username": server.username, "token": server.token}).encode()
    basic = base64.b64encode(f"{server.username}:{server.token}".encode())
    private = (server.username.encode(), server.token.encode(), basic)

    def check_private(data):
        # Never put the offending bytes into an assertion or subprocess error.
        if any(value in data for value in private):
            raise AssertionError("Demo login appeared outside its input pipe")

    home = str(root / ".home")
    env = {
        "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "SUPER_GIT_DESKTOP_HOME": str(state), "SUPER_GIT_HOME": str(output / "cli"),
        "SUPER_GIT_DEMO_ROOT": str(root), "SUPER_GIT_TEST_CA": str(server.ca),
        "SUPER_GIT_TEST_ORIGIN": server.base,
    }
    if actions:
        env.update(FIXTURE=str(root), EVIDENCE=str(screens), ACTIONS=actions, STARTED=str(time.time()))
    args = [PROBE if actions else APP, "--check", "--https-demo"]
    if overview:
        args.append("--overview")
    args += ["--tabs", *(root / name for name in TABS)]
    result = subprocess.run(args, env=env, input=login, capture_output=True, timeout=45)
    check_private(result.stdout)
    check_private(result.stderr)
    check_private(json.dumps(server.events).encode())
    for file in output.rglob("*"):
        if file.is_file() and not file.is_symlink():
            check_private(file.read_bytes())
    assert result.returncode == 0, ("App exited", result.returncode)
    return result.stdout.decode().strip()


def check(output, server):
    root, screens = output / "repos", output / "screens"
    screens.mkdir()

    def screen(name):
        return read(screens / (name + ".json"))

    def launch(actions="", overview=True):
        return launch_ui(output, server, actions, overview)

    untouched = fingerprint(root)
    assert launch() == "Space Overview 4 of 4 worktrees 1 incoming 1 matches"
    assert not server.events and fingerprint(root) == untouched
    launch("start|type " + MESSAGE + "|typed|pick 0|draft|tab 1|comet-log|pair|combined|overview|offline|"
           "fetch|review|fetch-row 0|selected|auth|credential|auth-cancel|cancelled|auth|again|"
           "auth-demo|attached|auth-remove|removed|auth|once|auth-demo|pending|fetch-close|closed|"
           "fetch|reopened|fetch-close|local|ov-close|back", overview=False)
    assert not server.events and fingerprint(root) == untouched
    dialog = screen("credential")
    assert dialog["authOpen"] and dialog["authDemo"] and not dialog["authEditable"]
    assert dialog["authDestination"] == server.base + "/atlas.git"
    for name in ("review", "cancelled", "attached", "removed", "pending", "reopened"):
        review = screen(name)
        check_review(review)
        assert review["fetchCredentials"] == [name in ("attached", "pending"), False, False]
    check_return(screen("combined"), screen("back"))

    # Passing the demo login to the app must not attach it automatically,
    # even after an explicit selection in the previous process.
    launch("local-only|fetch|anonymous|fetch-toggle 0|atlas-only|fetch-execute|denied|"
           "fetch-close|unchanged|ov-close|returned")
    assert fingerprint(root) == untouched
    assert screen("anonymous")["fetchCredentials"] == [False] * 3
    assert screen("denied")["fetchStates"] == ["Failed", "Skipped", "Skipped"]
    assert server.events == [dict(method="GET", path="/atlas.git/info/refs", auth="none", status=401)]

    before = snapshot(root)
    approved = expected(root, ("atlas", "Atlas Review", "comet"))
    atlas = changes(root, "atlas") + changes(root, "Atlas Review")
    comet = changes(root, "comet")
    launch("overview|fetch|fresh|fetch-row 0|family|auth|login|auth-demo|ready|" + SELECT_ALL +
           "|fetch-execute|partial|fetch-row 0|updated|fetch-details|incoming|close-detail|results|"
           "fetch-retry|retry|fetch-close|refreshed|ov-close|finished")
    check_updates(root, before, approved)
    check_review(screen("ready"))
    assert screen("ready")["fetchCredentials"] == [True, False, False]
    assert screen("approved")["fetchChecked"] == [True] * 3
    partial = screen("partial")
    assert partial["fetchMode"] == "results" and partial["fetchStates"] == ["Updated", "Updated", "Failed"]
    family, public, failed = partial["fetchChanges"]
    assert sorted(family) == sorted(atlas) and len(family) == 3 and public == comet and not failed
    detail = screen("incoming")
    assert detail["commitID"] == family[0]
    assert detail["patch"].encode() == git(root / "atlas", "diff", "--full-index", family[0] + "^", family[0])
    assert screen("refreshed")["ovMatches"] == feed(root, TABS)
    for key in ("target", "viewing", "message", "files"):
        assert screen("finished")[key] == screen("returned")[key]

    # Authentication is scoped to Atlas, even on the same HTTPS origin.
    # There must be no second request to the redirect destination.
    contacts = [(event["method"], event["path"], event["auth"], event["status"])
                for event in server.events[1:]]
    assert contacts == [
        ("GET", "/atlas.git/info/refs", "valid", 200),
        ("POST", "/atlas.git/git-upload-pack", "valid", 200),
        ("GET", "/comet.git/info/refs", "none", 200),
        ("POST", "/comet.git/git-upload-pack", "none", 200),
        ("GET", "/beacon.git/info/refs", "none", 302),
    ]
    after = fingerprint(root)
    launch("restart|fetch|relaunch|fetch-close|last|ov-close|done")
    for name in ("retry", "relaunch"):
        review = screen(name)
        assert review["fetchMode"] == "review" and not any(review["fetchCredentials"])
        assert not any(review["fetchChecked"]) and not review["fetchCanExecute"]
    assert len(server.events) == 1 + len(contacts) and fingerprint(root) == after
    atlas = root / "atlas"
    old = atlas / ".git/config"
    original = old.read_bytes()
    try:
        # The origin name and current tip remain identical, but the URL
        # changed. A successful attempt for the old origin no longer applies.
        git(atlas, "config", "remote.origin.url", server.base + "/comet.git")
        changed = fingerprint(root)
        launch("changed-url|fetch|other-origin|fetch-close|back-again")
        assert "Different origin" in screen("other-origin")["fetchDetails"][0]
        assert len(server.events) == 1 + len(contacts) and fingerprint(root) == changed
    finally:
        old.write_bytes(original)
    (output / "contacts.json").write_text(json.dumps(server.events, indent=2) + "\n")
    print("Verified offline launch, cancellation, anonymous refusal, one-time HTTPS approval, "
          "redirect rejection, exact patches and credential-free restart.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_https_ui.py <new-output-directory>")
    directory = Path(sys.argv[1]).resolve()
    directory.mkdir(parents=True, exist_ok=False)
    with Server(directory / "repos") as service:
        check(directory, service)
