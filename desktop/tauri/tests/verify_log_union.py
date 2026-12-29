"""Compare the ordinary packaged multi-commit reader with independent Git edges.

Use python3 -IB tests/verify_log_union.py from desktop/tauri. Only fixture
setup writes Git data. No window, clipboard, network or user profile is needed.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from time import perf_counter_ns

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, practice, request
from selected_practice import sample
from verify_single_files import reject_protocol
from verify_staged_boundary import worker


COAST = "trails/coast.txt"
MERGE_REF = "refs/heads/two-parents"
GAP = "Selected commits are not one contiguous first-parent chain."
MERGE = "A merge is selected. Each comparison uses parent 1."
AMBIGUOUS = "Path history is ambiguous. Showing individual selected comparisons."


def example(qa, tree):
    practice.history(tree, 1000, qa.env)
    sample(tree, qa.env)
    # Keep the undo pair at the top of HEAD. A separate branch lets us
    # compare a merge to a selected direct parent and test cross-scope rows.
    base = qa.git(tree, "rev-parse", "HEAD")
    qa.env.update(GIT_AUTHOR_DATE="1751000000 +0000", GIT_COMMITTER_DATE="1751000000 +0000")

    def commit(title, *parents):
        (tree / COAST).write_bytes(title.encode() + b"\n")
        qa.git(tree, "add", "--", COAST)
        links = [arg for parent in parents for arg in ("-p", parent)]
        return qa.git(tree, "-c", "user.name=Builder", "-c", "user.email=read@example.invalid",
                      "commit-tree", qa.git(tree, "write-tree"), *links, "-m", title)

    left = commit("West", base)
    right = commit("East", base)
    merge = commit("Merged trail", left, right)
    qa.git(tree, "update-ref", MERGE_REF, merge)
    (tree / COAST).write_bytes(b"Index-only\n")
    qa.git(tree, "add", "--", COAST)
    (tree / COAST).write_bytes(b"Disk-only\n")
    (tree / "Not committed.txt").write_bytes(b"Untracked\n")
    return merge, left, right


def git_oracle(qa, tree):
    executable = practice.git_executable(qa.env["PATH"])
    empty = subprocess.check_output([executable, "hash-object", "-t", "tree", "--stdin"],
                                    input=b"", cwd=tree, env=qa.env, timeout=30).decode().strip()
    graph = qa.git(tree, "rev-list", "--parents", "HEAD", MERGE_REF)
    parents = {sha: links for sha, *links in (line.split() for line in graph.splitlines())}

    def diff(parent, sha, *options):
        # Read bytes so neither CRLF nor a missing final newline is
        # transformed by Python on Windows.
        return subprocess.check_output(
            [executable, "--literal-pathspecs", "-c", "core.quotePath=true", "diff",
             "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", "--full-index",
             "--src-prefix=a/", "--dst-prefix=b/", "--diff-algorithm=myers",
             *options, parent or empty, sha, "--"], cwd=tree, env=qa.env, timeout=30)

    def paths(sha):
        raw = diff(next(iter(parents[sha]), None), sha, "--name-status", "-z")
        assert not raw or raw.endswith(b"\0")
        fields = raw[:-1].decode().split("\0") if raw else []
        assert len(fields) % 2 == 0
        return zip(fields[::2], fields[1::2])

    def patch(parent, sha, path):
        # Use Git's independent diff frontend on the selected exact path.
        data = subprocess.check_output(
            [executable, "--literal-pathspecs", "-c", "core.quotePath=true", "diff",
             "--no-ext-diff", "--no-textconv", "--no-renames", "--no-color", "--full-index",
             "--src-prefix=a/", "--dst-prefix=b/", "--diff-algorithm=myers",
             "--unified=3", parent or empty, sha, "--", path], cwd=tree, env=qa.env, timeout=30)
        return data.decode() if data else None

    return parents, paths, patch


def anchor(page, sha):
    assert sha in [commit["sha"] for commit in page["commits"]]
    row = {k: page[k] for k in ("repo", "identity", "scope", "snapshot", "offset", "head", "branch")}
    return dict(row, selection=sha)


def operation(rows, action="Files"):
    return {"Union": dict(rows=rows, action=action)}


def verify(binary):
    qa = Checks(binary)
    tree = qa.root / "Map 1k"
    merge, left, right = example(qa, tree)
    folder = {"Folder": str(tree)}
    cases, refusals, timings = [], [], []

    def read(source, rows, action="Files"):
        start = perf_counter_ns()
        reply = worker(qa, source, operation(rows, action))
        elapsed = (perf_counter_ns() - start) // 1000
        kind = "Files" if action == "Files" else "Diff"
        assert set(reply) == {"Ok"} and set(reply["Ok"]) == {kind}, (kind, reply.get("Err"))
        timings.append(dict(kind=kind, rows=len(rows), worker_us=elapsed))
        return reply["Ok"][kind]

    def refuse(label, source, rows, action="Files"):
        reply = worker(qa, source, operation(rows, action))
        assert set(reply) == {"Err"}, label
        assert 0 < len(reply["Err"]) < 512 and not any(
            word in reply["Err"] for word in (qa.root.name, "fatal:", "SG_SENTINEL")), label
        refusals.append(label)

    def member():
        checkout, = worker(qa, folder, {"Family": {"boundary": None}})["Ok"]
        source = {"Member": dict(id=7, checkout=checkout, boundary=None)}
        page = worker(qa, source, {"Read": dict(identity=checkout["identity"],
                      request=dict(repo=7, scope="HEAD", offset=0, mode="page", snapshot=None))})["Ok"]
        assert page["identity"] == checkout["identity"] and page["head"] == heads[0]
        return source, [anchor(page, sha) for sha in heads[:2]]

    def union(source, rows):
        files = read(source, rows)
        digest = files["digest"]
        assert len(digest) == 32 and all(type(b) is int and 0 <= b < 256 for b in digest)
        # Union keys come from each selected first-parent edge individually,
        # never from a range walk, final diff or the current index.
        repo = rows[0]["repo"]
        selected, changes = [], {}
        kinds = {"M": "modified", "T": "type_changed", "A": "added", "D": "deleted"}
        for i, row in enumerate(rows):
            sha = row["selection"]
            links = parents[sha]
            selected.append(dict(source=repo, commit=sha, parent=links[0] if links else None,
                                 parent_number=1 if links else None, parent_count=len(links)))
            for status, name in paths(sha):
                changes.setdefault(name, []).append(dict(selected=i, kind=kinds[status], counterpart=None))
        expected = [dict(source=repo, id=i, label=name, parts=name.split("/"), changes=changes[name])
                    for i, name in enumerate(sorted(changes))]
        # Exact equality also excludes line counts, raw tokens and absolute paths.
        assert files["report"] == dict(selected=selected, rows=expected, sources=[
            dict(source=repo, name=tree.name, path=rows[0]["scope"])]), [row["selection"] for row in rows]
        return files

    def compare(label, source, rows, name, *, chain=None, reason=None):
        assert (chain is None) != (reason is None)
        files = union(source, rows)
        matching, = [row for row in files["report"]["rows"] if row["label"] == name]
        action = {"Diff": dict(row=matching["id"], digest=files["digest"])}
        result = read(source, rows, action)
        if chain:
            assert sorted(chain) == sorted(row["selection"] for row in rows)
            assert all(parents[sha] == [prior] for prior, sha in zip(chain, chain[1:]))
            base = next(iter(parents[chain[0]]), None)
            text = patch(base, chain[-1], name)
            assert result == dict(kind="accumulated", base=base, revision=chain[-1], selected=chain,
                                  no_net_changes=text is None, text=text), label
        else:
            edges = []
            for change in matching["changes"]:
                commit = files["report"]["selected"][change["selected"]]
                text = patch(commit["parent"], commit["commit"], name)
                assert text, label
                edges.append(dict(commit=commit["commit"], parent=commit["parent"], text=text))
            assert result == dict(kind="separate", reason=reason, edges=edges), label
        cases.append(dict(name=label, mode=result["kind"], selected=len(rows),
                          paths=len(files["report"]["rows"]), touches=len(matching["changes"]),
                          no_net_changes=result.get("no_net_changes")))
        return files

    with qa.protect(tree, "selected history"):
        parents, paths, patch = git_oracle(qa, tree)
        heads = qa.git(tree, "rev-list", "--topo-order", "HEAD").splitlines()
        assert len(heads) == 1007 and parents[merge] == [left, right]
        repo, = qa.probe("catalog", tree)
        first = qa.probe("first", tree, request(repo))
        pages = {0: first}
        for offset in (100, 1000):
            pages[offset] = qa.probe(f"page {offset}", tree, request(
                repo, offset=offset, mode="window", snapshot=first["snapshot"]))
        named = qa.probe("merge branch", tree, request(repo, scope=MERGE_REF))

        def select(*indices):
            return [anchor(pages[i // 100 * 100], heads[i]) for i in indices]

        pair = select(0, 1)
        undo = compare("reverted", folder, pair, COAST, chain=[heads[1], heads[0]])
        assert cases[-1]["no_net_changes"] and cases[-1]["touches"] == cases[-1]["paths"] == 2
        note, = [r["label"] for r in undo["report"]["rows"] if r["label"] != COAST]
        compare("added then removed", folder, pair, note, chain=[heads[1], heads[0]])
        assert cases[-1]["no_net_changes"]
        compare("linear", folder, select(1, 2), COAST, chain=[heads[2], heads[1]])
        assert not cases[-1]["no_net_changes"]
        compare("root", folder, select(1005, 1006), "map.txt", chain=[heads[-1], heads[-2]])
        compare("move endpoints", folder, select(4, 5), "Guide.txt", reason=AMBIGUOUS)
        compare("gap", folder, select(2, 4), COAST, reason=GAP)
        assert cases[-1]["paths"] == 1 and cases[-1]["touches"] == 2
        compare("page seam", folder, select(1, 99, 100), COAST, reason=GAP)
        compare("adjacent merge", folder, [anchor(named, sha) for sha in (merge, left)], COAST, reason=MERGE)
        compare("fork", folder, [anchor(named, sha) for sha in (left, right)], COAST, reason=GAP)
        assert len(union(folder, select(*range(32)))["report"]["selected"]) == 32
        source, member_pair = member()
        compare("registered", source, member_pair, COAST, chain=[heads[1], heads[0]])

        digest = undo["digest"]
        refuse("modified digest", folder, pair, {"Diff": dict(row=0, digest=[v ^ 1 for v in digest])})
        refuse("other selection", folder, select(1, 2), {"Diff": dict(row=0, digest=digest)})
        refuse("reordered selection", folder, list(reversed(pair)), {"Diff": dict(row=0, digest=digest)})
        refuse("row beyond union", folder, pair, {"Diff": dict(row=2, digest=digest)})
        for label, bad in (("one", pair[:1]), ("duplicate", [pair[0]] * 2),
                           ("over limit", select(*range(33))), ("different source", [pair[0], member_pair[1]]),
                           ("different scope", [pair[0], anchor(named, heads[1])])):
            refuse(label, folder, bad)
        for key, value in (("identity", "b" * 64), ("branch", "missing"), ("snapshot", "a" * 64),
                           ("offset", 100), ("selection", heads[-1]), ("repo", 0)):
            refuse("wrong " + key, source, [member_pair[0], dict(member_pair[1], **{key: value})])

        bounded = {"Member": dict(source["Member"], boundary=str(tree.parent))}
        reject_protocol(qa, bounded, operation(member_pair))
        refusals.append("bounded member")
        for label, op in [
            ("practice selection", {"Selected": dict(rows=member_pair, comparison=None)}),
            ("practice follow", {"Follow": dict(rows=member_pair, action="Files")}),
            ("multi statistics", operation(member_pair, {"Stats": dict(digest=digest, parent=None)})),
            ("arbitrary path", operation(member_pair, {"Diff": dict(row=0, digest=digest, path=COAST)})),
        ]:
            reject_protocol(qa, source, op)
            refusals.append(label)

    # A replacement can share the entire object graph and still be a new checkout.
    previous = tree.rename(qa.root / "Previous")
    shutil.copytree(previous, tree)
    with qa.protect(previous, "original"), qa.protect(tree, "replacement"):
        fresh, fresh_rows = member()
        assert fresh_rows[0]["identity"] != member_pair[0]["identity"]
        union(fresh, fresh_rows)
        refuse("replaced standalone", folder, pair)
        refuse("replaced member", source, member_pair)

    result = dict(binary=hashlib.sha256(binary.read_bytes()).hexdigest(), platform=sys.platform,
                  cases=cases, timings=timings, refused=refusals, unchanged=qa.unchanged)
    (qa.root / "log-union.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {len(cases)} union comparisons, {len(refusals)} refusals and unchanged Git fixtures.")


if __name__ == "__main__":
    if not __debug__ or sys.platform not in ("darwin", "win32"):
        raise SystemExit("Use macOS or Windows and enable assertions.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
