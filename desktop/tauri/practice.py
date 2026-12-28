"""Create or verify private, standalone Git histories for the read-only app."""

import argparse
import hashlib
from itertools import islice
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "tests"))
import dogfood

SIZES = {"Map 1k": 1_000, "Harbor 10k": 10_000, "Routes 100k": 100_000}
HEADS = {
    "Map 1k": "f47942f0d2e597549611eefa2accb3b69471cf6c",
    "Harbor 10k": "ec0203ca615240d9f4dbce20fa481b35f68e027c",
    "Routes 100k": "b69435efe9927b535cd0f20eb30a73faa81ead39",
}
PROFILE = "tauri-log-v1"
MARKER = ".super-git-log-v1.json"
WINDOWS = os.name == "nt"
APP = HERE / "target/release" / (
    "super-git-log.exe" if WINDOWS else "bundle/macos/Super Git Log.app/Contents/MacOS/super-git-log"
)


def redirected(info):
    attributes = getattr(info, "st_file_attributes", 0)
    return stat.S_ISLNK(info.st_mode) or attributes & (
        stat.FILE_ATTRIBUTE_REPARSE_POINT | stat.FILE_ATTRIBUTE_OFFLINE
    )


def reserved_name(path):
    # pathlib's Windows reserved-name API was removed in Python 3.15.
    # Keep the same check on supported older Python versions.
    isreserved = getattr(os.path, "isreserved", None)
    return isreserved(path.name) if isreserved is not None else path.is_reserved()


def external_path(path):
    """The original resolver accepts Unix absolute paths only."""
    if not WINDOWS:
        return dogfood.external_path(path)
    path = Path(path)
    if (not path.is_absolute() or len(path.drive) != 2 or not path.name
            or not str(path).isprintable() or path.is_relative_to(HERE.parents[1])):
        raise ValueError("Choose an absolute local directory outside the development checkout.")
    # A mapped network drive can also look like an ordinary drive letter.
    import ctypes
    if ctypes.windll.kernel32.GetDriveTypeW(path.anchor) != 3:  # DRIVE_FIXED
        raise ValueError("Choose a fixed local disk for Practice.")
    for folder in (*reversed(path.parents), path):
        if folder.name and (folder.name.endswith((" ", ".")) or ":" in folder.name
                            or reserved_name(folder) or folder.name.lower() in (".git", ".idea")):
            raise ValueError("Unsupported practice path.")
        info = dogfood.metadata(folder)
        if info is None:
            continue
        if redirected(info) or not stat.S_ISDIR(info.st_mode):
            raise ValueError("Practice requires directories without links or reparse points.")
        if (dogfood.metadata(folder / ".git") or dogfood.metadata(folder / ".idea")
                or (dogfood.metadata(folder / "HEAD") and dogfood.metadata(folder / "objects")
                    and (dogfood.metadata(folder / "refs") or dogfood.metadata(folder / "packed-refs")))):
            raise ValueError("Choose a directory outside Git repositories and IDE projects.")
    return path


def dogfood_root():
    if not WINDOWS:
        return dogfood.dogfood_root()
    if "SUPER_GIT_DOGFOOD_ROOT" in os.environ:
        return external_path(Path(os.environ["SUPER_GIT_DOGFOOD_ROOT"]))
    preference = HERE.parents[1] / "target/dogfood-root.txt"
    target = dogfood.metadata(preference.parent)
    if target and redirected(target):
        raise ValueError("Invalid preference directory.")
    info = dogfood.metadata(preference)
    if info:
        if redirected(info) or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > 16384:
            raise ValueError("Invalid dogfood-root.txt.")
        lines = preference.read_text(encoding="utf-8").splitlines()
        if len(lines) != 1:
            raise ValueError("Expected one absolute directory in dogfood-root.txt.")
        return external_path(Path(lines[0]))
    return external_path(Path.home() / "AppData/Local/Super Git Log/Dogfood")


def git_executable(search_path):
    # Match worker.rs even before the app starts. Passing a safe PATH to
    # subprocess alone does not control Windows executable lookup.
    if WINDOWS:
        trusted = {
            fr"C:\Program Files{suffix}\Git\{folder}": None
            for suffix in ("", " (x86)") for folder in ("cmd", "bin")
        }
    else:
        trusted = {
            "/opt/homebrew/bin": "/opt/homebrew/Cellar/git",
            "/usr/local/bin": "/usr/local/Cellar/git",
            "/usr/bin": "/usr/bin",
            "/Library/Developer/CommandLineTools/usr/bin": "/Library/Developer/CommandLineTools/usr/bin",
        }
    for entry in search_path.split(os.pathsep):
        for folder, root in trusted.items():
            if os.path.normcase(entry) != os.path.normcase(folder):
                continue
            executable = Path(folder) / ("git.exe" if WINDOWS else "git")
            try:
                resolved = executable.resolve(strict=True)
            except (OSError, RuntimeError):
                continue
            valid = resolved == executable if WINDOWS else resolved.is_relative_to(root)
            if valid and resolved.is_file() and os.access(resolved, os.X_OK):
                return executable
    raise ValueError("Git was not found in a supported installation directory on PATH.")


def isolated(home):
    env = {k: os.environ[k] for k in ("SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT")
           if k in os.environ}
    env["PATH"] = str(git_executable(os.environ.get("PATH", "")).parent)
    for key in ("HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME",
                "CFFIXED_USER_HOME", "TMPDIR", "TEMP", "TMP"):
        env[key] = str(home)
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_ATTR_NOSYSTEM="1",
               GIT_ALLOW_PROTOCOL="", GIT_NO_LAZY_FETCH="1", GIT_TERMINAL_PROMPT="0",
               GIT_OPTIONAL_LOCKS="0")
    return env


def history(tree, count, env):
    executable = git_executable(env["PATH"])
    tree.mkdir(mode=0o700)

    def git(*args, data=b""):
        return subprocess.run([executable, *args], cwd=tree, env=env, input=data, check=True,
                              stdout=subprocess.PIPE, timeout=120).stdout

    git("init", "-q", "--initial-branch=main", "--object-format=sha1", "--template=")
    stream = bytearray()
    for i in range(1, count + 2):
        # Keep a merge across the page boundary, plus one commit visible
        # only in All / origin/main. No remote URL or network is needed.
        side = i % 200 == 100
        merge = i % 200 == 101
        ref = "refs/heads/side" if side else "refs/heads/main"
        if i > count:
            ref = "refs/remotes/origin/main"
        parent = i - (3 if side else 2 if merge else 1)
        stamp = 1700000000 + i * 10 - (2_000_000 if i == 499 else 0)
        subject = f"Adjust the west shore route {i % 107}"
        if i == count - 7:
            subject = "Show <script>alert(1)</script> & <b>landmarks</b> as text"
        elif i == count - 237:
            subject = "한글 검색 · Riverside guide"
        elif i > count:
            subject = "Remote preview · Extend the footpath"
        message = f"[{i:06d}] {tree.name} · {subject}\n".encode()
        stream.extend((
            f"commit {ref}\nmark :{i}\n"
            f"author Author {i % 7} <author@example.invalid> {stamp - 1} +0900\n"
            f"committer Builder <build@example.invalid> {stamp} +0000\n"
            f"data {len(message)}\n"
        ).encode() + message)
        if parent:
            stream.extend(f"from :{parent}\n".encode())
        if merge:
            stream.extend(f"merge :{i - 1}\n".encode())
        if i == 1:
            stream.extend(b"M 100644 inline map.txt\ndata 8\njourney\n")
        stream.extend(b"\n")
    tag = b"First route review\n"
    stream.extend((
        f"tag review-v1\nfrom :{count}\ntagger Builder <build@example.invalid> 1702000000 +0000\n"
        f"data {len(tag)}\n"
    ).encode() + tag + b"\ndone\n")
    git("-c", "gc.auto=0", "-c", "maintenance.auto=false", "fast-import", "--quiet", "--done",
        data=stream)
    git("read-tree", "-m", "-u", "HEAD")
    expected = HEADS[tree.name].encode()
    heads = git("rev-parse", "HEAD", "refs/tags/review-v1^{}", "refs/remotes/origin/main^").splitlines()
    if heads != [expected] * 3 or int(git("rev-list", "--count", "HEAD")) != count:
        raise ValueError("Incomplete synthetic history.")


def fingerprint(root):
    # Verify the entire immutable profile before running Git again. A
    # replacement admin directory with byte-identical files is still new.
    digest = hashlib.sha256()
    remaining = 128 * 1024 * 1024
    items = 0

    def visit(path):
        nonlocal remaining, items
        info = path.lstat()
        items += 1
        if (items > 4096 or len(path.relative_to(root).parts) > 24 or redirected(info)
                or info.st_dev != root_device or (not WINDOWS and info.st_uid != os.getuid())):
            raise ValueError("Unexpected object in practice data.")
        record = [path.relative_to(root).as_posix(), info.st_dev, info.st_ino, info.st_mode]
        if stat.S_ISDIR(info.st_mode):
            digest.update(json.dumps(record).encode())
            for child in sorted(islice(path.iterdir(), 4097)):
                if child != root / MARKER:
                    visit(child)
        elif stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and info.st_size <= remaining:
            remaining -= info.st_size
            digest.update(json.dumps(record + [info.st_size]).encode())
            with path.open("rb") as stream:
                for block in iter(lambda: stream.read(1024 * 1024), b""):
                    digest.update(block)
        else:
            raise ValueError("Unexpected link, special or oversized file in practice data.")

    root_device = root.lstat().st_dev
    visit(root)
    return digest.hexdigest()


def prepare(base, fresh):
    fixed = base / PROFILE
    new = fresh or dogfood.metadata(fixed) is None
    if fresh:
        root = Path(tempfile.mkdtemp(prefix=PROFILE + "-", dir=base))
    else:
        root = external_path(fixed)
        if new:
            root.mkdir(mode=0o700)
    if not WINDOWS and (root.stat().st_uid != os.getuid() or root.stat().st_mode & 0o077):
        raise ValueError("Practice requires a private profile owned by this account.")

    marker = root / MARKER
    if new:
        print("Preparing three local practice histories...", file=sys.stderr, flush=True)
        repos = root / "repos"
        repos.mkdir(mode=0o700)
        with tempfile.TemporaryDirectory(dir=base) as home:
            for name, count in SIZES.items():
                history(repos / name, count, isolated(home))
        with marker.open("x", encoding="utf-8") as stream:
            json.dump({"version": 1, "digest": fingerprint(root)}, stream)
            stream.write("\n")
    else:
        info = marker.lstat()
        if (redirected(info) or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or info.st_size > 512 or (not WINDOWS and info.st_uid != os.getuid())):
            raise ValueError("Unsafe practice marker.")
        saved = json.loads(marker.read_bytes())
        if saved != {"version": 1, "digest": fingerprint(root)}:
            raise ValueError("Practice data changed.")
    return root


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--fresh", action="store_true", help="Create a separate, unique practice profile")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="Run the app's hidden verification")
    mode.add_argument("--setup-only", action="store_true", help="Print the verified profile path without launching")
    args = parser.parse_args()
    if not args.setup_only and (not APP.is_file() or not os.access(APP, os.X_OK)):
        raise ValueError("Build the release app before running Practice.")
    git_executable(os.environ.get("PATH", ""))
    base = external_path(dogfood_root() / "demos")
    base.mkdir(mode=0o700, parents=True, exist_ok=True)
    root = prepare(base, args.fresh)
    if args.setup_only:
        sys.stdout.buffer.write((str(root) + "\n").encode("utf-8"))
        return 0
    flags = ["--check"] if args.check else []
    with tempfile.TemporaryDirectory(dir=base) as home:
        return subprocess.run([APP, *flags, "--practice", root], cwd=home, env=isolated(home)).returncode


if __name__ == "__main__":
    os.umask(0o077)
    try:
        raise SystemExit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        raise SystemExit(f"Cannot open Practice. {exc} Existing data kept. Use --fresh for a new profile.") from None
