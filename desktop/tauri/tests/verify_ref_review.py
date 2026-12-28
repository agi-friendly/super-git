"""Compare the reference picker's local graph evidence with an offline Git history."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from verify_reader import fingerprint, practice


PROBE = r"""
const fs = require("node:fs");
const ts = require("typescript");
const {outputText} = ts.transpileModule(fs.readFileSync("src/ref_picker.ts", "utf8"), {
  compilerOptions: {target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None},
});
const evidence = require("node:vm").runInNewContext(outputText + "\nreferenceEvidence");
const cases = JSON.parse(fs.readFileSync(0, "utf8"));
process.stdout.write(JSON.stringify(cases.map(({rows, base, shallow, tips}) =>
  tips.map(evidence(rows, base, shallow)))));
"""


def verify():
    root = practice.dogfood_root()
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    run = Path(tempfile.mkdtemp(prefix="ref-review-oracle.", dir=root))
    home = run / "home"
    home.mkdir(mode=0o700)
    env = practice.isolated(home)
    env.update(GIT_AUTHOR_NAME="Walker", GIT_AUTHOR_EMAIL="walker@example.invalid",
               GIT_COMMITTER_NAME="Walker", GIT_COMMITTER_EMAIL="walker@example.invalid",
               GIT_AUTHOR_DATE="1000000000 +0000", GIT_COMMITTER_DATE="1000000000 +0000")
    exe = practice.git_executable(env["PATH"])
    repo = run / "Map 1k"
    practice.history(repo, 1_000, env)

    def git(*args, data="", settings=env):
        return subprocess.run([exe, *args], cwd=repo, env=settings, check=True, timeout=60,
                              capture_output=True, input=data.encode("utf-8")).stdout.decode("utf-8").strip()

    # The detached tip has the same tree as main, a much older timestamp and
    # an extra reverted commit. None of those properties proves ancestry.
    git("checkout", "--detach", "-q")
    path = repo / "map.txt"
    path.write_bytes(b"detour\n")
    git("commit", "-qam", "Detour")
    git("revert", "--no-edit", "HEAD")
    assert git("rev-parse", "HEAD^{tree}") == git("rev-parse", "main^{tree}")
    path.write_bytes(b"local edits\n")
    git("tag", "side", "HEAD")
    git("tag", "blob", "HEAD:map.txt")
    git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main")
    commits = git("rev-list", "--topo-order", "main").splitlines()
    git("update-ref", "--stdin", data="".join(
        f"create refs/heads/review/{i} {sha}\n" for i, sha in enumerate(commits[:125])))

    before = fingerprint(repo)
    detached, main, side, remote = git("rev-parse", "HEAD", "main", "refs/heads/side",
                                       "refs/remotes/origin/HEAD").splitlines()
    assert git("rev-parse", "--abbrev-ref", "HEAD") == "HEAD"
    assert git("status", "--porcelain") == "M map.txt"
    refs = {}
    for line in git("for-each-ref", "--format=%(refname) %(objecttype) %(objectname) %(*objectname)").splitlines():
        ref, kind, oid, *peeled = line.split()
        refs[ref] = peeled[0] if peeled else oid if kind == "commit" else None
    assert len(refs) > 100 and refs["refs/tags/review-v1"] == main
    assert refs["refs/tags/blob"] is None and refs["refs/tags/side"] == detached != side

    def relation(tip):
        if tip is None:
            return "No commit"
        result = subprocess.run([exe, "merge-base", "--is-ancestor", tip, detached],
                                cwd=repo, env=env, capture_output=True, timeout=60)
        assert result.returncode in (0, 1)
        if result.returncode == 1:
            return "Outside"
        return "Same tip" if tip == detached else "Ancestor"

    def graph(*roots, settings=env):
        lines = git("rev-list", "--topo-order", "--parents", *roots, settings=settings)
        return [dict(sha=parts[0], parents=parts[1:]) for parts in map(str.split, lines.splitlines())]

    cases, expected = [], []

    def check(rows, base, tips, labels, shallow=False):
        cases.append(dict(rows=rows, base=base, tips=tips, shallow=shallow))
        expected.append(labels)

    tips = list(refs.values())
    check(graph("HEAD", remote), detached, tips, list(map(relation, tips)))
    # Both edges from the merge on the last visible row are known. Its
    # grandparents and even a genuinely divergent tip still need evidence.
    page = graph(main)[:100]
    first, second = page[-1]["parents"]
    assert second == side and relation(first) == relation(side) == relation(commits[-1]) == "Ancestor"
    assert relation(remote) == "Outside"
    check(page, main, [main, first, side, commits[-1], remote],
          ["Same tip", "Ancestor", "Ancestor", "Unknown", "Unknown"])
    check(page, detached, [main, remote], ["Unknown", "Unknown"])
    check(page, None, [main], ["Unknown"])

    # A real shallow boundary looks like a root in Git's parent stream.
    boundary = home / "boundary"
    boundary.write_bytes((first + "\n").encode("ascii"))
    shallow = dict(env, GIT_SHALLOW_FILE=str(boundary))
    assert git("rev-parse", "--is-shallow-repository", settings=shallow) == "true"
    cut = graph(first, settings=shallow)
    assert cut == [dict(sha=first, parents=[])]
    check(cut, first, [first, commits[-1], remote], ["Same tip", "Unknown", "Unknown"], True)

    result = subprocess.run([shutil.which("node"), "-e", PROBE], cwd=HERE.parent / "web", env=env,
                            capture_output=True, input=json.dumps(cases), encoding="utf-8", timeout=60)
    assert result.returncode == 0, result.stderr
    assert json.loads(result.stdout) == expected
    assert fingerprint(repo) == before, "The synthetic checkout changed during review."
    print(json.dumps(dict(refs=len(refs), checks=sum(map(len, expected)), unchanged=len(before))))


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 1 or not shutil.which("node"):
        raise SystemExit("Use Python with assertions, Node and the locked web dependencies.")
    os.umask(0o077)
    verify()
