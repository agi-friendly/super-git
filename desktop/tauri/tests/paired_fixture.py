"""Issue one fresh, isolated two-profile Stage fixture. No launch or consent."""

import hashlib
import os
from pathlib import Path
import re
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import writer_lab


def _seal(base):
    # Match environment/pair.rs. Identity, including the seal's own inode,
    # survives each independent first-open append but not a copied profile.
    digest = hashlib.sha256(b"writer-pair.v1\0" + os.fsencode(base) + b"\0")
    for name in (".", "home", "xdg", "profile", "peer", "repos",
                 "repos/Atlas", "repos/Atlas/.git", "repos/Garden", "repos/Garden/.git",
                 "writer-v1", "profile-v1", "peer-v1", "pair-v1"):
        info = (base / name).lstat()
        digest.update(f"{info.st_dev}:{info.st_ino}:{int(info.st_birthtime)}\n".encode("ascii"))
    return digest.digest()


def _issue(path, mode, data):
    flags = os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_WRONLY
    with os.fdopen(os.open(path, flags, mode), "wb") as stream:
        stream.write(data())
        stream.flush()
        os.fsync(stream.fileno())


def prepare(root: Path, check=True) -> Path:
    if sys.platform != "darwin" or type(check) is not bool:
        raise ValueError("Expected a macOS Writer Lab test.")
    previous = os.umask(0o077)
    try:
        generated = writer_lab.prepare(root, fresh=True, check=check).parent
        prefix = "workspace-check-writer-paired-" if check else "local-writer-paired-"
        # Reserve the destination exclusively. Only this invocation's empty
        # directory may be replaced, before any profile has been opened.
        base = Path(tempfile.mkdtemp(prefix=prefix, dir=generated.parent))
        if not re.fullmatch(prefix + r"[a-z0-9_]{8}", base.name):
            raise ValueError("Unexpected fixture name.")
        device = generated.lstat().st_dev
        writer_lab.private(base, device)
        generated.rename(base)
        writer_lab.private(base, device)
        peer = base / "peer"
        peer.mkdir(mode=0o700)
        writer_lab.private(peer, device)
        _issue(base / "peer-v1", 0o600, lambda: f"{peer.lstat().st_ino}\n".encode("ascii"))
        # Losing all peer files must not make a renamed primary look like
        # an ordinary Writer Lab. Publish the pair seal last.
        marker = base / "writer-v1"
        if writer_lab.private_bytes(marker, 2) != b"1\n":
            raise ValueError("Expected a fresh Writer Lab.")
        with os.fdopen(os.open(marker, os.O_NOFOLLOW | os.O_WRONLY | os.O_NONBLOCK), "wb") as stream:
            stream.write(b"P\n")
            stream.flush()
            os.fsync(stream.fileno())
        _issue(base / "pair-v1", 0o400, lambda: _seal(base))
        fd = os.open(base, os.O_RDONLY | os.O_NOFOLLOW | os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
        return base / "profile"
    finally:
        os.umask(previous)
