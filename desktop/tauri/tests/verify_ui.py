"""Compare both native --check reports with Git on freshly generated Practice data.

Run python3 -I -B desktop/tauri/tests/verify_ui.py --report <captured-json>.
The report supplies no checkout locations or arguments to Git.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import practice


def verify(report):
    primary, secondary = report["primary"], report["secondary"]
    assert report["ok"] is primary["ok"] is secondary["ok"] is True
    assert primary["canceled"] is primary["literal"] is primary["simulatedIme"] is True
    assert len(primary["samples"]) == len(practice.SIZES) == 3
    assert secondary["repo"] == 1 and secondary["index"] == 5
    # One selected row offers Details and Files. A range must exclude both.
    assert secondary["actions"] == 7
    root = practice.dogfood_root()
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root, prefix="ui-oracle-") as directory:
        base = Path(directory)
        home = base / "home"
        home.mkdir()
        env = practice.isolated(home)
        executable = practice.git_executable(env["PATH"])
        for index, (name, count) in enumerate(practice.SIZES.items()):
            tree = base / name
            practice.history(tree, count, env)

            def git(*args):
                return subprocess.check_output([executable, *args], cwd=tree, env=env, timeout=90).decode().strip()

            sample = primary["samples"][index]
            rows = git("rev-list", "--topo-order", "--parents", "HEAD").splitlines()
            assert sample["repo"] == index and sample["total"] == len(rows) == count
            assert sample["head"] == rows[0].split()[0] == practice.HEADS[name]
            edge = sample["edge"]
            assert len(edge["parents"]) == 2 and edge["next"] in edge["parents"]
            assert [edge["sha"], *edge["parents"]] == rows[99].split()
            assert [edge["next"], *edge["nextParents"]] == rows[100].split()
            assert [sample["last"], *sample["lastParents"]] == rows[-1].split()
            assert sample["previousOffset"] == count - 200
            assert sample["previousTop"] == rows[-100].split()[0]
            boundary = sample["boundary"]
            assert [boundary["sha"], *boundary["parents"]] == rows[-201].split()
            assert boundary["selected"] == [rows[-201].split()[0], rows[-200].split()[0]]
            assert sample["selected"] == [sample["head"], edge["sha"]]
            assert sample["actions"] == 5
            assert sample["context"] == [rows[0].split()[0], rows[99].split()[0]]
            assert sample["first"] == sample["returnFirst"] and 0 < sample["first"] < 100
            assert sample["pixel"] == sample["returnPixel"] and 0 < sample["pixel"] < 30
            assert sample["topSha"] == rows[sample["first"]].split()[0]
            assert sample["queryIndex"] == 237 and sample["querySha"] == rows[237].split()[0]
            assert sample["remote"] == git("rev-parse", "refs/remotes/origin/main")
            assert sample["tag"] == git("rev-parse", "refs/tags/review-v1^{}") == sample["head"]
            all_rows = git("rev-list", "--topo-order", "--all").splitlines()
            window = sample["all"]
            assert window["total"] == len(all_rows) == count + 1
            assert window["tailRows"] == 1 and window["wheelRows"] == 101
            assert window["previousOffset"] == count - 100
            assert window["previousTop"] == all_rows[-101]
            assert window["last"] == window["selected"] == all_rows[-1]
            assert window["newest"] == all_rows[0] == sample["remote"]
            if index == 0:
                # The UI reports only the root, its neighbor and measured line
                # counts. Derive all arguments from this independent checkout.
                origin, = rows[-1].split()
                adjacent = rows[-2].split()[0]
                def numstat(sha):
                    return git("diff-tree", "--root", "--no-commit-id", "--no-renames",
                               "--no-ext-diff", "--no-textconv", "-r", "--numstat", sha, "--")

                added, removed, path = numstat(origin).split("\t")
                assert path == "map.txt" and not numstat(adjacent)
                assert primary["single"] == {"root": origin, "adjacent": adjacent,
                                             "added": int(added), "removed": int(removed)}
            if index == 1:
                assert secondary["head"] == sample["head"]
                assert secondary["selected"] == secondary["context"] == [rows[5].split()[0]]
            if count == 100000:
                multi = sample["multi"]
                # Verify each selected edge independently. A clean endpoint
                # comparison alone would also pass on two opposite edits.
                assert multi["selected"] == [rows[i].split()[0] for i in (99, 100)]
                for i in (99, 100):
                    commit, parent, *_ = rows[i].split()
                    assert not git("diff", "--name-only", "--no-ext-diff", "--no-textconv",
                                   "--no-renames", parent, commit, "--")
                assert multi["paths"] == 0 and multi["requests"] == 1 and multi["comparisons"] == 0
                assert multi["restored"] is True
                assert type(multi["gestureMs"]) is int and type(multi["readyMs"]) is int
                assert 0 <= multi["gestureMs"] <= multi["readyMs"]


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O so all assertions are checked.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--report", type=Path, required=True)
    verify(json.loads(parser.parse_args().report.read_bytes()))
    print("Both windows and all three Practice histories agree with Git.")
