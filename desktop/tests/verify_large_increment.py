"""Check an existing clone whose complete response exceeds the HTTPS limit."""

import json
from pathlib import Path
import sys

from fixture import git
from incremental_fixture import IncrementalServer
from verify_fetch import ATLAS, PAIR, check_updates, expected, snapshot
from verify_https import check_files
from verify_incremental import Trial


def check(output):
    output.mkdir(parents=True, exist_ok=False)
    root = output / "repos"
    with IncrementalServer(root, large=True) as server:
        trial = Trial(server)
        # The server can produce this response, but the client must retain
        # its 64 MiB limit. Content-Length can stop receipt before the body.
        trial.refuse("oversized initial pack", trial.review(False), (200, 200))
        oversized = server.transfers[-1]
        assert oversized["pack_bytes"] > 64 * 1024 * 1024 and not oversized["haves"]

        # Simulate an already current clone via file transport only. This
        # test setup is separate from all measured HTTPS fetch operations.
        before = snapshot(root)
        tips = expected(root, PAIR)
        git(root / ATLAS, "-c", "protocol.allow=never", "-c", "protocol.file.allow=always",
            "-c", "fetch.unpackLimit=1", "-c", "pack.writeReverseIndex=false",
            "fetch", "--quiet", "--atomic", "--no-tags", "--no-prune",
            "--no-recurse-submodules", "--no-write-fetch-head", "--no-auto-maintenance",
            "--refmap=", "--", str(root / "remotes/atlas.git"),
            "refs/heads/main:refs/remotes/origin/main", "refs/heads/review:refs/remotes/origin/review")
        check_updates(root, before, tips)

        # No desktop receipt exists yet. Only a fresh exact advertisement
        # and complete local history may establish these bases.
        bases = trial.publish("current clone", trial.review(False), "unchanged")
        server.advance()
        trial.publish("small addition", trial.review(True), "incremental", bases)
        small = trial.samples["small addition"]
        assert small["objects"] == 3 and small["new_commits"] == 1
        assert small["pack_bytes"] < 1024
        trial.publish("unchanged", trial.review(True), "unchanged")
        result = {"map_bytes": server.map_bytes, "refused_server_pack_bytes": oversized["pack_bytes"],
                  "samples": trial.samples}
    check_files(trial.markers, output)
    (output / "results.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/verify_large_increment.py <new-output-directory>")
    check(Path(sys.argv[1]).resolve())
