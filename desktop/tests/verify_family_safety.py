"""Verify family consent and live membership using disposable Git worktrees."""

import json
import os
from pathlib import Path
import shlex
import subprocess

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import git
from verify_commit import BIN
from verify_filter_safety import executable


CATALOG = BIN / "desktop-catalog"
CANARY = "PrivateFamilySetting"


class Checks:
    def __init__(self, output):
        self.root = output / "repos"
        self.home = output / "home"
        self.sentinel = output / "unexpected-command"
        self.tool = self.home / CANARY
        for folder in (self.root, self.home, output / "tmp"):
            folder.mkdir()
        executable(self.tool, f": > {shlex.quote(str(self.sentinel))}\nexit 1\n")
        executable(self.home / "git", f"exec {shlex.quote(str(self.tool))}\n")
        self.hooks = self.home / "hooks"
        self.hooks.mkdir()
        for hook in ("post-index-change", "post-checkout", "reference-transaction", "pre-auto-gc"):
            executable(self.hooks / hook, f"exec {shlex.quote(str(self.tool))}\n")
        self.env = dict(PATH=os.environ["PATH"], HOME=str(self.home), XDG_CONFIG_HOME=str(self.home),
                        GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_ALLOW_PROTOCOL="",
                        GIT_NO_LAZY_FETCH="1", GIT_TERMINAL_PROMPT="0", TMPDIR=str(output / "tmp"))
        self.reads = 0
        self.refused = 0

    def read(self, request, *, refuse=False):
        # Only fixture setup may change the repository. Include linked admin
        # records, locks, config, reflogs, staged content and worktree files.
        env = self.env.copy()
        if "family_query" in request:
            # A tracked family must not use a Git executable, repository
            # selector or command configuration supplied by its environment.
            env.update(PATH=str(self.home) + os.pathsep + env["PATH"], GIT_DIR=str(self.home / "absent"),
                       GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="core.fsmonitor",
                       GIT_CONFIG_VALUE_0=str(self.tool))
        before = snapshot(self.root)
        try:
            result = subprocess.run([CATALOG], cwd=self.home, env=env, input=json.dumps(request).encode(),
                                    capture_output=True, check=True, timeout=15)
        finally:
            assert not self.sentinel.exists(), "An external command ran"
            assert snapshot(self.root) == before, "A catalog read changed Git or working files"
        assert not result.stderr and CANARY.encode() not in result.stdout
        reply = json.loads(result.stdout)
        self.reads += 1
        if refuse:
            assert not reply["ok"] and not reply.get("data"), "Unexpected registration"
            reason = reply["error"]["message"]
            assert reason and str(self.root) not in reason
            self.refused += 1
            return reason
        assert reply["ok"], reply.get("error")
        return reply["data"]

    def family(self, query):
        page = self.read(dict(family_query=query))
        assert page["selected"] == query["path"] and page["proof"]
        assert len(page["parents"]) == len({p["path"] for p in page["parents"]})
        assert all(parent["identity"] for parent in page["parents"])
        rows = page["entries"]
        assert len(rows) == len({row["path"] for row in rows})
        assert sum(row["main"] for row in rows) == 1
        for row in rows:
            assert row["family"] == query["family"] and row["instance"] == query["instance"]
            assert row["available"] == (row["status"] == "ready") == bool(row["member_id"])
        assert len({r["member_id"] for r in rows if r["available"]}) == sum(r["available"] for r in rows)
        return page

    def deny(self, query):
        return self.read(dict(family_query=query), refuse=True)

    def anchor(self, tree):
        direct = self.read(dict(path=str(tree)))
        selected = next(row for row in direct["entries"] if row["path"] == str(tree))
        assert selected["available"]
        return {key: selected[key] for key in ("path", "git_dir", "family", "instance")}


def member(page, tree):
    return next(row for row in page["entries"] if row["path"] == str(tree))


def directory(tree):
    return Path(git(tree, "rev-parse", "--absolute-git-dir").decode().rstrip("\n"))


def add(main, tree, *args, relative=False):
    mode = "--relative-paths" if relative else "--no-relative-paths"
    git(main, "worktree", "add", "-q", mode, *args, str(tree))
    assert Path((tree / ".git").read_text().strip()[8:]).is_absolute() != relative


def pair(scope, relative=False):
    main, linked = scope / "primary/Harbor", scope / "linked folders/별빛 산책"
    checkout(main)
    add(main, linked, "-b", "review/evening", relative=relative)
    return main, linked


def verify_lifecycle(checks, relative):
    scope = checks.root / ("relative" if relative else "absolute")
    main, linked = pair(scope, relative)
    (linked / "guide.md").write_text("Staged entry\n")
    git(linked, "add", "guide.md")
    (linked / "guide.md").write_text("Further edits\n")
    (main / "local.txt").write_text("Untracked entry\n")
    # A tab is part of this path, never a field delimiter.
    detached = linked.parent / "Moon\tlight"
    add(main, detached, "--detach", relative=relative)
    git(main, "worktree", "lock", "--reason", CANARY, str(linked))
    roots = [str(main.parent), str(linked.parent)]
    anchor = checks.anchor(main)
    # A family decision must not change what a root-only scan can access.
    discovery = dict(path=str(linked), discovery_root=str(linked.parent))
    assert "outside" in checks.read(discovery, refuse=True).lower()
    checks.deny(dict(anchor, roots=roots[:1]))
    preview = checks.family(dict(anchor, roots=roots))
    assert set(roots) == {p["path"] for p in preview["parents"]}
    refresh = dict(anchor, parents=preview["parents"])
    approved = dict(refresh, proof=preview["proof"])
    assert checks.family(approved) == checks.family(refresh) == preview
    from_linked = checks.family(dict(checks.anchor(linked), roots=roots))
    assert from_linked["entries"] == preview["entries"]
    assert "outside" in checks.read(discovery, refuse=True).lower()
    assert len(preview["entries"]) == 3
    for tree in (main, linked, detached):
        row = member(preview, tree)
        assert row["main"] == (tree == main) and row["git_dir"] == str(directory(tree))
        assert row["detached"] == (tree == detached) and row["locked"] == (tree == linked)
        assert row["available"] and not row["prunable"]
        if tree == detached:
            assert git(tree, "rev-parse", "HEAD").decode()[:10] in row["branch"]
        else:
            assert git(tree, "symbolic-ref", "--short", "HEAD").decode().strip() == row["branch"]

    # A branch change invalidates the preview but must not change member identity.
    before = member(preview, linked)
    git(linked, "branch", "-m", "review/renamed")
    checks.deny(approved)
    renamed = checks.family(refresh)
    assert member(renamed, linked)["branch"] == "review/renamed"
    assert member(renamed, linked)["member_id"] == before["member_id"]
    git(main, "worktree", "unlock", str(linked))
    checks.deny(dict(refresh, proof=renamed["proof"]))
    unlocked = checks.family(refresh)
    assert not member(unlocked, linked)["locked"]

    # Add and remove a transient checkout in an already approved directory.
    extra = linked.parent / "Temporary"
    add(main, extra, "--detach", relative=relative)
    checks.deny(dict(refresh, proof=unlocked["proof"]))
    four = checks.family(refresh)
    slot = member(four, extra)
    assert slot["available"] and len(four["entries"]) == 4
    git(main, "worktree", "remove", str(extra))
    assert checks.family(refresh)["entries"] == unlocked["entries"]
    add(main, extra, "--detach", relative=relative)
    replacement = member(checks.family(refresh), extra)
    assert slot["git_dir"] == replacement["git_dir"] and slot["branch"] == replacement["branch"]
    assert slot["member_id"] != replacement["member_id"]
    checks.deny(dict(refresh, proof=four["proof"]))

    # Locked paths must remain distinguishable from Git's prunable entries.
    git(main, "worktree", "lock", str(extra))
    extra.rename(scope / "absent")
    detached.rename(scope / "missing")
    stale = checks.family(refresh)
    assert member(stale, extra)["status"] == "missing" and member(stale, extra)["locked"]
    assert member(stale, detached)["status"] == "prunable" and member(stale, detached)["prunable"]

    # A new, unrelated main checkout occupying that path does not count
    # as a returned family member, even when it has a valid Git directory.
    checkout(extra)
    occupied = member(checks.family(refresh), extra)
    assert occupied["status"] == "blocked" and not occupied["available"]
    checks.deny(dict(refresh, proof=stale["proof"]))


def verify_scope(checks):
    scope = checks.root / "limits"
    main, linked = pair(scope)
    anchor = checks.anchor(main)
    roots = [str(main.parent), str(linked.parent)]
    query = dict(anchor, roots=roots)
    page = checks.family(query)
    refresh = dict(anchor, parents=page["parents"])
    approve = dict(refresh, proof=page["proof"])
    for malformed in (None, {}, anchor, dict(query, parents=[]), dict(query, roots=None),
                      dict(query, extra=True), dict(query, roots=roots * 2), dict(query, roots=[]),
                      dict(query, roots=["/"]), dict(query, roots=[str(scope)]),
                      dict(refresh, parents=[]), dict(refresh, proof=None), dict(refresh, proof=""),
                      dict(refresh, proof="incorrect"), dict(approve, roots=roots),
                      dict(refresh, parents=[dict(p, identity="wrong") for p in page["parents"]])):
        checks.deny(malformed)
    checks.read(dict(path=str(main), family_query=query), refuse=True)
    checks.deny(dict(refresh, path=str(linked)))  # Valid family, wrong Git directory.
    checks.deny(dict(refresh, git_dir=str(directory(linked))))
    checks.deny(dict(query, roots=roots + [str(linked.parent) + "/."]))
    checks.deny(dict(query, roots=roots + [str(linked)]))
    extra = [scope / f"future-{i}" for i in range(31)]
    for candidate in extra:
        candidate.mkdir()
    extended = roots + [str(p) for p in extra]
    assert len(checks.family(dict(query, roots=extended[:32]))["parents"]) == 32
    checks.deny(dict(query, roots=extended))
    for field in ("instance", "family", "git_dir", "path"):
        checks.deny(dict(refresh, **{field: refresh[field] + "-changed"}))

    # The directory contents can return to the same paths but an old
    # consent must not start following a different parent or replacement clone.
    alias = scope / "alias"
    alias.symlink_to(linked.parent, target_is_directory=True)
    checks.deny(dict(query, roots=[roots[0], str(alias)]))
    checks.deny(dict(query, path=str(alias / linked.name)))
    parent = linked.parent
    previous = scope / "old links"
    parent.rename(previous)
    parent.mkdir()
    (previous / linked.name).rename(linked)
    checks.deny(refresh)
    checks.deny(approve)
    assert checks.family(query)["parents"] != page["parents"]

    external = scope / "outside/Unapproved"
    add(main, external, "--detach")
    checks.deny(query)
    wider = checks.family(dict(anchor, roots=roots + [str(external.parent)]))
    assert member(wider, external)["available"]
    # Same SHA, same path, different local repository instance.
    head = git(main, "rev-parse", "HEAD")
    main.rename(scope / "former main")
    checkout(main)
    assert head == git(main, "rev-parse", "HEAD")
    assert checks.anchor(main)["instance"] != anchor["instance"]
    checks.deny(query)
    checks.deny(dict(anchor, parents=wider["parents"]))


def verify_metadata(checks):
    scope = checks.root / "metadata"
    main, linked = pair(scope)
    admin = directory(linked)
    config = main / ".git/config"
    anchor = checks.anchor(main)
    roots = [str(main.parent), str(linked.parent)]
    query = dict(anchor, roots=roots)
    page = checks.family(query)
    approve = dict(anchor, parents=page["parents"], proof=page["proof"])
    original = config.read_text()
    git(main, "config", "push.autoSetupRemote", "true")
    checks.deny(approve)
    assert checks.family(query)["entries"] == page["entries"]
    (linked / ".gitattributes").write_text("guide.md filter=custom\n")
    # Verify the same built-in preferences as existing users without
    # letting a fixture setup command launch a monitor.
    config.write_text(original + '[core]\n fsmonitor = true\n untrackedCache = true\n'
                      '[branch "main"]\n merge = "refs/heads/review-#12"\n')
    assert checks.family(query)["entries"] == page["entries"]
    command = shlex.quote(str(checks.tool))
    for setting in (
        f"[demo]\n color = {CANARY}", f"[core]\n fsmonitor = {command}",
        f"[core]\n hooksPath = {checks.hooks}", f"[credential]\n helper = !{command}",
        f"[filter \"custom\"]\n clean = {command}", f"[include]\n path = {checks.tool}",
        f"[core]\n sshCommand = {command}", "[core]\n bare = true",
    ):
        config.write_text(original + setting + "\n")
        checks.deny(query)
        checks.deny(approve)
    config.write_text(original + "[extensions]\n worktreeConfig = true\n")
    private = admin / "config.worktree"
    private.write_text(f"[user]\n name = {CANARY}\n")
    private_page = checks.family(query)
    private.write_text("[user]\n name = Route Editor\n")
    checks.deny(dict(anchor, parents=private_page["parents"], proof=private_page["proof"]))
    private.write_text(f"[core]\n fsmonitor = {command}\n")
    checks.deny(query)
    private.unlink()
    config.write_text(original)

    # No Git setup commands run while a pointer or control file is malformed.
    outside = scope / "elsewhere"
    outside.mkdir()
    for file in (linked / ".git", admin / "commondir", admin / "gitdir",
                 admin / "HEAD", main / ".git/HEAD", main / ".git/refs/heads/main", config):
        saved = outside / file.name
        file.rename(saved)
        file.symlink_to(saved)
        checks.deny(query)
        file.unlink()
        saved.rename(file)
    # A link in another family can be structurally valid on its own.
    # It must never satisfy this family's return pointer.
    _, peer = pair(scope / "unrelated")
    valid_other = directory(peer)
    for file, invalid in (
        (linked / ".git", f"gitdir: {valid_other}"),
        (admin / "gitdir", str(main / ".git")),
        (admin / "gitdir", str(outside / "../linked folders" / linked.name / ".git")),
        (admin / "commondir", str(outside)),
        (linked / ".git", f"gitdir: {outside}/.git/worktrees/other"),
        (linked / ".git", "gitdir: missing\nsecond line"),
        (admin / "HEAD", "ref: ../outside"),
    ):
        clean = file.read_bytes()
        file.write_text(invalid + "\n")
        checks.deny(query)
        file.write_bytes(clean)
    admin.rename(outside / "moved-admin")
    checks.deny(approve)
    checks.deny(dict(checks.anchor(main), path=str(linked), git_dir=str(admin), roots=roots))


def verify_included_only(checks, relative):
    scope = checks.root / ("partial-relative" if relative else "partial-absolute")
    main, linked = pair(scope, relative)
    anchor = checks.anchor(main)
    sibling = checks.anchor(linked)
    roots = [str(main.parent), str(linked.parent)]
    strict = dict(anchor, roots=roots)
    query = dict(strict, included_only=True)
    complete = checks.family(strict)
    initial = checks.family(query)
    assert type(initial["excluded"]) is int and initial["excluded"] == complete["excluded"] == 0
    assert initial["entries"] == complete["entries"]
    refresh = dict(anchor, parents=initial["parents"], included_only=True)
    # Consent to one mode cannot silently authorize the other, even if
    # exactly the same checkouts were visible at the time of preview.
    checks.deny(dict(refresh, proof=complete["proof"]))
    checks.deny(dict(refresh, proof=initial["proof"], included_only=False))
    for invalid in (None, "true", 1):
        checks.deny(dict(query, included_only=invalid))
    checks.deny(dict(sibling, roots=roots[:1], included_only=True))
    checks.deny(dict(sibling, roots=roots[1:], included_only=True))

    # Paths, branch labels and lock reasons are all independently sensitive.
    # Checks.read rejects even a single canary in the raw output.
    private = scope / f"Outside-{CANARY}"
    other = private / f"Draft-{CANARY}"
    add(main, other, "-b", f"review/{CANARY}", relative=relative)
    admin = directory(other)
    checks.deny(strict)
    checks.deny(dict(strict, included_only=False))
    checks.deny(dict(refresh, proof=initial["proof"]))
    first = checks.family(query)
    assert type(first["excluded"]) is int and first["excluded"] == 1
    assert first["entries"] == complete["entries"]
    assert first["parents"] == initial["parents"]
    assert checks.family(dict(refresh, proof=first["proof"])) == first

    # A moved excluded pointer can keep both the count and visible rows
    # identical. The original approval must still expire.
    moved = private / f"Moved-{CANARY}"
    git(main, "worktree", "move", str(other), str(moved))
    checks.deny(dict(refresh, proof=first["proof"]))
    git(main, "worktree", "lock", "--reason", CANARY, str(moved))
    add(main, private / f"Second-{CANARY}", "--detach", relative=relative)
    later = checks.family(refresh)
    assert type(later["excluded"]) is int and later["excluded"] == 2
    assert later["entries"] == first["entries"]
    # A loop cannot be resolved as a checkout. Its endpoint lies outside
    # the grants, so the helper should not need to resolve it at all.
    moved.rename(private / "parked")
    moved.symlink_to(moved.name, target_is_directory=True)
    assert checks.family(dict(refresh, proof=later["proof"])) == later
    checks.deny(strict)
    # Without full Git-list evidence, a missing *included* worktree
    # cannot be classified as prunable. Its stale approval also expires.
    linked.rename(scope / "disconnected")
    missing = checks.family(refresh)
    assert member(missing, linked)["status"] == "missing"
    assert not member(missing, linked)["prunable"] and missing["excluded"] == 2
    checks.deny(dict(refresh, proof=later["proof"]))
    # The administrative pointer itself remains in scope and must be safe.
    marker = admin / "gitdir"
    saved = admin / "original"
    marker.rename(saved)
    marker.symlink_to(saved)
    checks.deny(refresh)


def verify_limit(checks):
    area = checks.root / "large"
    main = area / "Map"
    checkout(main)
    anchor = checks.anchor(main)
    for i in range(99):
        add(main, area / f"review {i}", "--no-checkout", "--detach")
    query = dict(anchor, roots=[str(area)])
    full = checks.family(query)
    assert len(full["entries"]) == 100 and all(row["available"] for row in full["entries"])
    add(main, area / "one more", "--no-checkout", "--detach")
    checks.deny(query)
    checks.deny(dict(anchor, parents=full["parents"], proof=full["proof"]))


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    checks = Checks(output)
    for relative in (False, True):
        verify_lifecycle(checks, relative)
        verify_included_only(checks, relative)
    verify_scope(checks)
    verify_metadata(checks)
    verify_limit(checks)
    result = dict(reads=checks.reads, refused=checks.refused, external_command=False,
                  absolute=True, relative=True, included_only=True, member_limit=100, parent_limit=32,
                  statuses=["ready", "missing", "blocked", "prunable"], unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {checks.reads} requests and {checks.refused} refusals. No sentinel ran or Git state changed.")


if __name__ == "__main__":
    run(qa_output())
