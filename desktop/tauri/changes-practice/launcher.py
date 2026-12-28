"""Generate one private example. Neither a path nor an existing profile is an input."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import sample
import practice

WINDOWS = sys.platform == "win32"
RELEASE = HERE.parents[2] / "target/changes-practice-build/release"
APP = (RELEASE / "super-git-changes-practice.exe" if WINDOWS else
       RELEASE / "bundle/macos/Super Git Changes Practice.app/Contents/MacOS/super-git-changes-practice")


class NativeRefusal(ValueError):
    """Keep a native refusal distinguishable from a crash or missing executable."""


def setup():
    if sys.platform not in ("darwin", "win32") or sys.version_info < ((3, 13) if WINDOWS else (3, 9)):
        raise ValueError("Use Python 3.13+ on Windows or 3.9+ on macOS.")
    if not APP.is_file() or APP.resolve(strict=True) != APP:
        raise ValueError("Build the dedicated practice executable first.")

    base = practice.external_path(practice.dogfood_root() / "changes-practice")
    if WINDOWS:
        # mkdir(0700) on supported Python applies a private DACL. The
        # native reader independently verifies ownership and every ACL.
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
        if len(str(base)) > 135:
            raise ValueError("Choose a shorter external practice root.")
    else:
        from fetch_practice import prepare_root
        prepare_root(base)

    run = practice.external_path(Path(tempfile.mkdtemp(prefix="changes-sample-", dir=base)))
    root, home = run / "checkout", run / "home"
    for folder in (root, home):
        folder.mkdir(mode=0o700)
        practice.external_path(folder)
    sample.materialize(root)

    # The app never starts Git. Only the independent check needs an
    # installed Git and it receives a fresh environment of its own.
    env = {key: str(home) for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA",
                                     "XDG_CONFIG_HOME", "CFFIXED_USER_HOME", "TMPDIR", "TEMP", "TMP")}
    if WINDOWS:
        env.update(SYSTEMROOT=r"C:\Windows", WINDIR=r"C:\Windows",
                   PATH=r"C:\Windows\System32;C:\Windows",
                   WEBVIEW2_USER_DATA_FOLDER=str(home / "view"))
    else:
        env["PATH"] = "/usr/bin"
    return root, env


def run(root, env, role, proof):
    # Only commands with a known role reach the app. The location is
    # derived from a fresh sibling home, never a URL or renderer argument.
    home = root.parent / "home"
    if root.name != "checkout" or str(home) != env["HOME"]:
        raise ValueError("Wrong example owner.")
    result = subprocess.run([APP, role], cwd=home, env=env, input=proof,
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            timeout=None if role == "--practice" else 60)
    if result.returncode == 2 and not result.stdout:
        raise NativeRefusal("Practice sample rejected.")
    if result.returncode or len(result.stdout) > 1024 * 1024:
        raise ValueError("The practice reader did not finish.")
    return result.stdout


def issue(root, env):
    proof = run(root, env, "--issue", b"")
    if len(proof) != 32:
        raise ValueError("Missing practice proof.")
    return proof


def capture(root, env, expected):
    return json.loads(run(root, env, "--capture", expected))


def check(root, env, proof):
    sys.path.insert(0, str(HERE / "tests"))
    from verify import fingerprint
    import oracle

    before = fingerprint(root, fresh=True)
    report = json.loads(run(root, env, "--check", proof))
    if report.get("check") is not True or issue(root, env) != proof or fingerprint(root, fresh=True) != before:
        raise ValueError("Hidden practice check failed.")
    # Only this separate developer check invokes the trusted local CLI.
    git = practice.git_executable(os.environ.get("PATH", "") if WINDOWS else "/usr/bin")
    options = dict(env, PATH=str(git.parent) + os.pathsep + env["PATH"])
    stats = oracle.verify(root, options, git, report)
    if issue(root, env) != proof or fingerprint(root, fresh=True) != before:
        raise ValueError("Practice files changed.")
    print(json.dumps(dict(**stats, head=report["head"], unchanged=len(before), webview=True)))


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        raise SystemExit("Usage: ChangesPractice [--check]")
    root, env = setup()
    proof = issue(root, env)
    if len(sys.argv) == 2:
        check(root, env, proof)
    elif run(root, env, "--practice", proof):
        raise ValueError("Unexpected practice output.")


if __name__ == "__main__":
    if not WINDOWS:
        os.umask(0o077)
    try:
        main()
    except (Exception, KeyboardInterrupt):
        raise SystemExit("Cannot verify Changes Practice. Check the build and external practice location.") from None
