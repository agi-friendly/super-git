"""Launch Work against a fixed private example pair, without a folder picker."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE / "changes-practice")]
import practice
import sample

WINDOWS = sys.platform == "win32"
RELEASE = HERE.parents[1] / "target/organizer-changes-build/release"
APP = (RELEASE / "super-git-log.exe" if WINDOWS else
       RELEASE / "bundle/macos/Super Git Work Changes.app/Contents/MacOS/super-git-log")
NAMES = ("Harbor", "Meadow")


class NativeRefusal(ValueError):
    """A refused proof must be distinguishable from a crash or timeout."""


def setup(*, manual=False):
    if sys.platform not in ("darwin", "win32") or sys.version_info < ((3, 13) if WINDOWS else (3, 9)):
        raise ValueError("Use Python 3.13+ on Windows or 3.9+ on macOS.")
    if not APP.is_file() or APP.resolve(strict=True) != APP:
        raise ValueError("Build Work Changes Practice first.")
    base = practice.external_path(practice.dogfood_root() / "work-changes")
    if WINDOWS:
        if len(str(base)) > 120:
            raise ValueError("Choose a short external practice root.")
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
    else:
        from fetch_practice import prepare_root
        prepare_root(base)
    # A check always starts in a new private directory. The user-visible
    # sample has its own durable profile and must never inherit a check.
    if manual:
        run = practice.external_path(base / "work-changes-manual")
        new = practice.dogfood.metadata(run) is None
        if new:
            run.mkdir(mode=0o700)
    else:
        run = practice.external_path(Path(tempfile.mkdtemp(prefix="work-changes-check-", dir=base)))
        new = True
    root, home, profile = run / "checkout-root", run / "home", run / "profile"
    if new:
        for path in (root, home, profile):
            path.mkdir(mode=0o700)
        for name in NAMES:
            path = root / name
            path.mkdir(mode=0o700)
            sample.materialize(path)
    for directory in (run, root, home, profile):
        practice.external_path(directory)
        if not directory.is_dir():
            raise ValueError("The example is incomplete.")
    if not new:
        # Never silently bootstrap an empty profile after losing a saved session.
        for name in ("workspace.json", "workspace.lock"):
            info = (profile / name).lstat()
            if practice.redirected(info) or info.st_nlink != 1:
                raise ValueError("The profile must be private.")
    env = {k: str(home) for k in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME",
                                  "CFFIXED_USER_HOME", "TMPDIR", "TEMP", "TMP")}
    if WINDOWS:
        env.update(SYSTEMROOT=r"C:\Windows", WINDIR=r"C:\Windows", PATH=r"C:\Windows\System32;C:\Windows",
                   WEBVIEW2_USER_DATA_FOLDER=str(home / "view"))
    else:
        env["PATH"] = "/usr/bin"
    return root, env


def run(root, env, role, proof, *, check=False):
    if root.name != "checkout-root" or root.parent / "home" != Path(env["HOME"]):
        raise ValueError("Wrong practice home.")
    args = [APP, *(["--check"] if check else []), role]
    # The existing app watchdog still limits each hidden launch to 120 s.
    result = subprocess.run(args, cwd=env["HOME"], env=env, input=proof, capture_output=True,
                            timeout=150 if check else None if role == "--work-changes" else 45)
    if result.returncode == 2 and not result.stdout:
        raise NativeRefusal("Changes Practice refused its checkout or profile.")
    if check and result.returncode:
        # Only generated checks run this probe. Never forward native stderr.
        report = json.loads(result.stdout)
        stage = report.get("primary", {}).get("reason")
        if isinstance(stage, str) and len(stage) < 64 and stage.isascii() and all(
                c.isalnum() or c in " -+" for c in stage):
            print("Work Changes check failed at", stage, file=sys.stderr)
    if result.returncode or len(result.stdout) > 1024 * 1024:
        raise ValueError("Work Changes did not complete.")
    return result.stdout


def issue(root, env):
    proof = run(root, env, "--issue-changes", b"")
    if len(proof) != 64 or proof[:32] == proof[32:]:
        raise ValueError("Expected two independent checkout identities.")
    return proof


def capture(root, env, proof):
    return json.loads(run(root, env, "--capture-changes", proof))


def verify(root, env, proof):
    if not __debug__:
        raise ValueError("Use assertions for the hidden check.")
    sys.path.insert(0, str(HERE / "changes-practice/tests"))
    from verify import fingerprint
    before = fingerprint(root, fresh=True)
    profile = root.parent / "profile"
    assert not any(profile.iterdir())
    previous = None
    observations = []
    for restart in (False, True):
        reply = json.loads(run(root, env, "--work-changes", proof, check=True))
        result = reply["primary"]
        assert reply["ok"] and result["ok"] and reply["secondary"] is None
        observed = result["observations"]
        assert observed == dict(restart=restart, rows=8, comparisons=9, denials=9, draft=True,
                                reading=True, spaces=True, cancelled=True, shortcut=True)
        assert proof == issue(root, env) and fingerprint(root) == before
        saved = json.loads((profile / "workspace.json").read_bytes())
        assert saved["tabs"] == [0, 1] and saved["target"] == 0 and saved["viewing"] == 1
        space, = saved["spaces"]
        assert space["name"] == "Review" and space["members"] == [0, 1] and saved["active"] == space["id"]
        first, second = saved["members"]
        draft, = saved["drafts"]["records"]
        assert draft["message"] == "  Harbor review\n한글 메모\n" and draft["target"] == 0
        assert first["family"] != second["family"] and second["reading"]["sha"] == draft["basis"]["head"]
        keep = [saved["tabs"], saved["spaces"], saved["active"], saved["target"],
                saved["viewing"], second["reading"], saved["drafts"]]
        if restart:
            assert keep == previous
        previous = keep
        observations.append(observed)
    print(json.dumps(dict(runs=observations, unchanged=len(before))))


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        raise SystemExit("Usage: WorkChanges [--check]")
    check = len(sys.argv) == 2
    root, env = setup(manual=not check)
    proof = issue(root, env)
    if check:
        verify(root, env, proof)
    elif run(root, env, "--work-changes", proof):
        raise ValueError("Unexpected output.")


if __name__ == "__main__":
    if not WINDOWS:
        os.umask(0o077)
    try:
        main()
    except (KeyboardInterrupt, Exception):
        raise SystemExit("Cannot verify Work Changes. Check the separate build and practice directory.") from None
