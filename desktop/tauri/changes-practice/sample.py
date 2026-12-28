"""A fresh, fixed Git checkout for the read-only Changes practice launcher."""

import hashlib
import os
from pathlib import Path
import stat
import struct
import zlib


CONFIG = (b"[core]\n\trepositoryformatversion = 0\n\tbare = false\n"
          b"\tfilemode = false\n\tautocrlf = false\n")
IDENTITY = b"Practice <practice@example.invalid> 1700000000 +0000"
MIDDLE = b"".join(f"keep {number}\n".encode() for number in range(1, 11))


def _index(blobs: dict[str, bytes]) -> bytes:
    data = bytearray(struct.pack(">4sII", b"DIRC", 2, len(blobs)))
    for path, oid in sorted(blobs.items()):
        name = path.encode()
        # A zero stat cache makes Git compare actual contents on every fresh host.
        entry = struct.pack(">10I20sH", 0, 0, 0, 0, 0, 0, 0o100644, 0, 0, 0, oid, len(name)) + name
        data.extend(entry)
        # v2's required NUL is part of each entry's own eight-byte alignment.
        data.extend(bytes(8 - len(entry) % 8))
    return bytes(data) + hashlib.sha1(data).digest()


def files() -> dict[str, bytes]:
    """Return every regular file, including Git metadata, under the fresh root."""
    head = {
        "before.txt": b"same contents\n",
        "binary.bin": b"\x00before\xff",
        "clean.txt": b"clean\n",
        "crlf.txt": b"line before\r\n",
        "delete.txt": b"delete me\n",
        "mixed.txt": b"A0\n" + MIDDLE + b"B0\n",
        "staged.txt": b"staged before\n",
        "unstaged.txt": b"unstaged before\n",
    }
    index = head.copy()
    index["after.txt"] = index.pop("before.txt")
    index["mixed.txt"] = b"A1\n" + MIDDLE + b"B0\n"
    index["staged.txt"] = b"staged after\n"
    checkout = index.copy()
    del checkout["delete.txt"]
    checkout.update({
        "binary.bin": b"\x00after\xff",
        "crlf.txt": b"line after\r\n",
        "mixed.txt": b"A2\n" + MIDDLE + b"B1\n",
        "unstaged.txt": b"unstaged after\n",
        "notes/한글 문서.txt": "새 문서\n".encode(),
    })

    # No Git process or template directory is involved in constructing the sample.
    def loose(kind: str, data: bytes) -> bytes:
        raw = f"{kind} {len(data)}\0".encode() + data
        oid = hashlib.sha1(raw).digest()
        checkout[f".git/objects/{oid.hex()[:2]}/{oid.hex()[2:]}"] = zlib.compress(raw)
        return oid

    tree = loose("tree", b"".join(
        b"100644 " + path.encode() + b"\0" + loose("blob", data)
        for path, data in sorted(head.items())
    ))
    commit = loose("commit", b"tree " + tree.hex().encode() + b"\nauthor " + IDENTITY +
                   b"\ncommitter " + IDENTITY + b"\n\nChanges practice\n")
    checkout[".git/HEAD"] = b"ref: refs/heads/main\n"
    checkout[".git/refs/heads/main"] = commit.hex().encode() + b"\n"
    checkout[".git/config"] = CONFIG
    checkout[".git/index"] = _index({path: loose("blob", data) for path, data in index.items()})
    return checkout


def materialize(root: Path) -> None:
    """Populate only the launcher's empty, private practice directory."""
    info = root.lstat()
    if (not stat.S_ISDIR(info.st_mode)
            or getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or (os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077))
            or any(root.iterdir())):
        raise ValueError("Changes practice needs a fresh private directory.")
    expected = files()
    # Exclusive creation catches an unexpected occupant instead of reusing it.
    folders = {folder for name in expected for folder in Path(name).parents if folder != Path(".")}
    for folder in sorted(folders, key=lambda path: len(path.parts)):
        (root / folder).mkdir(mode=0o700)
    for name, data in expected.items():
        with (root / name).open("xb") as output:
            output.write(data)
