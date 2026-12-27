"""Compare direct and scoped registrations on the same disposable checkouts."""

import json
import os
from pathlib import Path
import shlex
import subprocess

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from fixture import git
from verify_commit import BIN


CATALOG = BIN / "desktop-catalog"
PREFERENCES = (
    ("core.whitespace", "blank-at-eol,-space-before-tab,tabwidth=4"),
    ("push.autoSetupRemote", "true"),
    ("notes.rewrite.amend", "true"),
    ("notes.rewrite.rebase", "true"),
    ("notes.rewriteRef", "refs/notes/commits"),
    ("notes.rewriteRef", "refs/notes/review/*"),
    ("notes.rewriteMode", "concatenate"),
    ("submodule.active", "lib/*"),
    ("submodule.active", ":(exclude)lib/private"),
)
CANARY = "PrivateValueForCatalogCheck"


class Checks:
    def __init__(self, output):
        self.root = output / "repos"
        self.home = self.root / ".home"
        self.home.mkdir(parents=True)
        self.sentinel = output / "unexpected-command"
        self.calls = 0
        self.comparisons = 0
        self.refusals = 0
        self.old_direct_only = 0
        self.previous = None
        if "SUPER_GIT_PARITY_BASE" in os.environ:
            prior = Path(os.environ["SUPER_GIT_PARITY_BASE"])
            if (not prior.is_absolute() or prior.is_symlink() or not prior.is_file()
                    or not os.access(prior, os.X_OK) or prior.samefile(CATALOG)):
                raise SystemExit("Provide an absolute path to a separate trusted baseline catalog helper.")
            self.previous = prior

    def read(self, tree, scope=None, *, binary=CATALOG, **options):
        request = dict(path=str(tree), **options)
        if scope is not None:
            request["discovery_root"] = str(scope)
        env = dict(PATH=os.environ["PATH"], HOME=str(self.home), XDG_CONFIG_HOME=str(self.home),
                   GIT_CONFIG_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0", GIT_ALLOW_PROTOCOL="",
                   GIT_NO_LAZY_FETCH="1", TMPDIR=str(self.root.parent))
        # Fixture setup deliberately changes branches, settings and pointers.
        # Compare all Git internals and worktree files around each read alone.
        before = snapshot(self.root)
        try:
            result = subprocess.run([binary], cwd=self.home, env=env, input=json.dumps(request).encode(),
                                    capture_output=True, check=True, timeout=15)
        finally:
            assert not self.sentinel.exists(), "An external command ran"
            assert snapshot(self.root) == before, "A catalog read changed Git or working files"
        assert not result.stderr and CANARY.encode() not in result.stdout
        self.calls += 1
        return json.loads(result.stdout)

    def refuse(self, tree, scope=None, **options):
        reply = self.read(tree, scope, **options)
        assert not reply["ok"] and not reply.get("data")
        reason = reply["error"]["message"]
        assert reason and str(self.root) not in reason
        self.refusals += 1
        return reason.lower()

    def compare(self, scope, trees, entries, previous_refused=False):
        for tree, entry in zip(trees, entries):
            direct = dict(selected=str(tree), entries=entries)
            scoped = dict(selected=str(tree), entries=[entry])
            assert self.read(tree)["data"] == direct
            assert self.read(tree, scope)["data"] == scoped
            assessed = self.read(tree, scope, assess=True)["data"]
            proof = assessed["proof"]
            assert isinstance(proof, str) and proof
            assert assessed == dict(scoped, needs_review=False, proof=proof)
            assert self.read(tree, scope, review_proof=proof)["data"] == assessed
            if self.previous and previous_refused:
                assert self.read(tree, binary=self.previous)["data"] == direct
                assert "settings" in self.refuse(tree, scope, binary=self.previous)
                self.old_direct_only += 1
            self.comparisons += 1


def family(scope, relative):
    main, linked = scope / "Harbor", scope / "별빛 산책"
    checkout(main)
    mode = "--relative-paths" if relative else "--no-relative-paths"
    git(main, "worktree", "add", mode, "-q", "-b", "review/harbor", str(linked))
    pointer = (linked / ".git").read_text().strip()
    assert pointer.startswith("gitdir: ") and Path(pointer[8:]).is_absolute() != relative
    (linked / "guide.md").write_text("Staged revision\n")
    git(linked, "add", "guide.md")
    (linked / "guide.md").write_text("Working revision\n")
    (linked / "sketch.txt").write_text("Untracked\n")
    return main, linked


def configure(main):
    config = main / ".git/config"
    for key, value in PREFERENCES:
        git(main, "config", "--add", key, value)
    assert '[notes "rewrite"]' in config.read_text()
    for repeated in ("notes.rewriteRef", "submodule.active"):
        actual = git(main, "config", "--get-all", repeated).decode().splitlines()
        assert actual == [v for k, v in PREFERENCES if k == repeated]


def verify_preferences(checks, scope, relative):
    main, linked = family(scope, relative)
    trees = (main, linked)
    entries = checks.read(main)["data"]["entries"]
    assert len(entries) == 2
    for tree, entry in zip(trees, entries):
        assert entry["path"] == str(tree) and entry["available"]
        assert entry["main"] == (tree == main) and entry["name"] == main.name
        assert entry["git_dir"] == git(tree, "rev-parse", "--absolute-git-dir").decode().strip()
        assert entry["branch"] == git(tree, "symbolic-ref", "--short", "HEAD").decode().strip()
        for key in ("family", "instance"):
            assert entry[key] and entry[key] == entries[0][key]

    config = main / ".git/config"
    clean = config.read_bytes()
    # Test each key independently, then the combination Git actually writes.
    # In particular notes.rewrite.amend has a subsection, not a dotted key.
    for key, value in PREFERENCES:
        config.write_bytes(clean)
        git(main, "config", key, value)
        checks.compare(scope, trees, entries)
    config.write_bytes(clean)
    configure(main)
    checks.compare(scope, trees, entries, previous_refused=True)

    before = checks.read(linked, scope, assess=True)["data"]["proof"]
    git(main, "config", "push.autoSetupRemote", "false")
    checks.refuse(linked, scope, review_proof=before)
    for mode in ("overwrite", "ignore", "cat_sort_uniq"):
        git(main, "config", "notes.rewriteMode", mode)
        checks.compare(scope, trees, entries)
    return trees, entries


def verify_review(checks, scope, trees, entries):
    main, linked = trees
    config = main / ".git/config"
    normal = config.read_bytes()
    git(main, "config", "demo.color", CANARY)
    for tree, entry in zip(trees, entries):
        assert checks.read(tree)["data"]["entries"] == entries
        checks.refuse(tree, scope)
        pending = checks.read(tree, scope, assess=True)["data"]
        proof = pending["proof"]
        assert proof and pending == dict(selected=str(tree), entries=[], needs_review=True, proof=proof)
        reviewed = checks.read(tree, scope, review_proof=proof)["data"]
        assert reviewed == dict(pending, entries=[entry], needs_review=False)
        checks.refuse(tree, scope, review_proof=proof + "0")
        checks.refuse(tree, scope, review_proof=None)
        checks.refuse(tree, scope, assess=True, review_proof=proof)
        checks.refuse(main if tree == linked else linked, scope, review_proof=proof)
        checks.refuse(tree, checks.root, review_proof=proof)

    # A reviewed linked checkout still needs its reciprocal metadata inside
    # the same root. Never turn a review into authorization to follow a link.
    stale = checks.read(linked, scope, assess=True)["data"]["proof"]
    alias = scope / "Shortcut"
    alias.symlink_to(linked, target_is_directory=True)
    for tree, parent in ((linked, linked), (alias, scope)):
        checks.refuse(tree, parent, assess=True)
        checks.refuse(tree, parent, review_proof=stale)

    # Keep the canonical checkout and local instance unchanged. The previous
    # decision still expires if only a setting or branch label changes.
    git(main, "config", "demo.color", "blue")
    checks.refuse(linked, scope, review_proof=stale)
    stale = checks.read(linked, scope, assess=True)["data"]["proof"]
    git(linked, "branch", "-m", "review/renamed")
    checks.refuse(linked, scope, review_proof=stale)
    fresh = checks.read(linked, scope, assess=True)["data"]["proof"]
    assert checks.read(linked, scope, review_proof=fresh)["data"]["entries"] == [
        dict(entries[1], branch="review/renamed")]
    config.write_bytes(normal)
    checks.refuse(linked, scope, review_proof=fresh)

    # Both values are admissible in a private config, but only one was
    # present when the user saw the candidate.
    git(main, "config", "extensions.worktreeConfig", "true")
    git(linked, "config", "--worktree", "user.name", CANARY)
    stale = checks.read(linked, scope, assess=True)["data"]["proof"]
    git(linked, "config", "--worktree", "user.name", "Route Editor")
    checks.refuse(linked, scope, review_proof=stale)
    assert checks.read(linked, scope)["data"]["entries"] == [dict(entries[1], branch="review/renamed")]


def verify_refusals(checks, scope, trees):
    main, linked = trees
    config = main / ".git/config"
    normal = config.read_bytes()
    git(main, "config", "demo.color", "blue")
    pending = checks.read(linked, scope, assess=True)["data"]["proof"]
    unknown = config.read_bytes()

    # A neutral setting before a dangerous or malformed one must never
    # short-circuit the remaining checks. Restore before any Git setup call.
    tool = checks.home / CANARY
    tool.write_text(f"#!/bin/sh\n: > {shlex.quote(str(checks.sentinel))}\nexit 1\n")
    tool.chmod(0o700)
    command = shlex.quote(str(tool))
    rejected = (
        '[notes]\n rewrite.amend = true',
        '[notes]\n rewriteMode = invalid',
        '[notes]\n rewriteRef = refs/heads/other',
        '[submodule]\n active = !' + command,
        '[push]\n autoSetupRemote = maybe',
        '[core]\n whitespace = tabwidth=0',
        '[include]\n path = ' + CANARY,
        '[credential]\n helper = !' + command,
        '[core]\n fsmonitor = ' + command,
        '[core]\n hooksPath = ' + str(checks.home),
        '[alias]\n inspect = !' + command,
        '[filter "notes"]\n clean = ' + command,
    )
    for extra in rejected:
        config.write_bytes(unknown + b"\n" + extra.encode() + b"\n")
        checks.refuse(linked)
        checks.refuse(linked, scope)
        checks.refuse(linked, scope, assess=True)
        checks.refuse(linked, scope, review_proof=pending)
    config.write_bytes(normal)


def verify_replacement(checks, scope):
    # Keep the previous directory alive so a path, branch, commit and
    # identical config cannot masquerade as the same checkout instance.
    tree = scope / "Routes"

    def create():
        checkout(tree)
        git(tree, "config", "demo.color", "blue")
        return git(tree, "rev-parse", "HEAD"), (tree / ".git/config").read_bytes()

    original = create()
    old = checks.read(tree, scope, assess=True)["data"]["proof"]
    prior, = checks.read(tree, scope, review_proof=old)["data"]["entries"]
    tree.rename(scope / "retired")
    assert create() == original
    checks.refuse(tree, scope, review_proof=old)
    fresh = checks.read(tree, scope, assess=True)["data"]["proof"]
    current, = checks.read(tree, scope, review_proof=fresh)["data"]["entries"]
    assert prior["instance"] != current["instance"]
    assert prior["member_id"] != current["member_id"]
    assert dict(prior, instance=current["instance"], member_id=current["member_id"]) == current


def verify_missing_admin(checks, scope):
    main, linked = family(scope, False)
    admin = Path(git(linked, "rev-parse", "--absolute-git-dir").decode().strip())
    proof = checks.read(linked, scope, assess=True)["data"]["proof"]
    admin.rename(checks.root / "quarantine")
    assert checks.read(main)["data"] == checks.read(main, scope)["data"]
    for reason in (checks.refuse(linked), checks.refuse(linked, scope),
                   checks.refuse(linked, scope, assess=True)):
        assert "missing" in reason and "metadata" in reason, reason
    checks.refuse(linked, scope, review_proof=proof)
    assert not admin.exists()


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    checks = Checks(output)
    for style in ("absolute", "relative"):
        scope = checks.root / style
        trees, entries = verify_preferences(checks, scope, style == "relative")
        verify_review(checks, scope, trees, entries)
        verify_refusals(checks, scope, trees)
    verify_replacement(checks, checks.root / "replaced")
    verify_missing_admin(checks, checks.root / "broken")
    result = dict(git=git(checks.root, "--version").decode().strip(), reads=checks.calls,
                  exact_comparisons=checks.comparisons, refused=checks.refusals,
                  baseline_direct_only=checks.old_direct_only, unchanged=True, external_command=False)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {checks.comparisons} direct/scoped matches and {checks.refusals} refusals "
          f"in {checks.calls} read-only requests. No sentinel ran.")


if __name__ == "__main__":
    run(qa_output())
