"""Compare the Practice-only release worker to real Git without using the GUI."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice
from selected_practice import SELECTED_APP, sample


def verify():
    qa = Checks(SELECTED_APP)
    root = qa.root / "organizer/v1/practice-check-selected/repos"
    root.mkdir(parents=True)
    tree = root / "Map 1k"
    practice.history(tree, 1000, qa.env)
    sample(tree, qa.env)
    # The committed viewer must not substitute staged or working content.
    path = "trails/coast.txt"
    (tree / path).write_bytes(b"staged only\n")
    qa.git(tree, "add", "--", path)
    (tree / path).write_bytes(b"disk only\n")
    checks = []
    refusals = []

    def worker(source, op, deny=None):
        with tempfile.TemporaryDirectory(dir=qa.root) as tmp:
            env = practice.isolated(tmp)
            env.pop("GIT_CONFIG_GLOBAL")
            env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
                       GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
            run = subprocess.run([qa.binary, "--worker"], input=json.dumps([source, op]).encode(),
                                 env=env, cwd=tmp, capture_output=True, timeout=50)
        if deny:
            assert not run.stderr or not qa.root.name.encode() in run.stderr
            if run.returncode:
                assert run.returncode == 1 and not run.stdout, deny
            else:
                response = json.loads(run.stdout)
                assert set(response) == {"Err"} and qa.root.name not in response["Err"], deny
            refusals.append(deny)
            return None
        assert not run.returncode and not run.stderr
        response = json.loads(run.stdout)
        assert set(response) == {"Ok"}, response.get("Err")
        return response["Ok"]

    with qa.protect(root, "selected checkout"):
        folder = {"Folder": str(tree)}
        member, = worker(folder, {"Family": {"boundary": str(root)}})
        source = {"Member": dict(id=7, checkout=member, boundary=str(root))}
        repo, = worker(source, "Catalog")
        identity = repo["identity"]
        request = dict(repo=7, scope="HEAD", offset=0, snapshot=None, mode="page")
        page = worker(source, {"Read": dict(identity=identity, request=request)})
        rows = qa.git(tree, "rev-list", "--topo-order", "--parents", "HEAD").splitlines()
        heads = [line.split()[0] for line in rows]
        anchor = dict(repo=7, identity=identity, scope="HEAD", snapshot=page["snapshot"],
                      branch=page["branch"], head=page["head"])

        def granted(i):
            return dict(anchor, selection=heads[i], offset=(i // 100) * 100)

        def read(positions, comparison=None, deny=None, location=source):
            return worker(location, {"Selected":dict(rows=positions, comparison=comparison)}, deny)

        def compare(indices, name, expected):
            positions = [granted(i) for i in indices]
            files = read(positions)["Files"]
            report = files["report"]
            assert "member_id" not in json.dumps(report) and "token" not in json.dumps(report)
            assert [c["commit"] for c in report["selected"]] == [heads[i] for i in indices]
            touched = set()
            for i, c in zip(indices, report["selected"]):
                parents = rows[i].split()[1:]
                assert c["parent"] == (parents[0] if parents else None)
                assert c["parent_count"] == len(parents) and c["source"] == 7
                base = [parents[0]] if parents else ["--root"]
                names = qa.git(tree, "diff-tree", "-r", "--no-commit-id", "--name-only", "-z",
                               "--no-renames", *base, heads[i], "--")
                touched.update(filter(None, names.split("\0")))
            assert sorted(touched) == sorted(item["label"] for item in report["rows"])
            row, = [r for r in report["rows"] if r["label"] == name]
            comparison = dict(row=row["id"], digest=files["digest"])
            result = read(positions, comparison)["Diff"]
            assert result["kind"] == expected
            assert "disk only" not in json.dumps(result) and "staged only" not in json.dumps(result)
            checks.append({"indices":indices, "mode":expected, "paths":len(touched)})
            return result

        undo = compare([0, 1], path, "accumulated")
        assert undo["no_net_changes"] and undo["text"] is None
        assert qa.git(tree, "diff", heads[2], heads[0], "--", path) == ""
        net = compare([1, 2], path, "accumulated")
        assert net["base"] == heads[3] and net["revision"] == heads[1]
        assert net["text"].rstrip("\n") == qa.git(tree, "diff", "--full-index", heads[3], heads[1], "--", path)
        rename = compare([4, 5], "Guide.txt", "separate")
        assert "rename to trails/Guide.txt" in rename["edges"][0]["text"]
        split = compare([2, 4], path, "separate")
        assert [c["commit"] for c in split["edges"]] == [heads[2], heads[4]]
        root_diff = compare([len(heads) - 2, len(heads) - 1], "map.txt", "accumulated")
        assert root_diff["base"] is None and "+journey" in root_diff["text"]
        seam = compare([2, 99, 100, 106, 200], path, "separate")
        assert len(seam["edges"]) == 1 and seam["edges"][0]["commit"] == heads[2]
        positions = [granted(0), granted(1)]
        digest = read(positions)["Files"]["digest"]
        read(positions, dict(row=0, digest=[b ^ 1 for b in digest]), "mismatched union")
        read(positions, dict(row=200, digest=digest), "row not issued")
        read(positions, location=folder, deny="unscoped folder")
        read(positions, location={"Member":dict(source["Member"], boundary=None)}, deny="workspace")
        read([granted(0)], deny="single")
        read([granted(0), granted(0)], deny="duplicate")
        read([granted(i) for i in range(33)], deny="commit limit")
        for key, val in (("repo", 0), ("scope", "ALL"), ("identity", "0"*64), ("snapshot", "0"*64),
                         ("offset", 100), ("selection", "f"*40)):
            read([granted(0), {**granted(1), key:val}], deny="different " + key)
    qa.git(tree, "config", "--local", "core.whitespace", "blank-at-eol")
    with qa.protect(root, "changed configuration"):
        read(positions, deny="changed checkout proof")
    print(json.dumps({"comparisons":checks, "refused":refusals, "unchanged":qa.unchanged}))


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use Python without -O and a selected-files-lab macOS release.")
    os.umask(0o077)
    verify()
