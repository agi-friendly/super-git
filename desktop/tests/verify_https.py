"""Exercise the bundled HTTPS fetch helper exclusively against a loopback fixture."""

import base64
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
from tempfile import TemporaryDirectory

from fixture import git
from https_fixture import Server, TABS, certificate
from verify_commit import BIN
from verify_fetch import FETCH, check_updates, expected, history, snapshot, targets


ATLAS, COMET, BEACON, REVIEW = TABS
PAIR = (ATLAS, REVIEW)


def credential_markers(username, tokens):
    markers = {username.encode(), base64.b64encode(username.encode())}
    for token in tokens:
        raw = token.encode()
        markers.update((raw, base64.b64encode(raw), base64.b64encode(username.encode() + b":" + raw)))
    return markers


def check_secrets(markers, data):
    # Keep failures free of credentials and their encoded representations.
    if any(value in data for value in markers):
        raise AssertionError("Credential material escaped the helper's private input")


def check_files(markers, folder):
    for path in folder.rglob("*"):
        check_secrets(markers, os.fsencode(path.name))
        if path.is_file() and not path.is_symlink():
            check_secrets(markers, path.read_bytes())


def helper(server, request, markers, env_changes=None):
    home = server.root / ".home"
    state = server.root.parent / "state"
    state.mkdir(mode=0o700, exist_ok=True)
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home),
        "SUPER_GIT_DESKTOP_HOME": str(state),
        "SUPER_GIT_HOME": str(home / "cli"),
        "SUPER_GIT_DEMO_ROOT": str(server.root),
        "SUPER_GIT_TEST_CA": str(server.ca),
        "SUPER_GIT_TEST_ORIGIN": server.base,
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_ALLOW_PROTOCOL": "",
        "GIT_TERMINAL_PROMPT": "0",
    }
    for key, value in (env_changes or {}).items():
        if value is None:
            env.pop(key)
        else:
            env[key] = value
    command = [str(BIN / FETCH)]
    check_secrets(markers, json.dumps([command, env]).encode())
    result = subprocess.run(command, cwd=home, env=env, input=json.dumps(request).encode(),
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=45)
    check_secrets(markers, result.stdout)
    check_secrets(markers, result.stderr)
    response = json.loads(result.stdout)
    check_secrets(markers, json.dumps(response).encode())
    assert result.returncode == 0
    return response


def verify(server, output):
    root = server.root
    for origin in (server.base, server.redirect):
        assert re.fullmatch(r"https://127\.0\.0\.1:[1-9][0-9]{0,4}", origin)
    assert server.base != server.redirect
    invalid = secrets.token_urlsafe(24)
    markers = credential_markers(server.username, (server.token, invalid))
    credential = {"username": server.username, "token": server.token}
    cases = {}
    observed = []

    def call(label, request, name=ATLAS, auth="none", statuses=(), success=False,
             approved=None, env_changes=None):
        before = snapshot(root)
        assert server.events == observed, "unexpected traffic outside an approved operation"
        start = len(observed)
        response = helper(server, request, markers, env_changes)
        events = server.events[start:]
        check_secrets(markers, json.dumps(events).encode())
        check_files(markers, root)
        check_updates(root, before, approved or {})

        # Every expected request must match in order. Redirects, retries,
        # replayed credentials and unnecessary branch-by-branch reads fail.
        endpoints = [("GET", "info/refs"), ("POST", "git-upload-pack")]
        expected_events = [
            dict(method=method, path=f"/{name}.git/{suffix}", auth=auth, status=status)
            for (method, suffix), status in zip(endpoints, statuses)
        ]
        assert events == expected_events, label
        observed.extend(expected_events)
        assert response["ok"] is success, label
        if success:
            data = response["data"]
            assert data["transport"] == "https" and data["demo"] is True
            assert data["remote"] == "origin" and data["source"] == f"{server.base}/{name}.git"
            cases[label] = data["state"]
            return data
        error = response["error"]
        assert error["message"] and error["outcome"] == "failed", label
        for secret in (str(root), server.base, server.redirect, "fixture-user", "private-query"):
            assert secret not in json.dumps(error), label
        cases[label] = error["outcome"]

    def review(label, names=PAIR):
        group = targets(root, names)
        data = call(label, {"action": "preview", "targets": group}, names[0], success=True)
        assert data["state"] == "ready" and data["updates"] == []
        assert re.fullmatch("[0-9a-f]{64}", data["plan_id"])
        return dict(action="execute", targets=group, approval=data["plan_id"], confirmed=True)

    def publish(label, names, auth):
        request = review(label + " review", names)
        if auth == "valid":
            request["credential"] = credential
        approved = expected(root, names)
        report = call(label, request, names[0], auth, (200, 200), success=True, approved=approved)
        assert report["state"] == "updated" and report["plan_id"] == request["approval"]
        updates = {item["upstream"]: item for item in report["updates"]}
        assert len(updates) == len(report["updates"]) == len(names)
        for target in request["targets"]:
            ref, old = target["upstream"], target["upstream_tip"]
            row = updates[ref]
            new = approved[(names[0], ref)]
            assert row["before"] == old and row["after"] == new
            revision = f"{old}..{new}"
            assert row["count"] == int(git(root / names[0], "rev-list", "--count", revision))
            assert row["commits"] == history(root / names[0], revision)
        return request

    request = review("cancelled review")
    preview = {"action": "preview", "targets": request["targets"]}
    private = dict(request, credential=credential)
    call("credential supplied to preview", dict(preview, credential=credential))
    call("confirmation false", dict(private, confirmed=False))
    call("confirmation missing", {key: value for key, value in private.items() if key != "confirmed"})
    call("credential delimiter", dict(private, credential=dict(credential, username="invalid:user")))
    call("credential newline", dict(private, credential=dict(credential, token=invalid + "\n")))
    call("approval changed", dict(private, approval="0" * 64))
    call("selection changed", dict(private, targets=private["targets"][:1]))
    call("missing test trust", preview, env_changes={"SUPER_GIT_TEST_CA": None})
    call("wrong origin", preview, env_changes={"SUPER_GIT_TEST_ORIGIN": server.redirect})

    atlas = root / ATLAS
    config = atlas / ".git/config"
    original = config.read_bytes()
    url = server.base + "/atlas.git"
    try:
        for label, bad in (
            ("unencrypted", url.replace("https://", "http://")),
            ("userinfo", url.replace("://", "://fixture-user@")),
            ("query", url + "?private-query"),
            ("fragment", url + "#private-query"),
            ("traversal", server.base + "/city/../atlas.git"),
            ("encoded slash", server.base + "/city%2Fatlas.git"),
            ("other port", server.redirect + "/atlas.git"),
        ):
            git(atlas, "config", "remote.origin.url", bad)
            call(label, preview)
        git(atlas, "config", "remote.origin.url", server.base + "/comet.git")
        call("approved URL replaced", private)
    finally:
        config.write_bytes(original)

    # Use a second short-lived CA only inside this disposable fixture.
    # A fresh approval with the wrong trust anchor must fail before HTTP.
    original_ca = server.ca.read_bytes()
    with TemporaryDirectory(dir=output) as temp:
        certificate(Path(temp))
        try:
            server.ca.write_bytes((Path(temp) / "ca.pem").read_bytes())
            call("trust changed after review", private)
            untrusted = review("fresh review under different CA")
            assert untrusted["approval"] != private["approval"]
            call("untrusted server", dict(untrusted, credential=credential))
        finally:
            server.ca.write_bytes(original_ca)

    # A trusted CA alone is insufficient. The leaf must also match the
    # approved host. Keep the connection on the same loopback address.
    with Server(output / "mismatch" / "repos", wrong_name=True) as mismatch:
        login = dict(username=mismatch.username, token=mismatch.token)
        markers.update(credential_markers(mismatch.username, (mismatch.token,)))
        before = snapshot(mismatch.root)
        group = targets(mismatch.root, PAIR)
        checked = helper(mismatch, dict(action="preview", targets=group), markers)
        assert checked["ok"]
        attempt = dict(action="execute", targets=group, confirmed=True, credential=login,
                       approval=checked["data"]["plan_id"])
        denied = helper(mismatch, attempt, markers)
        assert not denied["ok"] and "certificate" in denied["error"]["message"]
        assert not mismatch.events and snapshot(mismatch.root) == before
        cases["trusted CA but wrong hostname"] = "failed"

    call("authentication required", request, statuses=(401,))
    call("invalid token", dict(request, credential=dict(credential, token=invalid)),
         auth="invalid", statuses=(401,))
    for mode, expected_status in (
        ("deny", (401,)), ("redirect", (302,)), ("post-redirect", (200, 307)),
        ("error", (500,)), ("corrupt", (200, 200))
    ):
        server.mode = mode
        call(mode, private, auth="valid", statuses=expected_status)
    server.mode = "normal"
    # Change only a sibling branch mapping while the approved GET runs.
    # Restore the test input before comparing to the original fingerprint.
    before = snapshot(root)
    server.after_advertisement = lambda: config.write_bytes(original + b"\n[branch \"review\"]\n\tmerge = refs/heads/main\n")
    try:
        response = helper(server, private, markers)
        assert not response["ok"] and response["error"]["outcome"] == "failed"
        observed.append(dict(method="GET", path="/atlas.git/info/refs", auth="valid", status=200))
        assert server.events == observed
        cases["sibling branch mapping changed before POST"] = "failed"
    finally:
        server.after_advertisement = None
        config.write_bytes(original)
    after = snapshot(root)
    changed = ".git/config"
    assert before["clients"][ATLAS]["files"].pop(changed)[-1] == after["clients"][ATLAS]["files"].pop(changed)[-1]
    assert before == after
    beacon = review("redirecting repository review", (BEACON,))
    call("anonymous redirect", beacon, BEACON, statuses=(302,))
    publish("anonymous update", (COMET,), "none")
    completed = publish("authenticated grouped update", PAIR, "valid")
    call("completed approval replay", completed)

    assert server.events == observed
    # Persist only public test labels and HTTP status codes. Endpoint URLs,
    # generated usernames and credential values stay out of the report.
    report = {"cases": cases, "http_statuses": [event["status"] for event in server.events]}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    return markers, len(cases)


def run(output):
    output.mkdir(parents=True, exist_ok=False)
    with Server(output / "repos") as server:
        markers, count = verify(server, output)
    check_files(markers, output)
    print(f"Verified {count} loopback HTTPS cases, protected Git state and credential boundaries.")


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_https.py <new-output-directory>")
    run(Path(sys.argv[1]).resolve())
