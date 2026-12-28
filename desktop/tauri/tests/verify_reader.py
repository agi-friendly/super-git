"""Exercise the release binary's native reader against fresh, offline Git histories.

Run python3 -I -B desktop/tauri/tests/verify_reader.py --binary <release executable>.
Each probe is a fresh process. Window generation and UI tests run separately.
"""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import unicodedata

TAURI = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TAURI))
import practice


TAG = "refs/tags/review-v1"
REMOTE = "refs/remotes/origin/main"
HISTORIES = {"Map 1k": 1_000, "Harbor 10k": 10_000, "Routes 100k": 100_000}


def fingerprint(root):
    # Include the index, reflogs, loose and packed refs, objects and work files.
    # A path-denial check must not follow the very alias it is testing.
    result = {}

    def visit(path):
        info = path.lstat()
        key = path.relative_to(root).as_posix()
        if practice.redirected(info):
            value = os.readlink(path)
        elif stat.S_ISDIR(info.st_mode):
            value = "dir"
            for child in sorted(path.iterdir()):
                visit(child)
        else:
            assert stat.S_ISREG(info.st_mode), key
            digest = hashlib.sha256()
            with path.open("rb") as file:
                for chunk in iter(lambda: file.read(1024 * 1024), b""):
                    digest.update(chunk)
            value = digest.hexdigest()
        result[key] = (info.st_mode, info.st_ino, info.st_mtime_ns, value)

    visit(root)
    return result


def request(repo, scope="HEAD", offset=0, snapshot=None, mode="page", **extra):
    return dict(op="read", identity=repo["identity"],
                request=dict(repo=repo["id"], scope=scope, offset=offset,
                             snapshot=snapshot, mode=mode, **extra))


class Checks:
    def __init__(self, binary):
        self.binary = binary
        base = practice.dogfood_root()
        base.mkdir(exist_ok=True, parents=True)
        self.root = Path(tempfile.mkdtemp(prefix="reader-", dir=base))
        print(f"Private reader evidence: {self.root}", flush=True)
        self.home = self.root / "home"
        tmp = self.root / "tmp"
        self.home.mkdir()
        tmp.mkdir()
        self.env = practice.isolated(self.home)
        self.env.update(TMPDIR=str(tmp), TEMP=str(tmp), TMP=str(tmp),
                        SUPER_GIT_DOGFOOD_ROOT=str(self.root))
        self.cases = {}
        self.unchanged = {}
        self.gaps = []

    def git(self, tree, *args):
        return subprocess.check_output([practice.git_executable(self.env["PATH"]), *args], cwd=tree, env=self.env,
                                       timeout=60).decode("utf-8").rstrip("\n")

    @contextmanager
    def protect(self, root, label):
        before = fingerprint(root)
        try:
            yield
        finally:
            after = fingerprint(root)
            changed = [k for k in set(before) | set(after) if before.get(k) != after.get(k)]
            assert not changed, (label, changed[:8])
            self.unchanged[label] = dict(items=len(before), sha256=hashlib.sha256(
                json.dumps(before, sort_keys=True).encode()).hexdigest())

    def probe(self, label, path, body=None, *, demo=False, reject=False, settings=None):
        assert label not in self.cases, label
        payload = json.dumps({"op": "catalog"} if body is None else body).encode()
        args = [self.binary, "--probe", "--practice" if demo else "--folder", path]
        started = time.monotonic()
        proc = subprocess.run(args, env={**self.env, **(settings or {})}, cwd=self.home,
                              input=payload, capture_output=True, timeout=60)
        elapsed = int(1000 * (time.monotonic() - started))
        assert proc.returncode in (0, 1) and proc.stdout, (label, proc.returncode)
        reply = json.loads(proc.stdout)
        assert reply["ok"] is not reject, (label, reply.get("error"))
        if reject:
            error = reply["error"]
            assert isinstance(error, str) and 0 < len(error) < 512 and "data" not in reply, label
            assert all(part not in error for part in (self.root.name, "fatal:", "SG_SENTINEL")), label
        else:
            assert proc.returncode == 0 and "error" not in reply and "data" in reply, label
        self.cases[label] = {"rejected": reject, "process_ms": elapsed}
        return reply.get("data")


def lanes_before(edges, offset):
    lanes = []
    for sha, *parents in edges[:offset]:
        index = lanes.index(sha) if sha in lanes else len(lanes)
        lanes[index:index + 1] = [parent for parent in parents if parent not in lanes]
    return lanes


def check_page(repo, page, edges, offset, *, scope="HEAD", window=False):
    assert page["repo"] == repo["id"] and page["identity"] == repo["identity"]
    assert page["head"] == repo["head"] and page["branch"] == repo["branch"]
    assert page["scope"] == scope and page["offset"] == offset and page["snapshot"]
    assert page["shallow"] is False
    actual = [[row["sha"], *row["parents"]] for row in page["commits"]]
    assert actual == edges[offset:offset + 100], (repo["name"], scope, offset)
    if offset + 100 < len(edges):
        assert page["next"] == offset + 100
        assert [page["next_sha"], *page["next_parents"]] == edges[offset + 100]
    else:
        assert page["next"] is page["next_sha"] is page["next_parents"] is None
    if window:
        assert page["total"] == len(edges)
        assert page["lanes"] == lanes_before(edges, offset)


def history(qa, demo, repo):
    name = repo["name"]
    tree = demo / "repos" / name
    edges = [line.split() for line in qa.git(tree, "rev-list", "--topo-order", "--parents",
                                            "HEAD").splitlines()]
    assert len(edges) == len(set(e[0] for e in edges)) == HISTORIES[name]
    assert len(edges[99]) == 3, "The page boundary must exercise both parents"
    assert edges[99][2] == edges[100][0] and not lanes_before(edges, len(edges))
    assert repo["available"] and repo["head"] == edges[0][0] and repo["branch"] == "main"

    def read(label, **kwargs):
        return qa.probe(name + " " + label, demo, request(repo, **kwargs), demo=True)

    first = read("first")
    check_page(repo, first, edges, 0)
    assert "<script>" in first["commits"][7]["subject"]
    identity = qa.git(tree, "show", "-s", "--format=%an%x00%cn%x00%aI%x00%cI", "HEAD").split("\0")
    keys = ("author", "committer", "authored_at", "committed_at")
    assert [first["commits"][0][key] for key in keys] == identity
    refs = {ref["name"]: ref for ref in first["refs"]}
    actual = qa.git(tree, "for-each-ref", "--format=%(refname) %(objectname)").splitlines()
    assert len(refs) == len(first["refs"]) == len(actual)
    for line in actual:
        ref, oid = line.split()
        assert refs[ref]["object"] == oid and refs[ref]["tip"] == qa.git(tree, "rev-parse", ref + "^{}")
    assert refs[TAG]["tip"] == repo["head"] != refs[TAG]["object"]
    snap = first["snapshot"]
    for offset in (100, 200):
        page = read(f"page {offset}", offset=offset, snapshot=snap)
        check_page(repo, page, edges, offset)
        assert page["snapshot"] == snap
    subject = page["commits"][37]["subject"]
    assert "한글 검색" in unicodedata.normalize("NFC", subject)
    assert subject == qa.git(tree, "show", "-s", "--format=%s", edges[237][0])
    for mode, offset in (("oldest", len(edges) - 100), ("window", 100)):
        page = read(mode, offset=0 if mode == "oldest" else offset, mode=mode, snapshot=snap)
        check_page(repo, page, edges, offset, window=True)
        assert page["snapshot"] == snap

    # The remote-tracking tip is newer, while the annotated tag peels to HEAD.
    # Neither view changes the reported checkout tip or current branch.
    for scope in (TAG, REMOTE, "ALL"):
        page = read(scope, scope=scope)
        args = ["--all"] if scope == "ALL" else [scope]
        rows = qa.git(tree, "rev-list", "--topo-order", "--parents", "-n", "101", *args)
        check_page(repo, page, [line.split() for line in rows.splitlines()], 0, scope=scope)
        assert page["snapshot"] != snap
    print(f"{name}: Git topology, page edges, jumps and references verified.", flush=True)
    return snap


def invalid_requests(qa, demo, repos, snapshot):
    repo = repos[0]
    for label, body in {
        "unknown operation": {"op": "status"},
        "invalid grant": dict(request(repo), identity="not-registered"),
        "foreign grant": dict(request(repo), identity=repos[1]["identity"]),
        "foreign snapshot": request(repos[1], snapshot=snapshot, offset=100),
        "out of bounds": request(dict(repo, id=3)),
        "path argument": request(repo, path="."),
        "untrusted cursor": request(repo, cursor={"offset": 100}),
        "malformed ref": request(repo, scope="refs/heads/main\n"),
        "unknown action": request(repo, mode="status"),
        "unaligned": request(repo, offset=1, snapshot=snapshot),
        "out of range": request(repo, offset=200_000, snapshot=snapshot),
        "missing snapshot": request(repo, offset=100),
        "unsigned jump": request(repo, mode="oldest"),
        "fabricated snapshot": request(repo, offset=100, snapshot="a" * 64),
        "cross-scope snapshot": request(repo, scope="ALL", offset=100, snapshot=snapshot),
        "raw object as scope": request(repo, scope=repo["head"]),
        "revision expression": request(repo, scope="refs/heads/main~1"),
        "ambiguous short name": request(repo, scope="main"),
    }.items():
        qa.probe(label, demo, body, demo=True, reject=True)


def unavailable(qa, demo):
    # After a successful launch, one example can disappear. Do not fall back
    # to the first available tab or invalidate its independent neighbor.
    damaged = qa.root / "incomplete"
    shutil.copytree(demo, damaged)
    marker = damaged / practice.MARKER
    marker.rename(qa.root / "held-marker")
    with qa.protect(damaged, "missing marker"):
        qa.probe("missing marker", damaged, demo=True, reject=True)
    (qa.root / "held-marker").rename(marker)
    (damaged / "repos/Harbor 10k/.git").rename(qa.root / "held-admin")
    with qa.protect(damaged, "missing checkout"):
        first, missing, last = qa.probe("partial catalog", damaged, demo=True)
        assert first["available"] and last["available"]
        assert not missing["available"] and missing["reason"] and not missing["identity"]
        qa.probe("missing tab", damaged, request(missing), demo=True, reject=True)
        page = qa.probe("available peer", damaged, request(last), demo=True)
        assert page["repo"] == 2 and page["head"] == last["head"]


def drift(qa, source):
    # Only disposable copies change between calls. A digest of Git objects
    # alone cannot distinguish two local checkouts at the same path.
    tree = qa.root / "drift"
    shutil.copytree(source, tree)
    with qa.protect(tree, "initial grant"):
        repo, = qa.probe("original", tree)
        first = qa.probe("original HEAD", tree, request(repo))
        union = qa.probe("original ALL", tree, request(repo, scope="ALL"))

    qa.git(tree, "update-ref", REMOTE, first["head"])
    with qa.protect(tree, "moved remote"):
        old = request(repo, scope="ALL", offset=100, snapshot=union["snapshot"])
        qa.probe("moved remote in ALL", tree, old, reject=True)
        updated = qa.probe("updated ALL", tree, request(repo, scope="ALL"))
        assert updated["snapshot"] != union["snapshot"]

    follow = request(repo, offset=100, snapshot=first["snapshot"])
    boundary = qa.git(tree, "rev-parse", "HEAD~350")
    (tree / ".git/shallow").write_bytes((boundary + "\n").encode("ascii"))
    with qa.protect(tree, "shallow boundary"):
        qa.probe("changed depth", tree, follow, reject=True)
        shallow, = qa.probe("shallow grant", tree)
        limited = qa.probe("shallow history", tree, request(shallow))
        assert limited["shallow"] and limited["snapshot"] != first["snapshot"]

    qa.git(tree, "update-ref", "--no-deref", "HEAD", repo["head"])
    with qa.protect(tree, "detached"):
        qa.probe("same SHA branch change", tree,
                 request(shallow, offset=100, snapshot=limited["snapshot"]), reject=True)
        detached, = qa.probe("detached grant", tree)
        page = qa.probe("detached history", tree, request(detached))
        assert page["branch"] is None and page["head"] == repo["head"]
        assert page["commits"] == limited["commits"]

    held = qa.root / "former"
    tree.rename(held)
    shutil.copytree(held, tree)
    with qa.protect(tree, "same-path replacement"):
        qa.probe("foreign instance", tree, request(detached), reject=True)
        current, = qa.probe("replacement", tree)
        assert current["identity"] != detached["identity"] and current["head"] == detached["head"]
        qa.probe("fresh replacement grant", tree, request(current))

    with (tree / ".git/config").open("ab") as file:
        file.write(b"\n# new settings version\n")
    with qa.protect(tree, "configuration drift"):
        qa.probe("superseded config", tree, request(current), reject=True)
        fresh, = qa.probe("reopened config", tree)
        assert fresh["identity"] != current["identity"]


def boundaries(qa, source):
    base = qa.root / "boundaries"
    base.mkdir()
    tree = base / "exact"
    shutil.copytree(source, tree)
    unborn = base / "unborn"
    unborn.mkdir()
    qa.git(unborn, "init", "--initial-branch=main", "--template=", "-q")
    child = tree / "subfolder"
    child.mkdir()
    broken = tree / "broken"
    broken.mkdir()
    (broken / ".git").write_bytes(b"gitdir: missing-admin\n")
    pointer = base / "pointer"
    pointer.mkdir()
    (pointer / ".git").write_bytes(b"gitdir: ../exact/.git\n")
    family = base / "family"
    linked = base / "linked"
    shutil.copytree(source, family)
    qa.git(family, "worktree", "add", "-q", "--detach", str(linked))
    alternate = base / "alternate"
    shutil.copytree(source, alternate)
    (alternate / ".git/objects/info/alternates").write_bytes(b"../../../exact/.git/objects\n")
    unknown = base / "review"
    shutil.copytree(source, unknown)
    qa.git(unknown, "config", "--local", "custom.label", "SG_SENTINEL")
    with qa.protect(base, "folder boundaries"):
        row, = qa.probe("unborn", unborn)
        empty = qa.probe("unborn history", unborn, request(row))
        assert empty["head"] is None and empty["branch"] == "main"
        assert empty["commits"] == [] and empty["next"] is None
        for name, path in (("non-Git", base), ("child without marker", child),
                           ("broken gitfile", broken), ("foreign pointer", pointer),
                           ("review-only metadata", unknown), ("alternate objects", alternate),
                           ("linked member", linked), ("main with siblings", family)):
            qa.probe(name, path, reject=True)
        qa.probe("missing Git", tree, reject=True, settings={"PATH": str(qa.home)})
        qa.probe("exact root with nested folders", tree)

    try:
        (base / "alias").symlink_to(tree, target_is_directory=True)
    except OSError as error:
        # Creating Windows symlinks may require an opt-in the verifier must
        # not enable. Never turn that into a claim of reparse point coverage.
        if getattr(error, "winerror", None) != 1314:
            raise
        qa.gaps.append("Windows symlinks require additional privileges")
        return
    (qa.root / "alias-parent").symlink_to(base, target_is_directory=True)
    with qa.protect(tree, "parent aliases"):
        qa.probe("symlink root", base / "alias", reject=True)
        qa.probe("symlink ancestor", qa.root / "alias-parent/exact", reject=True)
    tags = tree / ".git/refs/tags"
    tags.rename(base / "outside-tags")
    tags.symlink_to(base / "outside-tags", target_is_directory=True)
    with qa.protect(base, "redirected tags"):
        qa.probe("symlink ref storage", tree, reject=True)


def offline(qa, source):
    tree = qa.root / "offline"
    shutil.copytree(source, tree)
    (tree / "map.txt").write_bytes(b"staged\n")
    qa.git(tree, "add", "map.txt")
    (tree / "map.txt").write_bytes(b"unstaged\n")
    (tree / ".gitattributes").write_bytes(b"*.txt filter=proof\n")
    with qa.protect(tree, "staged and unstaged"):
        repo, = qa.probe("dirty grant", tree)
        expected = qa.probe("dirty log", tree, request(repo))
        assert not {"changes", "status", "path", "git_dir"}.intersection(expected)
    trace = qa.home / "unwanted.trace"
    env = dict(GIT_TRACE=str(trace), GIT_TRACE2_EVENT=str(trace),
               GIT_DIR=str(qa.home / "missing"), GIT_WORK_TREE=str(qa.home),
               GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="core.bare", GIT_CONFIG_VALUE_0="true")
    # Markers are relative to the synthetic checkout. The test is about an
    # actual child process, not whether the output looks like a normal log.
    config = (b'[filter "proof"]\n clean = echo SG_SENTINEL >> driver-ran\n'
              b'smudge = echo SG_SENTINEL >> driver-ran\n')
    (qa.home / ".gitconfig").write_bytes(config)
    with qa.protect(tree, "ambient overrides"):
        assert qa.probe("ambient trace and driver", tree, request(repo), settings=env) == expected
        assert not trace.exists() and not (qa.home / "driver-ran").exists()
    with (tree / ".git/config").open("ab") as file:
        file.write(config)
    with qa.protect(tree, "local driver"):
        qa.probe("unsupported local driver", tree, reject=True)
        assert not (qa.home / "driver-ran").exists()


def run(qa):
    command = [sys.executable, "-I", "-B", TAURI / "practice.py", "--fresh", "--setup-only"]
    demo = Path(subprocess.check_output(command, cwd=qa.home, env=qa.env,
                                        timeout=240).decode("utf-8").rstrip("\r\n"))
    assert demo.parent == qa.root / "demos" and demo.is_dir()
    with qa.protect(demo, "Practice"):
        repos = qa.probe("practice catalog", demo, demo=True)
        assert [repo["name"] for repo in repos] == list(HISTORIES)
        assert [repo["id"] for repo in repos] == [0, 1, 2]
        assert len({repo["identity"] for repo in repos}) == 3
        snaps = [history(qa, demo, repo) for repo in repos]
        invalid_requests(qa, demo, repos, snaps[0])
    source = demo / "repos/Map 1k"
    unavailable(qa, demo)
    drift(qa, source)
    boundaries(qa, source)
    offline(qa, source)
    refused = sum(result["rejected"] for result in qa.cases.values())
    report = dict(executable_sha256=hashlib.sha256(qa.binary.read_bytes()).hexdigest(),
                  git=qa.git(qa.home, "--version"), cases=qa.cases, unchanged=qa.unchanged,
                  unverified=qa.gaps)
    (qa.root / "reader.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"{len(qa.cases)} native probes including {refused} refusals, "
          f"{len(qa.unchanged)} unchanged snapshots. Unverified: {qa.gaps}")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O so all assertions are checked.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    args = parser.parse_args()
    run(Checks(args.binary.resolve(strict=True)))
