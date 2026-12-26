"""Make a second local HTTPS fetch visibly smaller than the first."""

import random

from fetch_fixture import MAIN, advance
from fixture import git
from https_fixture import Server
from morning_fixture import dated_git


class IncrementalServer(Server):
    def __init__(self, root, *, large=False):
        super().__init__(root)
        self.auto_advance = False
        self.map_bytes = (65 if large else 2) * 1024 * 1024
        self.aliases = {"alias.git": "atlas.git"}
        self.first_pack = True

    def prepare(self):
        if self.root.exists() and any(self.root.iterdir()):
            raise ValueError("Incremental fetch needs a new or empty fixture directory")
        super().prepare()

        # Add the large object after cloning so the first pack actually
        # carries it. Fixed pseudo-random bytes resist Git compression.
        remote = self.root / "remotes" / "atlas.git"
        parent = git(remote, "rev-parse", MAIN).decode().strip()
        payload = random.Random(42).randbytes(self.map_bytes)
        blob = dated_git(remote, 14, "Mira Park", "hash-object", "-w", "--stdin", data=payload)
        entries = git(remote, "ls-tree", "-z", parent)
        entries += f"100644 blob {blob}\tharbor-map.bin\0".encode()
        tree = dated_git(remote, 14, "Mira Park", "mktree", "-z", data=entries)
        tip = dated_git(remote, 14, "Mira Park", "commit-tree", tree, "-p", parent,
                        "-m", "Publish the offline harbor map")
        git(remote, "update-ref", MAIN, tip, parent)

    def advance(self):
        # Recheck ownership before writing the fixture between user approvals.
        if not (self.root / ".https-fixture.json").is_file():
            raise ValueError("Missing HTTPS fixture")
        super().prepare()
        return advance(self.root)

    def sent_pack(self, path):
        if path != "/atlas.git/git-upload-pack" or self.mode != "normal":
            return
        with self.lock:
            if not self.first_pack:
                return
            self.first_pack = False
            if self.auto_advance:
                self.advance()
