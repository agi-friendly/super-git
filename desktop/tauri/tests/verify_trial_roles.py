"""Verify the four packaged macOS launch gates before opening any profile."""

import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import fetch_practice
import practice
from selected_practice import SELECTED_APP
import writer_lab


def verify():
    # A malformed fixture or an unrelated broker failure would not prove
    # which role owns a launch. Require the exact pre-dispatch rejection.
    roles = {
        practice.APP: {"--organizer", "--manager-practice", "--practice"},
        SELECTED_APP: {"--selected-practice", "--manager-practice"},
        writer_lab.APP: {"--workspace-writer"},
        fetch_practice.APP: {"--fetch-practice"},
    }
    assert len({hashlib.sha256(app.read_bytes()).digest() for app in roles}) == 4
    modes = set.union(*roles.values())
    root = practice.dogfood_root()
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    refused = 0
    with tempfile.TemporaryDirectory(dir=root) as private:
        home = Path(private)
        unopened = home / "untouched"
        env = practice.isolated(home)
        for app, allowed in roles.items():
            for mode in sorted(modes - allowed):
                result = subprocess.run([app, "--check", mode, unopened], cwd=home, env=env,
                                        stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
                assert result.returncode == 1 and not result.stdout, (app, mode)
                assert result.stderr.strip() == b"This request is unavailable.", (app, mode)
                assert not unopened.exists()
                refused += 1
    print(f"Four distinct apps, {refused} wrong-role launches refused before profile creation.")


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__:
        raise SystemExit("Run on macOS without -O after building all four apps.")
    os.umask(0o077)
    verify()
