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
        self.slots = self.admin / "worktrees"
        self.link = self.slots / "absent"
        self.packed = self.admin / "packed-refs"
        self.saved = self.sample / "quarantine"
        self.missing = self.tree.parent / "absent"
        self.active = self.tree.parent / "active"
        self.offline = self.sample / "other/offline"
        self.opaque = self.sample / "other/opaque"
        assert self.sample.name.startswith("practice-check-") and not os.path.lexists(self.missing)
        assert (self.link / "gitdir").read_bytes() == os.fsencode(self.missing / ".git") + b"\n"
        assert (self.active / ".git").is_file() and not os.path.lexists(self.offline)
        assert (self.slots / "offline/gitdir").read_bytes() == os.fsencode(self.offline / ".git") + b"\n"
        assert (self.slots / "offline/locked").read_bytes().rstrip(b"\n") == b"Offline storage"
        assert (self.slots / "opaque/gitdir").read_bytes() == b"invalid\0slot\n"
        assert not any((self.admin / "refs/heads").iterdir())

    def restore_endpoints(self):
        (self.saved / "absent").rename(self.missing)
        (self.saved / "offline").rename(self.offline)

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
        # The harness owns the synthetic endpoints, including the ones outside
        # the main checkout. The packaged primary worker has no such grant.
        return {name: fingerprint(self.sample / name)
                for name in ("repos", "other", "quarantine", "profile", "examples.sha256", "heads.txt")}


def verify_seed(rows, refuse, standard):
    # Private child frames only. Never write row bytes into the report.
    sample = Example()
    before = sample.state()
    grant = sample.worker(query())["grant"]
    seed = sample.worker({"PrimarySeed": grant})
    assert set(seed) == {"raw", "source", "checksum"}
    assert set(seed["source"]) == {"grant", "manifest"}
    assert len(seed["checksum"]) == 32 and len(seed["source"]["manifest"]) == 32
    assert sample.worker({"PrimaryProof": grant}) == seed["source"]
    expected = "".join("\0".join([
        row["sha"], " ".join(row["parents"]), row["author"], row["committer"],
        row["authored_at"], row["committed_at"], row["date"], str(row["timestamp"]), row["subject"], "",
    ]) for row in rows)
    assert seed["raw"] == expected
    for op in ["PrimarySeed", "PrimaryProof"]:
        refuse(op + "-wrong", sample, {op: dict(grant, head=rows[1]["sha"])})
        refuse(op + "-peer", sample, {op: grant}, source={"Folder": str(sample.active)})
        refuse(op + "-replay", sample, {op: dict(grant, witness=seed["source"])}, reject=True)
        if standard:
            refuse(op + "-ordinary", sample, {op: grant}, binary=standard, reject=True)
    assert sample.state() == before

    # Same bytes, location, tip and mtime, new pack identity. A prior
    # manifest must stop matching even if Git would show identical rows.
    pack, = (sample.admin / "objects/pack").glob("*.pack")
    original = pack.rename(sample.saved / pack.name)
    shutil.copy2(original, pack)
    replaced = sample.state()
    witness = sample.worker({"PrimaryProof": grant})
    assert witness["grant"] == seed["source"]["grant"]
    assert witness["manifest"] != seed["source"]["manifest"]
    rebuilt = sample.worker({"PrimarySeed": grant})
    assert rebuilt["source"] == witness and rebuilt["raw"] == expected
    assert replaced == sample.state()


def verify(standard):
    example = Example()
    heads = fixture.verify(example.profile, example.seal)
    before = example.state()
    rows = oracle(example.profile, heads)
    first = example.worker(query())
    grant = first["grant"]
    assert set(grant) == {"path", "git_dir", "name", "slots", "branch", "head", "refs",
                          "family", "instance", "member_id", "proof"}
    assert grant["path"] == str(example.tree) and grant["git_dir"] == str(example.admin)
    assert grant["name"] == "Atlas"
    assert grant["slots"] == [dict(name=name, locked=name == "offline")
                              for name in ("absent", "active", "offline", "opaque")]
    assert all(type(slot["locked"]) is bool for slot in grant["slots"])
    assert grant["branch"] == "main" and grant["head"] == heads[0]
    assert grant["refs"] == sorted(heads[:2])
    assert re.fullmatch(r"v2:[0-9a-f]{64}", grant["proof"])
    assert all(re.fullmatch(r"sha256:[0-9a-f]{64}", grant[key])
               for key in ("family", "instance", "member_id"))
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

    verify_seed(rows, refuse, standard)
    for label, request in (
        ("unbound-page", query(offset=100)), ("unbound-oldest", query(oldest=True)),
        ("non-page", query(grant, 1)), ("past-end", query(grant, 1000)),
        ("over-limit", query(grant, 200000)), ("oldest-offset", query(grant, 100, True)),
    ):
        refuse(label, example, request)
    for key, value in (
        ("head", heads[1]), ("branch", "absent"), ("slots", []), ("refs", []),
        ("path", str(example.missing)), ("git_dir", str(example.link)),
        *((key, grant[key] + "0") for key in ("member_id", "instance", "family", "proof")),
    ):
        refuse("grant-" + key, example, query(dict(grant, **{key: value}), 100))
    unlocked = [dict(slot, locked=False) for slot in grant["slots"]]
    refuse("grant-unlocked", example, query(dict(grant, slots=unlocked), 100))
    refuse("grant-slot-order", example, query(dict(grant, slots=grant["slots"][::-1]), 100))
    forged = [*grant["slots"], dict(name="../SG_SENTINEL", locked=False)]
    refuse("grant-outside-slot", example, query(dict(grant, slots=forged), 100))
    prior_format = dict(grant, proof="v1:" + grant["proof"][3:])
    refuse("grant-prior-version", example, query(prior_format, 100))
    del prior_format["slots"]
    refuse("grant-missing-only", example, query(dict(prior_format, warnings=["absent"]), 100), reject=True)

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
    refuse("active-linked", example, query(), source={"Folder": str(example.active)})
    refuse("opaque-linked", example, query(), source={"Folder": str(example.opaque)})
    scratch = Path(tempfile.mkdtemp(prefix="sg-history-", dir=example.sample))
    refuse("unbound-scratch", example, query(), scratch=scratch)
    if standard:
        assert not standard.samefile(fixture.APP)
        full = {"Family": {"boundary": None}}
        reason = example.worker(full, binary=standard, deny=True)
        assert reason == "Cannot verify the selected checkout, linked worktree records or Git settings."
        refusals.append("ordinary-family")
        # Repair only the synthetic comparison family. The ordinary reader
        # must still reject missing siblings even without a malformed pointer.
        healthy = Example()
        (healthy.slots / "opaque/gitdir").write_bytes(os.fsencode(healthy.opaque / ".git") + b"\n")
        prior = healthy.state()
        reason = healthy.worker(full, binary=standard, deny=True)
        assert reason == "Cannot verify the selected checkout, linked worktree records or Git settings."
        refusals.append("ordinary-missing")
        assert healthy.state() == prior
        healthy.restore_endpoints()
        prior = healthy.state()
        family = healthy.worker(full, binary=standard)
        detached = "Detached HEAD  " + heads[1][:10]
        assert len(family) == 5
        assert {Path(row["path"]): (row["main"], row["branch"]) for row in family} == {
            healthy.tree: (True, "main"), healthy.missing: (False, "absent"),
            healthy.active: (False, detached), healthy.offline: (False, detached),
            healthy.opaque: (False, detached),
        }
        refuse("healthy-no-full-family", healthy, full, reject=True)
        assert healthy.state() == prior
        refuse("ordinary-role", example, query(), binary=standard, reject=True)
    assert before == example.state() and fixture.verify(example.profile, example.seal) == heads

    # The broker seals the original example. Exercise only the packaged
    # worker on a different sample with independently changed endpoints.
    # No slot admin changes here: neither restoration nor a replacement
    # should disturb main history or grant any linked checkout.
    external = Example()
    initial = external.worker(query())
    external_grant = initial["grant"]
    check_page(initial["page"], rows, 0)
    external.restore_endpoints()
    prior = external.state()
    assert external.worker(query()) == initial
    resumed = external.worker(query(external_grant, 100))
    assert resumed["grant"] == external_grant
    check_page(resumed["page"], rows, 100)
    for path in (external.missing, external.offline):
        refuse("restored-" + path.name, external, query(), source={"Folder": str(path)})
        refuse("resume-" + path.name, external, query(external_grant, 100), source={"Folder": str(path)})
    assert external.state() == prior
    external.active.rename(external.saved / "active")
    external.active.symlink_to(external.saved / "active", target_is_directory=True)
    external.offline.rename(external.saved / "offline")
    external.offline.mkdir()
    # A name outside the old parent-inventory alphabet must be irrelevant.
    (external.tree.parent / "π").mkdir()
    prior = external.state()
    assert external.worker(query()) == initial
    last = external.worker(query(external_grant, oldest=True))
    assert last["grant"] == external_grant
    check_page(last["page"], rows, 900, oldest=True)
    assert external.state() == prior

    fresh_only = []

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
            assert fresh["grant"]["slots"] == grant["slots"]
            assert fresh["grant"]["refs"] == grant["refs"]
            check_page(fresh["page"], rows, 0)
            fresh_only.append(label)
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

    def replace_marker(sample, *, symlink=False):
        marker = sample.link / "gitdir"
        original = marker.rename(sample.saved / "original-pointer")
        if symlink:
            marker.symlink_to(original)
        else:
            marker.write_bytes(original.read_bytes())

    header, absent, main = example.packed.read_bytes().splitlines(keepends=True)
    assert absent == f"{heads[1]} refs/heads/absent\n".encode("ascii")
    assert main == f"{heads[0]} refs/heads/main\n".encode("ascii")

    def loose(sample, *, mixed=False):
        if mixed:
            sample.packed.write_bytes(header + absent)
        else:
            sample.packed.rename(sample.saved / "packed-refs")
            (sample.admin / "refs/heads/absent").write_text(heads[1] + "\n")
        (sample.admin / "refs/heads/main").write_text(heads[0] + "\n")

    drift("same-path-replacement", replace, valid_fresh=True)
    drift("symlink-checkout", alias)
    drift("loose-refs", loose, valid_fresh=True)
    drift("mixed-refs", lambda s: loose(s, mixed=True), valid_fresh=True)
    drift("packed-lock", lambda s: (s.admin / "packed-refs.lock").touch())
    drift("missing-refs", lambda s: s.packed.rename(s.saved / "packed-refs"))
    drift("shadowed-ref", lambda s: (s.admin / "refs/heads/main").write_text(heads[0] + "\n"))
    for name, data in (
        ("same-branch-new-tip", absent + heads[2].encode("ascii") + main[40:]),
        ("missing-main", absent),
        ("duplicate-ref", absent + absent + main),
        ("invalid-ref", b"SG_SENTINEL" + absent[40:] + main),
        ("unknown-object", b"1" * 40 + absent[40:] + main),
        ("bad-ref-name", absent.replace(b"/absent", b"/../absent") + main),
        ("truncated", absent + main[:-1]),
    ):
        drift(name, lambda s: s.packed.write_bytes(header + data))
    drift("wrong-head", lambda s: (s.admin / "HEAD").write_bytes(b"ref: refs/heads/absent\n"))
    drift("benign-config", lambda s: append_config(s, b"\n[core]\n\teol = lf\n"), valid_fresh=True)
    drift("config", lambda s: append_config(s, b"\n[include]\n\tpath = SG_SENTINEL\n"))
    drift("config-lock", lambda s: (s.admin / "config.lock").touch())
    # Slot contents never authorize a lookup. Changed metadata invalidates
    # the old proof, but fresh opaque treatment permits a new main read.
    drift("replaced-pointer", replace_marker, valid_fresh=True)
    drift("commondir", lambda s: (s.link / "commondir").write_bytes(b"../SG_SENTINEL\n"), valid_fresh=True)
    drift("pointer", lambda s: (s.link / "gitdir").write_bytes(
        os.fsencode(s.saved / "absent/.git") + b"\n"), valid_fresh=True)
    drift("ambiguous-pointer", lambda s: (s.link / "gitdir").write_bytes(
        b"SG_SENTINEL\nextra\n"), valid_fresh=True)
    drift("linked-head", lambda s: (s.link / "HEAD").write_bytes(b"SG_SENTINEL\n"), valid_fresh=True)
    drift("lock-reason", lambda s: (s.slots / "offline/locked").write_bytes(b"SG_SENTINEL\n"), valid_fresh=True)
    drift("symlink-pointer", lambda s: replace_marker(s, symlink=True))
    for marker in ("HEAD", "commondir", "gitdir"):
        drift("missing-" + marker, lambda s: (s.link / marker).rename(s.saved / marker))
    # Both toggle states are valid in the core. The fixed trial requires
    # exactly one locked slot, so neither change fits a fresh trial grant.
    drift("unlock", lambda s: (s.slots / "offline/locked").rename(s.saved / "locked"))
    drift("lock", lambda s: (s.link / "locked").touch())
    drift("alternates", lambda s: (s.admin / "objects/info/alternates").write_bytes(b"SG_SENTINEL\n"))
    drift("shallow", lambda s: (s.admin / "shallow").write_text(heads[10] + "\n"))
    drift("object-pack", damaged_pack)
    print(json.dumps(dict(ok=True, commits=len(rows), pages=10, oldest=True, returned=True,
                          indexed_rows=len(rows), replaced_pack_detected=True,
                          standard_checked=bool(standard), denied=len(refusals), cases=refusals,
                          slots=grant["slots"], external_changes_ignored=True, fresh_only=fresh_only,
                          oracle=fixture.ORACLE, unchanged=example.seal), sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--standard", type=Path, help="Also check the separate ordinary packaged reader.")
    options = parser.parse_args()
    if not __debug__ or sys.platform != "darwin" or not fixture.APP.is_file():
        raise SystemExit("Use assertions and the packaged macOS Primary Logs app.")
    os.umask(0o077)
    verify(options.standard.resolve(strict=True) if options.standard else None)
