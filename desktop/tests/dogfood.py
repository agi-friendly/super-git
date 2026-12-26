"""Choose external, private locations for disposable Git repositories and QA."""

import os
from pathlib import Path
import secrets
import stat
import sys
from typing import Optional


def checkout_for(module: Path) -> Optional[Path]:
    # Only a checkout-local build may inherit its ignored path preference.
    # A copied app must never read an unrelated neighboring target folder.
    folder = module.resolve().parent
    if folder.parts[-2:] == ("desktop", "tests"):
        return folder.parents[1]
    if folder.parts[-5:] == ("target", "Super Git Discovery.app", "Contents", "Resources", "Trial"):
        checkout = folder.parents[4]
    elif folder.parts[-3:] == ("target", "ui-tests", "Trial"):
        checkout = folder.parents[2]
    else:
        return None
    return checkout if (checkout / "desktop/tests/dogfood.py").is_file() else None


CHECKOUT = checkout_for(Path(__file__))
OVERRIDE = CHECKOUT / "target/dogfood-root.txt" if CHECKOUT else None


def metadata(path):
    # A dangling link or an inaccessible marker cannot mean "safe to create".
    try:
        return path.lstat()
    except FileNotFoundError:
        return None
    except OSError as error:
        raise SystemExit(f"Cannot inspect {path}: {error.strerror}") from error


def external_path(path: Path) -> Path:
    """Check every existing ancestor, including Git files used by linked worktrees."""
    path = Path(path)
    text = str(path)
    if (path.anchor != "/" or path == Path("/") or ".." in path.parts
            or text.strip() != text or not text.isprintable()):
        raise SystemExit("Choose an absolute external directory without '..' or control characters.")
    if CHECKOUT and path.is_relative_to(CHECKOUT):
        raise SystemExit("Choose an external directory outside this development checkout.")
    for folder in (*reversed(path.parents), path):
        if folder.name.lower() in (".git", ".idea"):
            raise SystemExit(f"Git and IDE metadata cannot host a demo: {folder}")
        info = metadata(folder)
        if info is None:
            continue
        if stat.S_ISLNK(info.st_mode) or not stat.S_ISDIR(info.st_mode):
            raise SystemExit(f"Expected a real directory without symbolic links: {folder}")
        if metadata(folder / ".git") or metadata(folder / ".idea"):
            raise SystemExit(f"Choose a path outside Git checkouts and IDE projects: {folder}")
        if (metadata(folder / "HEAD") and metadata(folder / "objects")
                and (metadata(folder / "refs") or metadata(folder / "packed-refs"))):
            raise SystemExit(f"Choose a path outside bare Git repositories: {folder}")
    return path


def dogfood_root() -> Path:
    """An invalid explicit setting is an error, never a reason to try another location."""
    if "SUPER_GIT_DOGFOOD_ROOT" in os.environ:
        return external_path(Path(os.environ["SUPER_GIT_DOGFOOD_ROOT"]))
    if OVERRIDE and OVERRIDE.parent.is_symlink():
        raise SystemExit("The checkout's target directory must not be a symbolic link.")
    info = metadata(OVERRIDE) if OVERRIDE else None
    if info is not None:
        if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > 16384:
            raise SystemExit("Expected a regular, private dogfood-root.txt file.")
        try:
            lines = OVERRIDE.read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeError) as error:
            raise SystemExit("Cannot read the UTF-8 dogfood-root.txt file.") from error
        if len(lines) != 1:
            raise SystemExit("Expected exactly one absolute directory in dogfood-root.txt.")
        return external_path(Path(lines[0]))
    if sys.platform == "darwin":
        return external_path(Path.home() / "Library/Application Support/Super Git Discovery/Dogfood")
    return external_path(Path.home() / ".local/share/super-git-discovery/dogfood")


def fixture_path(arg: str) -> Path:
    """Resolve existing demo inputs and new fixture destinations the same way."""
    root = dogfood_root()
    arg = os.fspath(arg)
    path = Path(arg)
    if not path.is_absolute():
        if path.parts[:1] == ("target",):
            path = Path(*path.parts[1:])
        if not path.parts or not arg.strip() or arg.startswith(("-", "~")):
            raise SystemExit("Choose a non-empty QA subdirectory or an absolute external path.")
        path = root / "qa" / path
    path = external_path(path)
    print(f"Super Git fixture directory: {path}", file=sys.stderr)
    return path


def qa_path(arg: Optional[str], label: str) -> Path:
    """Leave creation to the runner's exclusive mkdir so a concurrent run cannot overwrite it."""
    if arg is None:
        if not label or Path(label).name != label or label in (".", ".."):
            raise SystemExit("Expected a simple QA run name.")
        arg = f"{label}.{secrets.token_hex(6)}"
    path = fixture_path(arg)
    if metadata(path) is not None:
        raise SystemExit(f"Output already exists. Choose a new QA directory: {path}")
    return path


def qa_output() -> Path:
    # Verification produces private session and evidence files.
    os.umask(0o077)
    script = Path(sys.argv[0])
    if not __debug__ or len(sys.argv) > 2:
        raise SystemExit(f"Usage: python3 -B desktop/tests/{script.name} [new-output-directory]")
    return qa_path(sys.argv[1] if len(sys.argv) == 2 else None, script.stem)


if __name__ == "__main__":
    if len(sys.argv) > 2:
        raise SystemExit("Usage: python3 -B desktop/tests/dogfood.py [absolute-directory]")
    print(dogfood_root() if len(sys.argv) == 1 else external_path(Path(sys.argv[1])))
