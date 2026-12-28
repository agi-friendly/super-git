"""Check the macOS selected-files-lab worker against Git, without launching a window."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice
from selected_practice import SELECTED_APP, sample


def verify(binary):
    qa = Checks(binary)
    root = qa.root / "organizer/v1/practice-check-follow"
    repos = root / "repos"
    repos.mkdir(parents=True)
    tree = repos / "Map 1k"
    practice.history(tree, 1000, qa.env)
    sample(tree, qa.env)
    path = "trails/coast.txt"
    (tree / path).write_bytes(b"Do not read the working tree\n")
    (root / practice.MARKER).write_text(json.dumps(dict(version=1, digest=practice.fingerprint(root))))
    denied = []
    counts = {}

    def worker(source, operation, refuse=None):
        with tempfile.TemporaryDirectory(dir=qa.root) as tmp:
            env = practice.isolated(tmp)
            env.pop("GIT_CONFIG_GLOBAL")
            env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
                       GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
            run = subprocess.run([qa.binary, "--worker"], input=json.dumps([source, operation]).encode(),
                                 env=env, cwd=tmp, capture_output=True, timeout=60)
        if run.returncode:
            assert refuse and run.returncode == 1 and not run.stdout, (refuse, run.returncode)
            reason = run.stderr.decode().strip()
        else:
            assert not run.stderr, refuse
            reply = json.loads(run.stdout)
            if not refuse:
                assert set(reply) == {"Ok"}, reply.get("Err")
                return reply["Ok"]
            assert set(reply) == {"Err"}, refuse
            reason = reply["Err"]
        assert 0 < len(reason) < 512 and qa.root.name not in reason and "fatal:" not in reason, refuse
        denied.append(refuse)

    def follow(rows, action="Files", refuse=None, *, source=None):
        return worker(source or manager, {"Follow": dict(rows=rows, action=action)}, refuse)

    def stats(files, parent=None):
        return {"Stats": dict(digest=files["digest"], parent=parent)}

    def diff(files, name):
        row, = [r for r in files["report"]["rows"] if r["label"] == name]
        return {"Diff": dict(digest=files["digest"], row=row["id"])}

    with qa.protect(root, "follow"):
        folder = {"Folder": str(tree)}
        checkout, = worker(folder, {"Family": {"boundary": str(repos)}})
        manager = {"Member": dict(id=7, checkout=checkout, boundary=str(repos))}
        edges = [line.split() for line in qa.git(tree, "rev-list", "--topo-order", "--parents", "HEAD").splitlines()]
        heads = [edge[0] for edge in edges]

        def anchor(source):
            repo = worker(source, "Catalog")[0]
            request = dict(repo=repo["id"], scope="HEAD", offset=0, snapshot=None, mode="page")
            page = worker(source, {"Read": dict(identity=repo["identity"], request=request)})
            assert page["head"] == heads[0]
            return dict(repo=repo["id"], identity=repo["identity"], scope="HEAD", offset=0,
                        selection=heads[0], snapshot=page["snapshot"], branch=page["branch"], head=page["head"])

        first = anchor(manager)

        def row(i):
            return dict(first, selection=heads[i], offset=(i // 100) * 100)

        def compare_counts(i):
            sha, *parents = edges[i]
            selection = [row(i)]
            files = follow(selection)["Files"]
            report = files["report"]
            commit, = report["selected"]
            assert commit["commit"] == sha and commit["parent_count"] == len(parents)
            assert all({"added", "removed", "token", "member_id"}.isdisjoint(r) for r in report["rows"])
            result = follow(selection, stats(files, 1 if len(parents) > 1 else None))["Stats"]
            assert result["commit"] == sha and result["parent"] == (parents or [None])[0]
            raw = qa.git(tree, "diff-tree", "-r", "--no-commit-id", "--numstat", "-z",
                         "--find-renames=100%", (parents or ["--root"])[0], sha, "--")
            fields = iter(filter(None, raw.split("\0")))
            expected = {}
            for field in fields:
                added, removed, label = field.split("\t", 2)
                # An exact rename has two independently selectable endpoints.
                names = [label] if label else [next(fields), next(fields)]
                for name in names:
                    expected[name] = (int(added), int(removed))
            assert [r["id"] for r in result["rows"]] == list(range(len(report["rows"])))
            actual = {report["rows"][r["id"]]["label"]: (r["added"], r["removed"]) for r in result["rows"]}
            assert actual == expected and len(actual) == len(result["rows"])
            counts[sha] = actual
            return files

        single = compare_counts(0)
        assert counts[heads[0]][path] == (1, 1)
        detail = follow([first], diff(single, path))["Diff"]
        assert detail["kind"] == "accumulated" and detail["selected"] == [heads[0]]
        assert detail["text"].rstrip("\n") == qa.git(tree, "diff", "--full-index", heads[1], heads[0], "--", path)
        compare_counts(5)
        assert counts[heads[5]] == {"Guide.txt": (0, 0), "trails/Guide.txt": (0, 0)}
        root_commit = compare_counts(len(heads) - 1)
        assert follow([row(len(heads) - 1)], diff(root_commit, "map.txt"))["Diff"]["base"] is None
        merge = next(i for i, edge in enumerate(edges) if len(edge) == 3)
        empty = compare_counts(merge)
        assert not empty["report"]["rows"]
        for ordinal in (None, 2):
            follow([row(merge)], stats(empty, ordinal), f"merge parent {ordinal}")

        pair = [first, row(1)]
        union = follow(pair)["Files"]
        assert [c["commit"] for c in union["report"]["selected"]] == heads[:2]
        assert len(union["report"]["rows"]) == 2
        for changed in union["report"]["rows"]:
            assert [c["selected"] for c in changed["changes"]] == [0, 1]
            assert {"added", "removed"}.isdisjoint(changed)
        undo = follow(pair, diff(union, path))["Diff"]
        assert undo["no_net_changes"] and undo["text"] is None
        assert not qa.git(tree, "diff", heads[2], heads[0], "--", path)
        split = [row(2), row(4)]
        skipped = follow(split)["Files"]
        assert [r["label"] for r in skipped["report"]["rows"]] == [path]
        edges_only = follow(split, diff(skipped, path))["Diff"]
        assert edges_only["kind"] == "separate"
        assert [c["commit"] for c in edges_only["edges"]] == [heads[2], heads[4]]
        follow(pair, stats(union), "multi counts")
        follow(pair, diff(single, path), "old comparison digest")
        follow([first], stats(union), "old statistics digest")
        follow([dict(first, offset=100)], refuse="wrong page")
        follow([dict(first, snapshot="0" * 64)], refuse="stale snapshot")
        follow([first, first], refuse="duplicate")
        follow([], refuse="empty selection")
        worker(manager, {"Selected": dict(rows=[first], comparison=None)}, "legacy single selection")

        # Use valid grants for this same checkout so a refusal cannot be
        # explained by a missing repository, a different ID or a stale page.
        standalone = {"Practice": str(root)}
        other = [anchor(standalone)]
        plain = follow(other, source=standalone)["Files"]
        assert follow(other, diff(plain, path), source=standalone)["Diff"] == detail
        follow(other, stats(plain), "standalone counts", source=standalone)
        follow([anchor(folder)], refuse="direct folder", source=folder)
        for name, boundary in [("workspace", None), ("outside", str(qa.root))]:
            source = {"Member": dict(manager["Member"], boundary=boundary)}
            follow([first], refuse=name, source=source)
            follow([first], stats(single), name + " counts", source=source)

    qa.git(tree, "config", "--local", "core.whitespace", "blank-at-eol")
    with qa.protect(root, "changed checkout"):
        follow([first], refuse="stale checkout")
        follow([first], diff(single, path), "stale checkout diff")
        follow([first], stats(single), "stale checkout counts")
    evidence = dict(binary=hashlib.sha256(qa.binary.read_bytes()).hexdigest(), counts=counts,
                    refused=denied, unchanged=qa.unchanged)
    (qa.root / "follow.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print(f"Verified single and reverted comparisons, {len(counts)} Git numstat cases and {len(denied)} refusals.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS with Python assertions and a selected-files-lab release.")
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=SELECTED_APP)
    verify(parser.parse_args().binary.resolve(strict=True))
