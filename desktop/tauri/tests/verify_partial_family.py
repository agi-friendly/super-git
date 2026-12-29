"""Run only the synthetic partial-family reader and metadata tests on macOS.

Use python3 -IB tests/verify_partial_family.py with SUPER_GIT_DOGFOOD_ROOT
set to a private external directory, cached locked dependencies and the
standard Tauri web assets already built. No app, profile or picker is opened.
"""

import hashlib
import json
import os
from pathlib import Path
import selectors
import signal
import subprocess
import sys
import tempfile
import time

TAURI = Path(__file__).resolve().parents[1]
REPO = TAURI.parents[1]
sys.path.insert(0, str(TAURI))
import practice
import writer_lab


READER = "git::log::primary_page::partial::tests::"
MODEL = "reader::guard::workspace::partial_model::"
# Minimum successful pages and explicit refusals per reader case.
CASES = {
    "main_and_linked": (6, 0),
    "return_requires_review": (1, 2),
    "stale_and_cancel": (1, 5),
    "shared_faults": (0, 6),
    "selected_faults": (0, 6),
}
METADATA = (
    "selected_main_and_healthy_sibling_remain_metadata_only",
    "reappearance_and_moved_replacement_require_new_observation",
    "selected_unverified_is_fatal_and_supplemental_alias_is_never_followed",
    "admin_roster_and_config_changes_invalidate_snapshot",
)
LIMIT = 120
PREFIX = b"Partial family: "


def isolated(folder):
    folder.mkdir(mode=0o700)
    home, xdg, scratch = (folder / name for name in ("home", "xdg", "tmp"))
    for path in (home, xdg, scratch):
        path.mkdir(mode=0o700)
    return dict(PATH="/usr/bin:/bin", LC_ALL="C", HOME=str(home), CFFIXED_USER_HOME=str(home),
                XDG_CONFIG_HOME=str(xdg), TMPDIR=str(scratch), TMP=str(scratch), TEMP=str(scratch),
                GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_SYSTEM=os.devnull,
                GIT_ATTR_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0",
                GIT_NO_LAZY_FETCH="1", GIT_NO_REPLACE_OBJECTS="1", GIT_ALLOW_PROTOCOL="")


def test_binary(folder, *, core):
    env = isolated(folder)
    # Only the build needs the installed toolchain and offline caches.
    # In particular, a supplied TAURI_CONFIG cannot change the test role.
    env.update(PATH=os.environ["PATH"], CARGO_NET_OFFLINE="true", RUSTUP_AUTO_INSTALL="0",
               CARGO_HOME=os.environ.get("CARGO_HOME") or str(Path.home() / ".cargo"),
               RUSTUP_HOME=os.environ.get("RUSTUP_HOME") or str(Path.home() / ".rustup"))
    for key in ("CARGO_TARGET_DIR", "CARGO_BUILD_JOBS", "CARGO_INCREMENTAL", "RUSTUP_TOOLCHAIN",
                "DEVELOPER_DIR", "SDKROOT", "MACOSX_DEPLOYMENT_TARGET"):
        if key in os.environ:
            env[key] = os.environ[key]
    if not core and "CARGO_BUILD_BUILD_DIR" in os.environ:
        env["CARGO_BUILD_BUILD_DIR"] = os.environ["CARGO_BUILD_BUILD_DIR"]
    command = ["cargo", "test", "--offline", "--locked", "--release"]
    if core:
        command.extend(["-p", "super-git-core", "--features", "primary-logs", "--lib"])
    command.extend(["--no-run", "--message-format=json"])
    build = subprocess.run(command, cwd=REPO if core else TAURI, env=env, stdin=subprocess.DEVNULL,
                           stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True)
    source = REPO / "crates/super-git-core/src/lib.rs" if core else TAURI / "src/main.rs"
    artifact, = [record for record in map(json.loads, build.stdout.splitlines())
                 if record.get("reason") == "compiler-artifact" and record.get("executable")
                 and record["profile"]["test"] and record["target"]["src_path"] == str(source)]
    assert artifact["target"]["kind"] == (["lib"] if core else ["bin"])
    assert artifact["features"] == (["primary-logs"] if core else [])
    binary = Path(artifact["executable"])
    assert binary.is_absolute() and binary.is_file() and not binary.is_symlink()
    return binary


def execute(binary, case, folder):
    command = [binary, "--exact", case, "--nocapture", "--test-threads=1"]
    env = isolated(folder)
    output, errors = bytearray(), bytearray()
    deadline = time.monotonic() + LIMIT
    with subprocess.Popen(command, cwd=folder, env=env, start_new_session=True,
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child:
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(child.stdout, selectors.EVENT_READ, output)
                selector.register(child.stderr, selectors.EVENT_READ, errors)
                while selector.get_map():
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        raise TimeoutError
                    for key, _ in selector.select(remaining):
                        chunk = os.read(key.fd, 8192)
                        if not chunk:
                            selector.unregister(key.fd)
                        key.data.extend(chunk)
                        assert len(key.data) <= 64 * 1024
            child.wait(timeout=max(0, deadline - time.monotonic()))
            if time.monotonic() > deadline:
                raise TimeoutError
        except BaseException:
            # Stop this case's isolated group while its leader is still
            # unreaped. A child holding an output pipe cannot extend the cap.
            if child.returncode is None:
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            raise
    assert child.returncode == 0
    lines = output.splitlines()
    assert b"running 1 test" in lines and f"test {case} ... ok".encode() in lines
    summary, = [line for line in lines if line.startswith(b"test result:")]
    assert summary.startswith(b"test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;")
    return [bytes(line[len(PREFIX):]) for line in errors.splitlines() if line.startswith(PREFIX)]


def counters(case, messages):
    # Reconstruct the fixed counters only. Do not copy stderr, test failures,
    # Cargo paths or unrecognized fields into the shareable evidence.
    message, = messages
    assert len(message) <= 1024 and message.lstrip().startswith(b"{")
    fields = json.loads(message, object_pairs_hook=list)
    values = dict(fields)
    keys = ("git", "pages", "rows", "refusals", "warnings")
    assert len(fields) == len(values) and set(values) == {"case", "unchanged", *keys}
    assert values["case"] == case and values["unchanged"] is True
    assert all(type(values[k]) is int and 0 <= values[k] < 2**31 for k in keys)
    pages, refusals = CASES[case]
    assert values["refusals"] >= refusals
    if pages:
        assert values["pages"] >= pages and values["git"] > 0 and values["rows"] > 0
    else:
        assert values["pages"] == values["rows"] == 0
    if case == "main_and_linked":
        assert (values["pages"], values["rows"], values["warnings"], values["refusals"]) == (6, 420, 11, 0)
    return {key: values[key] for key in (*keys, "unchanged")}


def digest(binary):
    result = hashlib.sha256()
    with binary.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def verify(run):
    report = dict(status="running", seconds_per_case=LIMIT, test_binary_sha256={}, reader={}, metadata=[])

    def save():
        pending = run / "evidence.tmp"
        with pending.open("x", encoding="ascii") as stream:
            json.dump(report, stream, indent=2, sort_keys=True)
            stream.write("\n")
        pending.replace(run / "evidence.json")

    try:
        for label, prefix, names in (("reader", READER, CASES), ("metadata", MODEL, METADATA)):
            report["phase"] = "build_" + label
            save()
            binary = test_binary(run / report["phase"], core=label == "reader")
            report["test_binary_sha256"][label] = digest(binary)
            for case in names:
                report["phase"] = case
                save()
                messages = execute(binary, prefix + case, run / case)
                if label == "reader":
                    report["reader"][case] = counters(case, messages)
                else:
                    assert not messages
                    report["metadata"].append(case)
        report.pop("phase")
        report["status"] = "passed"
    except (TimeoutError, subprocess.TimeoutExpired):
        report["status"] = "timeout"
    except (Exception, KeyboardInterrupt):
        report["status"] = "failed"
    save()
    print(json.dumps(report, sort_keys=True))
    return report["status"] == "passed"


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__ or len(sys.argv) != 1 or not os.getenv("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use macOS with assertions, an explicit private external root and no arguments.")
    os.umask(0o077)
    try:
        root = practice.dogfood_root()
        writer_lab.prepare_root(root)
        run = Path(tempfile.mkdtemp(prefix="partial-family-", dir=root))
        print(f"Private evidence: {run.name}/evidence.json", flush=True)
        passed = verify(run)
    except (Exception, SystemExit, KeyboardInterrupt):
        raise SystemExit("Cannot prepare or save the private partial-family check.") from None
    sys.exit(0 if passed else 1)
