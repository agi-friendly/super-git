"""Verify the primary-only packaged worker on newly generated examples, without a GUI."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from verify_reader import fingerprint, practice
import primary_logs as fixture


def query(expected=None, offset=0, oldest=False):
    return {"Primary": dict(expected=expected, offset=offset, oldest=oldest)}


def offline(home):
    env = practice.isolated(home)
    env.pop("GIT_CONFIG_GLOBAL")
    env.update(PATH="/usr/bin", LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
               GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
    return env


def oracle(profile, heads):
    # Even the independent oracle must not hand the damaged family to Git.
    # Use only a fresh copy of the generated objects and a detached tip.
    bare = Path(tempfile.mkdtemp(prefix="oracle-", dir=profile.parent / "home"))
    shutil.copytree(profile.parent / "repos/Atlas/.git/objects", bare / "objects")
    (bare / "refs").mkdir()
    (bare / "HEAD").write_bytes((fixture.HEAD + "\n").encode("ascii"))
    (bare / "config").write_bytes(b"[core]\nbare = true\n")

    def git(*args):
        proc = subprocess.run(["/usr/bin/git", *args], cwd=bare, env=offline(bare.parent),
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=45)
        assert proc.returncode == 0 and not proc.stderr, "Git oracle failed"
        return proc.stdout.decode("utf-8").splitlines()

    edges = [line.split() for line in git("rev-list", "--topo-order", "--parents", "HEAD", "--")]
    assert len(set(heads)) == len(edges) == 1000 and [row[0] for row in edges] == heads
    details = git("log", "--no-patch", "--no-decorate", "--no-notes", "--no-show-signature",
                  "--format=%H%x00%an%x00%cn%x00%aI%x00%cI%x00%cs%x00%ct%x00%s", "HEAD", "--")
    by_sha = {}
    for line in details:
        sha, author, committer, authored, committed, date, timestamp, subject = line.split("\0")
        by_sha[sha] = dict(sha=sha, author=author, committer=committer, authored_at=authored,
                           committed_at=committed, date=date, timestamp=int(timestamp), subject=subject)
    assert len(by_sha) == len(heads)
    return [dict(by_sha[sha], parents=parents) for sha, *parents in edges]


def check_page(page, rows, offset, oldest=False):
    end = offset + 100
    seam = rows[end] if end < len(rows) else None
    assert page == dict(offset=offset, total=len(rows) if oldest else None, commits=rows[offset:end],
                        next=end if seam else None, next_sha=seam and seam["sha"],
                        next_parents=seam and seam["parents"]), ("Git page mismatch", offset)


def check_error(reason):
    assert isinstance(reason, str) and 0 < len(reason) < 256
    assert not re.search(r"[/\\\r\n]|[0-9a-f]{40}|fatal:|SG_SENTINEL|Atlas|practice-check-", reason)


class Example:
    def __init__(self):
        self.profile, self.seal = fixture.prepare(check=True, fresh=True)
        self.sample = self.profile.parent
        self.tree = self.sample / "repos/Atlas"
        self.admin = self.tree / ".git"
        self.link = self.admin / "worktrees/absent"
        self.saved = self.sample / "quarantine"
        self.missing = self.tree.parent / "absent"
        assert self.sample.name.startswith("practice-check-") and not os.path.lexists(self.missing)
        assert (self.link / "gitdir").read_bytes() == os.fsencode(self.missing / ".git") + b"\n"

    def worker(self, operation, *, source=None, binary=fixture.APP, mode="--worker",
               reject=False, deny=False, scratch=None):
        # Never infer success from a crash or a protocol error. Only a decoded
        # Err proves the primary reader rejected a syntactically valid request.
        if scratch is None:
            scratch = Path(tempfile.mkdtemp(prefix="sg-history-", dir=self.sample / "home"))
        body = [source or {"Folder": str(self.tree)}, operation]
        proc = subprocess.run([binary, mode], cwd=scratch, env=offline(scratch),
                              input=json.dumps(body).encode(), capture_output=True, timeout=45)
        assert not any(scratch.iterdir()), "Leftover worker scratch files"
        if reject:
            assert proc.returncode == 1 and not proc.stdout and proc.stderr
            check_error(proc.stderr.decode().rstrip("\n"))
            return
        assert proc.returncode == 0 and not proc.stderr, "Worker protocol failed"
        response = json.loads(proc.stdout)
        if deny:
            assert set(response) == {"Err"}, "Unexpected authority"
            check_error(response["Err"])
            return response["Err"]
        assert set(response) == {"Ok"}
        return response["Ok"]

    def state(self):
        # This no-follow comparison also covers the quarantined checkout,
        # admin, reflogs, refs, index, working files and the empty profile.
        return {name: fingerprint(self.sample / name)
                for name in ("repos", "quarantine", "profile", "examples.sha256", "heads.txt")}


def verify(standard):
    example = Example()
    heads = fixture.verify(example.profile, example.seal)
    before = example.state()
    rows = oracle(example.profile, heads)
    first = example.worker(query())
    grant = first["grant"]
    assert grant["path"] == str(example.tree) and grant["git_dir"] == str(example.admin)
    assert grant["name"] == "Atlas" and grant["warnings"] == ["absent"]
    assert grant["branch"] == "main" and grant["head"] == heads[0]
    assert grant["refs"] == sorted(heads[:2])
    assert all(grant[key] for key in ("family", "instance", "member_id", "proof"))
    check_page(first["page"], rows, 0)
    for offset in range(100, len(rows), 100):
        reply = example.worker(query(grant, offset))
        assert reply["grant"] == grant
        check_page(reply["page"], rows, offset)
    oldest = example.worker(query(grant, oldest=True))
    assert oldest["grant"] == grant
    check_page(oldest["page"], rows, 900, oldest=True)
    assert example.worker(query(grant)) == first

    refusals = []

    def refuse(label, sample, operation, *, reject=False, **kwargs):
        assert label not in refusals
        try:
            sample.worker(operation, reject=reject, deny=not reject, **kwargs)
        except AssertionError as error:
            raise AssertionError(label) from error
        refusals.append(label)

    for label, request in (
        ("unbound-page", query(offset=100)), ("unbound-oldest", query(oldest=True)),
        ("non-page", query(grant, 1)), ("past-end", query(grant, 1000)),
        ("over-limit", query(grant, 200000)), ("oldest-offset", query(grant, 100, True)),
    ):
        refuse(label, example, request)
    for key, value in (
        ("head", heads[1]), ("branch", "absent"), ("warnings", []), ("refs", []),
        ("path", str(example.missing)), ("git_dir", str(example.link)),
        *((key, grant[key] + "0") for key in ("member_id", "instance", "family", "proof")),
    ):
        refuse("grant-" + key, example, query(dict(grant, **{key: value}), 100))

    for label, operation in (
        ("catalog", "Catalog"), ("family", {"Family": {"boundary": None}}),
        ("tracking", "ReviewFamily"), ("overview", "Overview"),
        ("scan", {"Scan": dict(prior=None, expected=None)}),
        ("changes", {"Changes": {"request": {"kind": "list"}}}),
        ("fetch", {"FetchReview": {"others": []}}),
        ("preview", {"Preview": dict(request=dict(snapshot="x", rows=[0], version="staged"), message=None)}),
        ("read", {"Read": dict(identity=grant["proof"], request=dict(
            repo=0, scope="HEAD", snapshot=None, offset=0, mode="page"))}),
        ("extra-scope", {"Primary": dict(query()["Primary"], scope="All")}),
    ):
        refuse(label, example, operation, reject=True)
    refuse("practice-source", example, query(), source={"Practice": str(example.sample)}, reject=True)
    for mode in ("--worktree-reader", "--family-observer"):
        refuse(mode, example, query(), mode=mode, reject=True)
    refuse("outside", example, query(), source={"Folder": str(example.saved / "absent")})
    refuse("missing", example, query(), source={"Folder": str(example.missing)})
    scratch = Path(tempfile.mkdtemp(prefix="sg-history-", dir=example.sample))
    refuse("unbound-scratch", example, query(), scratch=scratch)
    if standard:
        assert not standard.samefile(fixture.APP)
        full = {"Family": {"boundary": None}}
        reason = example.worker(full, binary=standard, deny=True)
        assert reason == "Cannot verify the selected checkout, linked worktree records or Git settings."
        refusals.append("ordinary-family")
        # Restore the *separate synthetic control* only. A complete family
        # must still work through the original path, never the limited role.
        healthy = Example()
        (healthy.saved / "absent").rename(healthy.missing)
        prior = healthy.state()
        family = healthy.worker(full, binary=standard)
        assert len(family) == 2 and sorted(row["main"] for row in family) == [False, True]
        assert {row["branch"] for row in family} == {"main", "absent"}
        refuse("healthy-is-not-a-missing-sibling", healthy, query())
        assert healthy.state() == prior
        refuse("ordinary-role", example, query(), binary=standard, reject=True)
    assert before == example.state() and fixture.verify(example.profile, example.seal) == heads

    # Recreate an independent sealed example for each drift condition. A prior
    # refusal, mismatched profile or stale grant must not mask another case.
    def drift(label, change, *, valid_fresh=False):
        sample = Example()
        initial = sample.worker(query())
        check_page(initial["page"], rows, 0)
        assert initial["grant"] != grant
        change(sample)
        state = sample.state()
        refuse(label, sample, query(initial["grant"], 100))
        if valid_fresh:
            fresh = sample.worker(query())
            assert fresh["grant"]["proof"] != initial["grant"]["proof"]
            check_page(fresh["page"], rows, 0)
        else:
            refuse(label + "-new", sample, query())
        assert state == sample.state(), label

    def replace(sample):
        original = sample.tree.rename(sample.saved / "Atlas")
        shutil.copytree(original, sample.tree, symlinks=True)
        assert not original.samefile(sample.tree)

    def alias(sample):
        original = sample.tree.rename(sample.saved / "Atlas")
        sample.tree.symlink_to(original, target_is_directory=True)

    def append_config(sample, data):
        with (sample.admin / "config").open("ab") as out:
            out.write(data)

    def damaged_pack(sample):
        pack, = (sample.admin / "objects/pack").glob("*.pack")
        original = pack.rename(sample.saved / pack.name)
        pack.write_bytes(b"BAD!" + original.read_bytes()[4:])

    drift("same-path-replacement", replace, valid_fresh=True)
    drift("symlink-checkout", alias)
    drift("symlink-sibling", lambda s: s.missing.symlink_to(s.saved / "absent", target_is_directory=True))
    drift("present-no-marker", lambda s: s.missing.mkdir())
    drift("same-branch-new-tip", lambda s: (s.admin / "refs/heads/main").write_text(heads[1] + "\n"))
    drift("wrong-head", lambda s: (s.admin / "HEAD").write_bytes(b"ref: refs/heads/absent\n"))
    drift("invalid-ref", lambda s: (s.admin / "refs/heads/absent").write_bytes(b"SG_SENTINEL\n"))
    drift("unknown-object", lambda s: (s.admin / "refs/heads/absent").write_bytes(b"1" * 40 + b"\n"))
    drift("benign-config", lambda s: append_config(s, b"\n[core]\n\teol = lf\n"), valid_fresh=True)
    drift("config", lambda s: append_config(s, b"\n[include]\n\tpath = SG_SENTINEL\n"))
    drift("config-lock", lambda s: (s.admin / "config.lock").touch())
    drift("commondir", lambda s: (s.link / "commondir").write_bytes(b"../SG_SENTINEL\n"))
    drift("pointer", lambda s: (s.link / "gitdir").write_bytes(os.fsencode(s.saved / "absent/.git") + b"\n"))
    drift("ambiguous-pointer", lambda s: (s.link / "gitdir").write_bytes(b"SG_SENTINEL\nextra\n"))
    drift("alternates", lambda s: (s.admin / "objects/info/alternates").write_bytes(b"SG_SENTINEL\n"))
    drift("shallow", lambda s: (s.admin / "shallow").write_text(heads[10] + "\n"))
    drift("object-pack", damaged_pack)
    print(json.dumps(dict(ok=True, commits=len(rows), pages=10, oldest=True, returned=True,
                          standard_checked=bool(standard), denied=len(refusals), cases=refusals,
                          oracle=fixture.ORACLE, unchanged=example.seal), sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--standard", type=Path, help="Also check the separate ordinary packaged reader.")
    options = parser.parse_args()
    if not __debug__ or sys.platform != "darwin" or not fixture.APP.is_file():
        raise SystemExit("Use assertions and the packaged macOS Primary Logs app.")
    os.umask(0o077)
    verify(options.standard.resolve(strict=True) if options.standard else None)
