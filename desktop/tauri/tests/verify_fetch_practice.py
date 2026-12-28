"""Verify macOS Fetch Practice setup and hidden cancellation. Never approve a group."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

TAURI = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TAURI), str(TAURI / "tests")]
import fetch_practice as lab
from verify_reader import fingerprint

ENTRY = TAURI / "FetchPractice.command"
TABS = ("atlas", "comet", "beacon", "Atlas Review")


def digest(directory):
    return hashlib.sha256(json.dumps(fingerprint(directory), sort_keys=True).encode()).hexdigest()


def oracle(base, env, https):
    repos = base / "repos"
    before = digest(repos)
    marker = base / "fetch-v1"
    assert marker.read_bytes() == b"1\n" and stat.S_IMODE(marker.lstat().st_mode) == 0o600
    for directory in (base, base / "profile", base / "home", base / "scratch", base / "state", repos):
        lab.private(directory, base.lstat().st_dev)

    def git(tree, *args):
        return subprocess.check_output(["/usr/bin/git", *args], cwd=tree, env=env,
                                       stdin=subprocess.DEVNULL, timeout=20)

    for name in TABS:
        work = repos / name
        family, branch = ("atlas", "review") if name == "Atlas Review" else (name, "main")
        remote = repos / "remotes" / (family + ".git")
        assert git(work, "symbolic-ref", "--short", "HEAD").strip().decode() == branch
        assert git(work, "rev-parse", "--symbolic-full-name", "@{upstream}").strip().decode() == (
            "refs/remotes/origin/" + branch)
        url = git(work, "config", "--local", "remote.origin.url").decode().strip()
        if https:
            assert re.fullmatch(r"https://127\.0\.0\.1:[1-9][0-9]{0,4}/" + re.escape(remote.name), url)
        else:
            assert url == str(remote)
        assert not (work / ".git/FETCH_HEAD").exists()
        if family == "beacon":
            assert git(remote, "for-each-ref", "refs/heads") == b""
        else:
            assert git(work, "rev-parse", "@{upstream}") != git(remote, "rev-parse", "refs/heads/" + branch)
        if name in ("atlas", "comet"):
            assert git(work, "show", ":draft.txt") == b"Check the departure time.\n"
            assert (work / "draft.txt").read_bytes().endswith(b"Ask about the return trip.\n")
            assert (work / "local.txt").read_bytes() == b"Keep this local.\n"
    assert digest(repos) == before
    return before


def broker_cases():
    # These sentinels test protocol framing only. The native path never
    # gets a simulated approval, and the check process never gets a login.
    service = SimpleNamespace(username="example", token="dummy")
    request = b"SG_FETCH_LOGIN\n"

    def exchange(data, server, check, sent, accepted=False):
        reader, writer = os.pipe()
        with io.BytesIO(data) as output, os.fdopen(reader, "rb") as reply:
            child = SimpleNamespace(stdout=output, stdin=os.fdopen(writer, "wb"))
            with child.stdin:
                try:
                    lab.broker(child, server, check)
                except ValueError:
                    assert not accepted
                else:
                    assert accepted
            lines = reply.readlines()
            assert len(lines) == int(sent)
            if sent:
                assert json.loads(lines[0]) == vars(service)

    exchange(request, service, False, True, accepted=True)
    exchange(request * 2, service, False, True)
    exchange(request, service, True, False)
    exchange(request, None, False, False)
    for bad in (b"SG_FETCH_LOGIN", b"SG_FETCH_LOGIN comet.git\n", b"SG_PICK folder\n", b"SG_VERIFY sample\n",
                b'{"approved":true}\n'):
        exchange(bad, service, False, False)


def wrong_grants(default_app, profile, other):
    base = profile.parent
    grant = lab.environment(profile, None)
    # Use a valid synthetic profile and all its real coordinates to prove
    # separation from the standard app and launcher argument combinations.
    refusals = [
        (default_app, "--fetch-practice", profile),
        (lab.APP, "--organizer", profile),
        (lab.APP, "--manager-practice", profile),
        (lab.APP, "--folder", base / "repos/atlas"),
        (lab.APP, "--practice", base / "repos"),
        (lab.APP, "--fetch-practice", profile, "--confirm"),
        (lab.APP, "--fetch-practice", other),
    ]
    before = digest(base), digest(other.parent)
    for executable, *args in refusals:
        result = subprocess.run([executable, "--check", *args], cwd=base / "scratch", env=grant,
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
        assert result.returncode == 1 and not result.stdout and result.stderr, args[0]
        assert (digest(base), digest(other.parent)) == before
    return len(refusals)


def verify(default_app, setup_only):
    root = lab.practice.dogfood_root() / "fetch-launch-checks"
    lab.prepare_root(root)
    run = Path(tempfile.mkdtemp(dir=root, prefix="fresh-"))
    scratch = run / "scratch"
    scratch.mkdir(mode=0o700)
    env = dict(lab.practice.isolated(scratch), PATH="/usr/bin", SUPER_GIT_DOGFOOD_ROOT=str(run))
    trace = scratch / "unexpected-trace"
    parent = run / "fetch-lab/organizer/v1"
    print(f"Private Fetch Practice evidence: {run}", flush=True)

    def invoke(*flags):
        # Neither fixture setup nor the native process may inherit user
        # coordinates, credentials, trust, settings or Git tracing.
        poisoned = dict(env, GIT_DIR=str(trace), GIT_TRACE2_EVENT=str(trace),
                        SG_CHANGES_HOME=str(trace), SUPER_GIT_DESKTOP_HOME=str(trace),
                        SUPER_GIT_TEST_CA=str(trace), SUPER_GIT_TEST_ORIGIN="invalid")
        result = subprocess.run([ENTRY, "--check", *flags], env=poisoned, cwd=scratch,
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=180)
        assert not trace.exists()
        return result

    for bad in (("--folder", scratch), ("--confirm",), ("--fetch-practice", scratch),
                ("--https", "--https"), ("--token", "sentinel")):
        refusal = invoke(*bad)
        assert refusal.returncode != 0 and not refusal.stdout
        assert b"sentinel" not in refusal.stderr and not parent.exists()

    alias = run / "alias"
    alias.symlink_to(scratch)
    try:
        lab.prepare_root(alias / "rejected")
    except SystemExit:
        assert not (scratch / "rejected").exists()
    else:
        raise AssertionError("Accepted a linked Git fixture directory.")
    with patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, b"", b"")):
        try:
            lab.prepare_root(parent)
        except ValueError:
            assert not parent.exists()
        else:
            raise AssertionError("Accepted an unverified mount.")

    # A pre-existing public lab directory must not acquire private
    # descendants even if the profile itself would have been new.
    shared = run / "shared" / "fetch-lab"
    shared.mkdir(parents=True)
    shared.chmod(0o755)
    try:
        with lab.fixture(shared.parent, False):
            raise AssertionError("Accepted an unprotected lab parent.")
    except ValueError:
        assert not any(shared.iterdir())

    broker_cases()
    with lab.fixture(run, False) as (profile, server):
        assert server is None and not any(profile.iterdir())
        assert not any((profile.parent / "state").iterdir())
        assert not any(k.startswith(("SG_", "SUPER_GIT_TEST_")) for k in lab.environment(profile, server))
        oracle(profile.parent, env, False)
        original = digest(profile.parent)
    with lab.fixture(run, False) as (other, _):
        assert other.parent != profile.parent and other.parent.parent == parent
        assert other.parent.name.startswith("local-fetch-")
        assert digest(profile.parent) == original
        if setup_only:
            print("Offline fixture, fresh-only setup and broker checks passed. No app started.")
            return

        assert lab.APP.is_file() and default_app.is_file() and not lab.APP.samefile(default_app)
        for executable in (lab.APP, default_app):
            subprocess.run(["/usr/bin/codesign", "--verify", "--strict", executable.parents[2]],
                           env=env, cwd=scratch, check=True, timeout=30)
        denied = wrong_grants(default_app, profile, other)

    evidence = {"denied": denied, "runs": [], "binary_sha256": hashlib.sha256(lab.APP.read_bytes()).hexdigest()}
    for https in (False, True):
        existing = set(parent.iterdir())
        result = invoke(*(["--https"] if https else []))
        assert result.returncode == 0, result.stderr.decode(errors="replace")[-500:]
        report = json.loads(result.stdout)
        assert report["ok"] is True and report["secondary"] is None
        primary = report["primary"]
        assert primary["fetch"] is True and primary["cancelled"] is True and primary["ok"] is True
        assert primary["https"] is https and primary["groups"] == 3 and primary["checkouts"] == 4
        base, = set(parent.iterdir()) - existing
        assert base.name.startswith("local-fetch-") and digest(profile.parent) == original
        assert not any((base / "state").iterdir()) and not (base / "tls").exists()
        assert {p.name for p in (base / "profile").iterdir()} == {"workspace.json", "workspace.lock"}
        saved = json.loads((base / "profile/workspace.json").read_bytes())
        assert saved["tabs"] == [0, 1, 2, 3] and saved["target"] == 0 and saved["viewing"] == 3
        assert [item["checkout"]["path"] for item in saved["members"]] == [
            str(base / "repos" / name) for name in TABS]
        evidence["runs"].append({"sample": base.name, "report": report,
                                 "repository_sha256": oracle(base, env, https)})
    (run / "evidence.json").write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
    print(f"Two fresh hidden reviews cancelled, no test-server requests, {denied} rejected app grants.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS with assertions enabled.")
    os.umask(0o077)
    os.environ["PATH"] = "/usr/bin"
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--default-app", type=Path, default=lab.practice.APP)
    parser.add_argument("--setup-only", action="store_true", help="Skip app binaries and loopback")
    options = parser.parse_args()
    verify(options.default_app.resolve(), options.setup_only)
