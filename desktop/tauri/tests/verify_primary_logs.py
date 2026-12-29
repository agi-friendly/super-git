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
from time import perf_counter_ns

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
    # Only copy the generated object store and the main ref namespace.
    # Keeping both representations lets Git decide which main tip wins.
    admin = profile.parent / "repos/Atlas/.git"
    spec = fixture.example_for(profile)
    bare = Path(tempfile.mkdtemp(prefix="oracle-", dir=profile.parent / "home"))
    for name in ("objects", "refs"):
        shutil.copytree(admin / name, bare / name)
    for name in ("HEAD", "packed-refs"):
        shutil.copyfile(admin / name, bare / name)
    (bare / "config").write_bytes(b"[core]\nbare = true\n")

    def git(*args):
        proc = subprocess.run(["/usr/bin/git", *args], cwd=bare, env=offline(bare.parent),
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=45)
        assert proc.returncode == 0 and not proc.stderr, "Git oracle failed"
        return proc.stdout.decode("utf-8").splitlines()

    assert git("symbolic-ref", "HEAD") == ["refs/heads/main"]
    assert git("rev-parse", "--verify", "HEAD") == [spec.head]
    assert git("for-each-ref", "--sort=refname", "--format=%(refname) %(objecttype) %(objectname)") == [
        f"refs/heads/absent commit {heads[1]}",
        f"refs/heads/main commit {heads[0]}",
        f"refs/remotes/origin/HEAD commit {fixture.REMOTE}",
        f"refs/remotes/origin/main commit {fixture.REMOTE}",
        f"refs/tags/atlas-annotated tag {spec.tag}",
        f"refs/tags/atlas-light commit {heads[0]}",
    ]
    assert git("symbolic-ref", "refs/remotes/origin/HEAD") == ["refs/remotes/origin/main"]
    assert git("rev-parse", "--verify", "refs/tags/atlas-annotated^{}") == [heads[1]]
    assert git("rev-list", "--all", "--not", "HEAD", "--") == [fixture.REMOTE]
    assert fixture.REMOTE not in heads
    edges = [line.split() for line in git("rev-list", "--topo-order", "--parents", "HEAD", "--")]
    assert len(set(heads)) == len(edges) == spec.count and [row[0] for row in edges] == heads
    details = git("log", "--no-patch", "--no-decorate", "--no-notes", "--no-show-signature",
                  "--format=%H%x00%an%x00%cn%x00%aI%x00%cI%x00%cs%x00%ct%x00%s", "HEAD", "--")
    by_sha = {}
    for line in details:
        sha, author, committer, authored, committed, date, timestamp, subject = line.split("\0")
        by_sha[sha] = dict(sha=sha, author=author, committer=committer, authored_at=authored,
                           committed_at=committed, date=date, timestamp=int(timestamp), subject=subject)
    assert len(by_sha) == len(heads)
    blob, = git("rev-parse", "--verify", "HEAD:map.txt")
    assert git("cat-file", "-t", blob) == ["blob"]
    return [dict(by_sha[sha], parents=parents) for sha, *parents in edges], blob


def tag_tips(spec, *, packed=True):
    return sorted([dict(oid=spec.tag, peeled=spec.second if packed else None, packed=packed),
                   dict(oid=spec.head, peeled=None, packed=packed)], key=lambda tip: tip["oid"])


def check_page(page, rows, offset, oldest=False):
    end = offset + 100
    seam = rows[end] if end < len(rows) else None
    assert page == dict(offset=offset, total=len(rows) if oldest else None, commits=rows[offset:end],
                        next=end if seam else None, next_sha=seam and seam["sha"],
                        next_parents=seam and seam["parents"]), ("Git page mismatch", offset)


def check_error(reason):
    assert isinstance(reason, str) and 0 < len(reason) < 256
    assert not re.search(r"[/\\\r\n]|[0-9a-f]{40}|fatal:|SG_SENTINEL|Atlas|practice-check-", reason)


def page_timings(first, sequential, oldest, returned):
    # Each request includes a fresh process and its private store. Report
    # first, oldest and return separately from sequential page percentiles.
    ordered = sorted(sequential)
    count = len(ordered)
    total = sum(ordered)
    return dict(first=first, oldest=oldest, returned=returned,
                total=first + total + oldest + returned,
                sequential=dict(count=count, p50=ordered[(50 * count - 1) // 100],
                                p95=ordered[(95 * count - 1) // 100], max=ordered[-1],
                                total=total, samples=sequential))


class Example:
    def __init__(self, *, large=False):
        self.profile, self.seal = fixture.prepare(check=True, fresh=True, large=large)
        self.spec = fixture.LARGE if large else fixture.STANDARD
        assert fixture.example_for(self.profile) == self.spec
        self.sample = self.profile.parent
        self.tree = self.sample / "repos/Atlas"
        self.admin = self.tree / ".git"
        self.slots = self.admin / "worktrees"
        self.link = self.slots / "absent"
        self.packed = self.admin / "packed-refs"
        self.main = self.admin / "refs/heads/main"
        self.remote_head = self.admin / "refs/remotes/origin/HEAD"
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
        assert list(self.main.parent.iterdir()) == [self.main]
        assert self.main.read_bytes() == f"{self.spec.head}\n".encode("ascii")
        assert self.remote_head.read_bytes() == b"ref: refs/remotes/origin/main\n"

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

    def timed(self, operation):
        started = perf_counter_ns()
        result = self.worker(operation)
        return result, perf_counter_ns() - started


def verify_large_replacement(rows):
    # Use another generated family so the measured traversal stays sealed.
    sample = Example(large=True)
    before = sample.state()
    first = sample.worker(query())
    check_page(first["page"], rows, 0)
    grant = first["grant"]
    original = sample.worker({"PrimaryProof": grant})
    assert sample.state() == before

    pack, = (sample.admin / "objects/pack").glob("*.pack")
    previous = pack.stat()
    clone = sample.saved / pack.name
    shutil.copy2(pack, clone)
    assert clone.read_bytes() == pack.read_bytes()
    clone.replace(pack)
    assert pack.stat().st_ino != previous.st_ino and pack.stat().st_mtime_ns == previous.st_mtime_ns
    replaced = sample.state()
    witness = sample.worker({"PrimaryProof": grant})
    assert witness["grant"] == original["grant"]
    assert len(witness["manifest"]) == len(original["manifest"]) == 32
    assert witness["manifest"] != original["manifest"]
    # The worker returns evidence for comparison by its owner. A new read
    # still has the same HEAD and rows, never the old manifest.
    assert sample.worker(query()) == first
    assert sample.worker({"PrimaryProof": grant}) == witness
    assert sample.state() == replaced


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


def verify_refs(example, heads, blob, drift):
    packed = example.packed.read_bytes()
    header, absent, shadow, remote, tag, peeled, light = packed.splitlines(keepends=True)
    assert absent == f"{heads[1]} refs/heads/absent\n".encode("ascii")
    assert shadow == f"{heads[1]} refs/heads/main\n".encode("ascii")
    assert remote == f"{fixture.REMOTE} refs/remotes/origin/main\n".encode("ascii")
    assert tag == f"{fixture.TAG} refs/tags/atlas-annotated\n".encode("ascii")
    assert peeled == f"^{heads[1]}\n".encode("ascii")
    assert light == f"{heads[0]} refs/tags/atlas-light\n".encode("ascii")
    main = f"{heads[0]} refs/heads/main\n".encode("ascii")

    def loose_only(sample):
        sample.packed.rename(sample.saved / "packed-refs")
        (sample.admin / "refs/tags").mkdir(exist_ok=True)
        for name, tip in (("heads/absent", heads[1]), ("remotes/origin/main", fixture.REMOTE),
                          ("tags/atlas-annotated", fixture.TAG), ("tags/atlas-light", heads[0])):
            (sample.admin / "refs" / name).write_bytes(f"{tip}\n".encode("ascii"))

    def packed_only(sample):
        sample.packed.write_bytes(packed.replace(shadow, main))
        sample.main.rename(sample.saved / "main")
        # A symbolic remote HEAD is a loose record. Drop only that alias.
        sample.remote_head.rename(sample.saved / "remote-head")

    def missing_main(sample):
        sample.main.rename(sample.saved / "main")
        sample.packed.write_bytes(packed.replace(shadow, b""))

    def object_path(sample, oid):
        return sample.admin / "objects" / oid[:2] / oid[2:]

    def grow_pack(sample):
        # Git-created pack files can be read-only. Replace the disposable
        # fixture pack with a sparse file above the stored-byte cap.
        pack, = (sample.admin / "objects/pack").glob("*.pack")
        pack.rename(sample.saved / pack.name)
        with pack.open("xb") as stream:
            stream.truncate(128 * 1024 * 1024 + 1)

    # A different physical representation requires a fresh grant even when
    # the effective tips, displayed rows and object bytes are identical.
    drift("loose-refs", loose_only, valid_fresh=True, loose_tags=True)
    drift("packed-only", packed_only, valid_fresh=True)
    drift("mixed-refs", lambda s: s.packed.write_bytes(packed.replace(shadow, b"")), valid_fresh=True)
    drift("shadowed-ref", lambda s: s.packed.write_bytes(packed.replace(shadow, main)), valid_fresh=True)
    drift("packed-lock", lambda s: (s.admin / "packed-refs.lock").touch())
    drift("missing-refs", lambda s: s.packed.rename(s.saved / "packed-refs"))
    drift("missing-main", missing_main)
    drift("wrong-head", lambda s: (s.admin / "HEAD").write_bytes(b"ref: refs/heads/absent\n"))
    drift("wrong-head-same-tip", lambda s: (s.admin / "HEAD").write_bytes(b"ref: refs/tags/atlas-light\n"))
    drift("remote-alias-missing", lambda s: s.remote_head.write_bytes(b"ref: refs/remotes/origin/none\n"))
    drift("remote-alias-local", lambda s: s.remote_head.write_bytes(b"ref: refs/heads/main\n"))
    drift("remote-alias-cycle", lambda s: s.remote_head.write_bytes(b"ref: refs/remotes/origin/HEAD\n"))
    drift("local-symbolic-ref", lambda s: (s.main.parent / "alias").write_bytes(b"ref: refs/heads/main\n"))
    drift("loose-ref-symlink", lambda s: (s.main.parent / "alias").symlink_to("main"))
    drift("loose-ref-lock", lambda s: (s.main.parent / "main.lock").touch())

    # Count limits must apply even when every added name has the same
    # already-authorized tip. Keep all names sorted and under 64 KiB.
    def with_count(total):
        # Five packed names, loose main and symbolic remote HEAD. The peeled
        # line belongs to its tag and is not a separate record.
        extra = b"".join(f"{heads[0]} refs/heads/z{i:03d}\n".encode("ascii") for i in range(total - 7))
        return packed.replace(shadow, shadow + extra)

    drift("512-refs", lambda s: s.packed.write_bytes(with_count(512)), valid_fresh=True)
    for label, data in (
        ("513-refs", with_count(513)),
        ("oversized-packed", packed + b"x" * 65536),
        ("duplicate-ref", packed.replace(absent, absent * 2)),
        ("duplicate-tag", packed + light),
        ("invalid-ref", packed.replace(absent, b"SG_SENTINEL" + absent[40:])),
        ("bad-ref-name", packed.replace(b"/absent", b"/../absent")),
        ("packed-case-alias", header + shadow.replace(b"/main", b"/Main") + packed[len(header):]),
        ("non-utf8-ref", packed.replace(b"/absent", b"/a\xff")),
        ("embedded-nul", packed.replace(b"/absent", b"/a\0b")),
        ("crlf", packed.replace(b"absent\n", b"absent\r\n")),
        ("truncated", packed[:-1]),
        ("duplicate-peel", packed.replace(peeled, peeled * 2)),
        ("non-tag-peel", packed.replace(remote, remote + peeled)),
        ("false-peel", packed.replace(peeled, f"^{heads[0]}\n".encode("ascii"))),
        ("missing-peel", packed.replace(peeled, b"")),
        ("tag-as-branch", packed.replace(absent, fixture.TAG.encode("ascii") + absent[40:])),
        ("unknown-object", packed.replace(absent, b"1" * 40 + absent[40:])),
        ("unknown-shadow", packed.replace(shadow, b"1" * 40 + shadow[40:])),
        ("non-commit-shadow", packed.replace(shadow, blob.encode("ascii") + shadow[40:])),
    ):
        drift(label, lambda s: s.packed.write_bytes(data))

    # Keep the same ref names, approved tips and grant. Private object
    # validation must still reject damage outside the HEAD walk.
    drift("missing-tag-object", lambda s: object_path(s, fixture.TAG).rename(s.saved / "tag"))
    drift("missing-remote-object", lambda s: object_path(s, fixture.REMOTE).rename(s.saved / "remote"))
    # The manifest-only path never parses a pack. Refusal here also checks
    # the storage budget independently of the private Git integrity scan.
    drift("oversized-object-store", grow_pack, reject_witness=True)

    # These are valid Git changes, but the fixed trial does not authorize
    # the new selected tip. Do not infer a core policy from them.
    drift("same-branch-new-tip", lambda s: s.main.write_bytes(f"{heads[2]}\n".encode("ascii")))
    drift("packed-main-older", lambda s: s.main.rename(s.saved / "main"))


def verify(standard, *, large=False, all_pages=False):
    example = Example(large=large)
    heads = fixture.verify(example.profile, example.seal)
    before = example.state()
    rows, blob = oracle(example.profile, heads)
    first, first_ns = example.timed(query())
    grant = first["grant"]
    assert set(grant) == {"path", "git_dir", "name", "slots", "branch", "head", "refs", "tags",
                          "family", "instance", "member_id", "proof"}
    assert grant["path"] == str(example.tree) and grant["git_dir"] == str(example.admin)
    assert grant["name"] == "Atlas"
    assert grant["slots"] == [dict(name=name, locked=name == "offline")
                              for name in ("absent", "active", "offline", "opaque")]
    assert all(type(slot["locked"]) is bool for slot in grant["slots"])
    assert grant["branch"] == "main" and grant["head"] == heads[0]
    assert grant["refs"] == sorted([*heads[:2], fixture.REMOTE])
    assert grant["tags"] == tag_tips(example.spec)
    assert all(type(tag["packed"]) is bool for tag in grant["tags"])
    assert re.fullmatch(r"v3:[0-9a-f]{64}", grant["proof"])
    assert all(re.fullmatch(r"sha256:[0-9a-f]{64}", grant[key])
               for key in ("family", "instance", "member_id"))
    check_page(first["page"], rows, 0)
    final_offset = len(rows) - 100
    offsets = range(100, len(rows), 100) if not large or all_pages else (100, final_offset - 100)
    sequential = []
    for offset in offsets:
        reply, elapsed = example.timed(query(grant, offset))
        assert reply["grant"] == grant
        check_page(reply["page"], rows, offset)
        sequential.append(elapsed)
    oldest, oldest_ns = example.timed(query(grant, oldest=True))
    assert oldest["grant"] == grant
    check_page(oldest["page"], rows, final_offset, oldest=True)
    returned, returned_ns = example.timed(query(grant))
    assert returned == first
    timings = page_timings(first_ns, sequential, oldest_ns, returned_ns)

    refusals = []

    def refuse(label, sample, operation, *, reject=False, **kwargs):
        assert label not in refusals
        try:
            sample.worker(operation, reject=reject, deny=not reject, **kwargs)
        except AssertionError as error:
            raise AssertionError(label) from error
        refusals.append(label)

    if large:
        # A complete page at row 10,000 must remain available without
        # authorizing a prefix-only resident index or an extra row of history.
        assert len(rows) == 10100
        refuse("index-cap", example, {"PrimarySeed": grant})
        refuse("past-end", example, query(grant, len(rows)))
        refuse("grant-remote-tip", example, query(dict(grant, head=fixture.REMOTE), 100))
        if standard:
            assert not standard.samefile(fixture.APP)
            refuse("ordinary-role", example, query(), binary=standard, reject=True)
        assert before == example.state() and fixture.verify(example.profile, example.seal) == heads
        verify_large_replacement(rows)
        pages = len({0, *offsets, final_offset})
        print(json.dumps(dict(ok=True, commits=len(rows), pages=pages,
                              worker_ns=timings, replaced_pack_detected=True,
                              all_pages=all_pages, oldest=True, returned=True, index_refused=True,
                              remote_only_excluded=True, standard_checked=bool(standard),
                              denied=len(refusals), cases=refusals, oracle=example.spec.oracle,
                              unchanged=example.seal), sort_keys=True))
        return

    verify_seed(rows, refuse, standard)
    for label, request in (
        ("unbound-page", query(offset=100)), ("unbound-oldest", query(oldest=True)),
        ("non-page", query(grant, 1)), ("past-end", query(grant, 1000)),
        ("over-limit", query(grant, 200000)), ("oldest-offset", query(grant, 100, True)),
    ):
        refuse(label, example, request)
    for key, value in (
        ("head", heads[1]), ("branch", "absent"), ("slots", []), ("refs", []), ("tags", []),
        ("path", str(example.missing)), ("git_dir", str(example.link)),
        *((key, grant[key] + "0") for key in ("member_id", "instance", "family", "proof")),
    ):
        refuse("grant-" + key, example, query(dict(grant, **{key: value}), 100))
    unlocked = [dict(slot, locked=False) for slot in grant["slots"]]
    refuse("grant-unlocked", example, query(dict(grant, slots=unlocked), 100))
    refuse("grant-slot-order", example, query(dict(grant, slots=grant["slots"][::-1]), 100))
    forged = [*grant["slots"], dict(name="../SG_SENTINEL", locked=False)]
    refuse("grant-outside-slot", example, query(dict(grant, slots=forged), 100))
    refuse("grant-remote-tip", example, query(dict(grant, head=fixture.REMOTE), 100))
    refuse("grant-remote-omitted", example, query(dict(grant, refs=sorted(heads[:2])), 100))
    refuse("grant-tags-unpacked", example, query(dict(grant, tags=tag_tips(example.spec, packed=False)), 100))
    refuse("grant-tag-order", example, query(dict(grant, tags=grant["tags"][::-1]), 100))
    prior_format = dict(grant, proof="v2:" + grant["proof"][3:])
    refuse("grant-prior-version", example, query(prior_format, 100))
    del prior_format["tags"]
    refuse("grant-missing-tags", example, query(prior_format, 100), reject=True)
    prior_format["proof"] = "v1:" + grant["proof"][3:]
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
        ("remote-scope", {"Primary": dict(query(grant)["Primary"], scope="refs/remotes/origin/main")}),
        ("tag-scope", {"Primary": dict(query(grant)["Primary"], scope="refs/tags/atlas-annotated")}),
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
        assert reason == ("Cannot verify a linked worktree folder. It may be missing, moved, unreadable "
                          "or redirected. Check the family in a trusted Git tool.")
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
    def drift(label, change, *, valid_fresh=False, loose_tags=False, reject_witness=False):
        sample = Example()
        initial = sample.worker(query())
        check_page(initial["page"], rows, 0)
        assert initial["grant"] != grant
        change(sample)
        state = sample.state()
        refuse(label, sample, query(initial["grant"], 100))
        refuse(label + "-seed", sample, {"PrimarySeed": initial["grant"]})
        if valid_fresh or reject_witness:
            refuse(label + "-witness", sample, {"PrimaryProof": initial["grant"]})
        if valid_fresh:
            fresh = sample.worker(query())
            assert fresh["grant"]["proof"] != initial["grant"]["proof"]
            assert fresh["grant"]["slots"] == grant["slots"]
            assert fresh["grant"]["refs"] == grant["refs"]
            assert fresh["grant"]["tags"] == tag_tips(sample.spec, packed=not loose_tags)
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

    drift("same-path-replacement", replace, valid_fresh=True)
    drift("symlink-checkout", alias)
    verify_refs(example, heads, blob, drift)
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
                          worker_ns=timings,
                          indexed_rows=len(rows), replaced_pack_detected=True, remote_only_excluded=True,
                          loose_main_wins=True, tag_tips=len(grant["tags"]), limit_refs=512,
                          standard_checked=bool(standard), denied=len(refusals), cases=refusals,
                          slots=grant["slots"], external_changes_ignored=True, fresh_only=fresh_only,
                          oracle=fixture.ORACLE, unchanged=example.seal), sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--standard", type=Path, help="Also check the separate ordinary packaged reader.")
    parser.add_argument("--large", action="store_true", help="Check the 10,100-row fallback instead of the 1k suite.")
    parser.add_argument("--all-pages", action="store_true", help="With --large, compare all 101 pages to Git.")
    options = parser.parse_args()
    if options.all_pages and not options.large:
        parser.error("--all-pages requires --large (the 1k suite always compares every page).")
    if not __debug__ or sys.platform != "darwin" or not fixture.APP.is_file():
        raise SystemExit("Use assertions and the packaged macOS Primary Logs app.")
    os.umask(0o077)
    verify(options.standard.resolve(strict=True) if options.standard else None,
           large=options.large, all_pages=options.all_pages)
