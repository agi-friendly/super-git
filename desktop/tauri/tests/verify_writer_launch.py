"""Verify WriterLab.command with private synthetic data. No native Yes response."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unicodedata
from unittest.mock import patch

TAURI = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TAURI), str(TAURI / "tests")]
import practice
from verify_reader import fingerprint
import writer_lab

ENTRY = TAURI / "WriterLab.command"
WRITER = writer_lab.APP


def digest(path):
    return hashlib.sha256(json.dumps(fingerprint(path), sort_keys=True).encode()).hexdigest()


def broker_denials(profile, scratch):
    # A renderer cannot promote a scan into selection, append a path
    # to a picker message or turn the broker into a consent channel.
    for line in (b"SG_PICK root\n", b"SG_VERIFY sample\n", b"SG_FETCH_LOGIN\n",
                 b"SG_PICK folder /\n", b'{"approve":true}\n'):
        child = SimpleNamespace(stdin=io.BytesIO(), stdout=io.BytesIO(line))
        try:
            writer_lab.broker(child, profile, scratch, True)
        except ValueError:
            assert not child.stdin.getvalue()
        else:
            raise AssertionError("Unexpected writer broker response.")


def oracle(base, env):
    repos = base / "repos"
    before = digest(repos)
    heads = []
    for name in ("Atlas", "Garden"):
        tree = repos / name

        def git(*args):
            return subprocess.check_output(["/usr/bin/git", *args], env=env, cwd=tree,
                                           stdin=subprocess.DEVNULL, timeout=30)

        assert git("remote") == b""
        assert git("symbolic-ref", "HEAD") == b"refs/heads/main\n"
        assert git("rev-list", "--count", "HEAD") == b"1\n"
        assert git("ls-tree", "--name-only", "HEAD") == b"extra.txt\nmap.txt\n"
        assert git("show", "HEAD:map.txt") == b"base\n"
        assert git("show", ":map.txt") == b"staged\n"
        assert (tree / "map.txt").read_bytes() == b"working\n"
        assert git("show", ":guide.md") == (tree / "guide.md").read_bytes() == b"guide\n"
        assert git("show", "HEAD:extra.txt") == git("show", ":extra.txt") == b"old\n"
        assert (tree / "extra.txt").read_bytes() == b"new\n"
        changes = git("status", "--porcelain=v1", "-z", "--untracked-files=all")
        assert unicodedata.normalize("NFC", changes.decode()) == (
            " M extra.txt\0A  guide.md\0MM map.txt\0?? 메모.txt\0")
        assert not (tree / ".git/hooks").exists()
        assert not list((tree / ".git").glob("super-git-*"))
        heads.append(git("rev-parse", "HEAD").decode().strip())
    assert len(set(heads)) == 2 and digest(repos) == before
    return heads


def saved_state(base, heads):
    profile = base / "profile"
    for name, length in (("writer-v1.jsonl", len(b'{"version":1}\n')), ("writer-v1.sha256", 32)):
        info = (profile / name).lstat()
        assert stat.S_ISREG(info.st_mode) and stat.S_IMODE(info.st_mode) == 0o600
        assert info.st_nlink == 1 and info.st_size == length
    assert (profile / "writer-v1.jsonl").read_bytes() == b'{"version":1}\n'
    state = json.loads((profile / "workspace.json").read_bytes())
    assert state["tabs"] == [0, 1] and state["target"] == 0 and state["viewing"] == 1
    assert not state["roots"] and len(state["members"]) == 2
    assert [m["checkout"]["path"] for m in state["members"]] == [
        str(base / "repos" / name) for name in ("Atlas", "Garden")]
    draft, = state["drafts"]["records"]
    assert draft["target"] == 0 and draft["basis"]["head"] == heads[0]
    assert draft["message"] == "Review map changes\n\n경로 확인"


def verify(default_app, setup_only):
    root = practice.external_path(practice.dogfood_root() / "writer-launch-checks")
    writer_lab.prepare_root(root)
    run = Path(tempfile.mkdtemp(dir=root, prefix="boundary-"))
    scratch = run / "scratch"
    scratch.mkdir(mode=0o700)
    env = dict(practice.isolated(scratch), PATH="/usr/bin", SUPER_GIT_DOGFOOD_ROOT=str(run))
    trace = scratch / "unexpected-trace"
    print(f"Private Writer Lab evidence: {run}", flush=True)

    def invoke(*flags, **overrides):
        # A product launcher inheriting the caller's Git coordinates would
        # use the wrong checkout and expose activity in its trace.
        poisoned = dict(env, GIT_DIR=str(trace), GIT_TRACE2_EVENT=str(trace),
                        GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="core.bare", GIT_CONFIG_VALUE_0="true")
        result = subprocess.run([ENTRY, *flags], env={**poisoned, **overrides}, cwd=scratch,
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=180)
        assert not trace.exists()
        return result

    # Exercise setup without either app. Invalid arguments or roots must
    # fail before a directory, marker or example Git object is created.
    for args in (("--folder", scratch), ("--confirm",), ("--workspace-writer", scratch), ("--check",)):
        assert invoke("--setup-only", *args).returncode != 0
    alias = run / "alias"
    alias.symlink_to(scratch)
    assert invoke("--setup-only", SUPER_GIT_DOGFOOD_ROOT=str(alias)).returncode != 0
    assert not (scratch / "writer-lab").exists() and not (run / "writer-lab").exists()
    with patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, b"", b"")):
        try:
            writer_lab.prepare_root(run / "missing-mount-proof")
        except ValueError:
            pass
        else:
            raise AssertionError("Accepted a volume without positive local mount evidence.")
    assert not (run / "missing-mount-proof").exists()

    parent = run / "writer-lab/organizer/v1"
    fixed = parent / "local-writer"
    setup = invoke("--setup-only")
    assert setup.returncode == 0 and Path(setup.stdout.decode().strip()) == fixed / "profile"
    assert not list((fixed / "profile").iterdir())
    broker_denials(fixed / "profile", scratch)
    heads = oracle(fixed, env)
    before = digest(fixed)
    repeat = invoke("--setup-only")
    assert repeat.returncode == 0 and repeat.stdout == setup.stdout and digest(fixed) == before
    fresh = invoke("--fresh", "--setup-only")
    assert fresh.returncode == 0 and fresh.stdout != setup.stdout and digest(fixed) == before
    other = Path(fresh.stdout.decode().strip()).parent
    assert other.parent == parent and other.name.startswith("local-writer-")
    assert oracle(other, env) == heads
    marker = fixed / "writer-v1"
    marker.rename(fixed / "saved-marker")
    damaged = digest(fixed)
    assert invoke("--setup-only").returncode != 0 and digest(fixed) == damaged
    marker.symlink_to("saved-marker")
    damaged = digest(fixed)
    assert invoke("--setup-only").returncode != 0 and digest(fixed) == damaged
    if setup_only:
        print("Setup and refusal checks passed. No app was started.")
        return

    # Use a real check-mode grant for the wrong-mode controls. Passing a
    # malformed path to both executables would not test their separation.
    assert WRITER.is_file() and default_app.is_file() and not WRITER.samefile(default_app)
    assert invoke("--check", "--fresh").returncode != 0
    for executable in (WRITER, default_app):
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", executable.parents[2]],
                       env=env, cwd=scratch, check=True, timeout=30)

    profile = writer_lab.prepare(run, check=True)
    base = profile.parent
    with tempfile.TemporaryDirectory(dir=base, prefix="run-") as private:
        grant = writer_lab.environment(profile, private, True)
        denials = [
            (default_app, "--workspace-writer", profile),
            (default_app, "--organizer", profile),
            (WRITER, "--organizer", profile),
            (WRITER, "--manager-practice", profile),
            (WRITER, "--practice", base / "repos"),
            (WRITER, "--folder", base / "repos/Atlas"),
            (WRITER, "--workspace-writer", profile, "--confirm"),
            (WRITER, "--workspace-writer", other / "profile"),
        ]
        prior = digest(profile), digest(base / "repos"), digest(other)
        for binary, *args in denials:
            result = subprocess.run([binary, "--check", *args], cwd=private, env=grant,
                                    stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
            assert result.returncode == 1 and not result.stdout and result.stderr, args[0]
            assert (digest(profile), digest(base / "repos"), digest(other)) == prior

    evidence = {"denied": len(denials), "heads": heads, "runs": [],
                "writer_sha256": hashlib.sha256(WRITER.read_bytes()).hexdigest(),
                "default_sha256": hashlib.sha256(default_app.read_bytes()).hexdigest()}
    for _ in range(2):
        existing = set(parent.iterdir())
        proc = invoke("--check")
        assert proc.returncode == 0, proc.stderr.decode(errors="replace")[-600:]
        report = json.loads(proc.stdout)
        primary = report["primary"]
        assert report["ok"] is True and report["secondary"] is None
        assert all(primary[key] is True for key in ("ok", "writer", "stage", "commit", "retained"))
        assert primary["cancelled"] == 2 and primary["emptyHistory"]
        sample, = set(parent.iterdir()) - existing
        assert sample.name.startswith("workspace-check-writer-")
        assert digest(fixed) == damaged and oracle(sample, env) == heads
        saved_state(sample, heads)
        evidence["runs"].append({"sample": sample.name, "report": report,
                                 "repository_sha256": digest(sample / "repos")})
    (run / "evidence.json").write_text(json.dumps(evidence, indent=2) + "\n", encoding="utf-8")
    print(f"Two hidden Writer Lab launches, four cancellations, {len(denials)} rejected app grants.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS with assertions enabled.")
    os.umask(0o077)
    os.environ["PATH"] = "/usr/bin"
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--default-app", type=Path, default=practice.APP)
    parser.add_argument("--setup-only", action="store_true", help="Skip both app binaries")
    args = parser.parse_args()
    verify(args.default_app.resolve(), args.setup_only)
