"""Check the packaged macOS read-only candidate against independent Git observations.

Run python3 -I -B tests/verify_commit_contents.py --binary <release executable>.
The worktree reader must never see the host's saved draft or issue an approval.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_workspace_changes import Checks, NOTE, member, organizer, practice, rows


def candidate(page, row, **extra):
    request = dict(kind="candidate", snapshot=page["snapshot"], row=row, **extra)
    return {"Changes": {"request": request}}


def expect(qa, label, pin, page, row, **assessment):
    # Exact equality excludes leaked file contents, author/config, a draft,
    # execution flags and approval IDs, including on blocked comparisons.
    result = qa.call(label, pin, candidate(page, row))
    assert result == dict(kind="candidate", snapshot=page["snapshot"], row=row,
                          head=page["head"], branch=page["branch"], message=None,
                          assessment=assessment), label


def reviewed(qa, label, tree, pin, page, mixed):
    assert rows(page) == [("A ", "guide.md", None), ("MM" if mixed else "M ", "map.txt", None),
                          ("??", NOTE, None)]
    assert page["head"] == qa.git(tree, "rev-parse", "HEAD").decode().strip()
    assert page["branch"] == qa.git(tree, "symbolic-ref", "--short", "HEAD").decode().strip()
    blob = qa.git(tree, "rev-parse", ":map.txt").decode().strip()
    assert blob != qa.git(tree, "rev-parse", "HEAD:map.txt").decode().strip()
    disk = qa.git(tree, "hash-object", "--no-filters", "--", "map.txt").decode().strip()
    assert (disk != blob) == mixed
    # Plain Git diff can refresh the stat cache after the working bytes
    # return to their staged value, invalidating our own list snapshot.
    index = tree / ".git/index"
    before = index.read_bytes(), index.stat().st_mtime_ns
    flags = ("-c", "diff.autoRefreshIndex=false", "diff", "--full-index", "--no-ext-diff", "--no-textconv")
    staged = qa.git(tree, *flags, "--cached", "--", "map.txt").decode()
    working = qa.git(tree, *flags, "--", "map.txt").decode()
    assert (index.read_bytes(), index.stat().st_mtime_ns) == before
    assert staged and bool(working) == mixed
    expect(qa, label, pin, page, 1, state="limited", reason="boundary", blob=blob,
           patch=staged, excluded_patch=working, remaining=["guide.md"],
           excluded=["map.txt", NOTE] if mixed else [NOTE])


def scope(qa, tree, checkout, page):
    pin = member(checkout)
    request = candidate(page, 1)
    qa.call("folder has no grant", {"Folder": str(tree)}, request, reject=True, protocol=True)
    qa.call("history worker", pin, request, worker=True, reject=True, protocol=True)
    bounded = member(checkout)
    bounded["Member"]["boundary"] = str(qa.repos)
    qa.call("practice boundary", bounded, request, reject=True, protocol=True)
    qa.call("wrong identity", member(dict(checkout, identity="0" * 64)), request, reject=True)
    qa.call("wrong snapshot", pin, candidate(dict(page, snapshot="0" * 64), 1), reject=True)
    qa.call("untracked", pin, candidate(page, 2), reject=True)
    qa.call("absent row", pin, candidate(page, len(page["rows"])), reject=True)
    expect(qa, "staged addition", pin, page, 0, state="blocked", reason="files")
    forged = dict(rows=[1], path="map.txt", message="Not a draft", author="Fixture",
                  blob=page["head"], plan_id="unknown", approved=True, execute=True)
    for key, value in forged.items():
        qa.call("forged " + key, pin, candidate(page, 1, **{key: value}),
                reject=True, protocol=True)

    # Same branch, HEAD, file bytes and index, but a distinct checkout instance.
    other = qa.repos / "Another map"
    shutil.copytree(tree, other, symlinks=True)
    second = qa.grant("other grant", other)
    assert second["member_id"] != checkout["member_id"]
    other_page = qa.call("other list", member(second))
    assert rows(other_page) == rows(page) and other_page["head"] == page["head"]
    assert other_page["snapshot"] != page["snapshot"]
    qa.call("wrong target", member(second), request, reject=True)


def inputs(qa, tree, pin, page):
    request = candidate(page, 1)
    index = tree / ".git/index"
    valid = index.read_bytes()
    index.write_bytes(valid[:-1] + bytes([valid[-1] ^ 1]))
    qa.call("invalid index checksum", pin, request, reject=True)
    index.write_bytes(valid)

    # Fixture Git never consumes the worker's HOME. No filter should run
    # even when its attributes match the very file selected for review.
    rule = tree / ".git/info/attributes"
    rule.parent.mkdir(exist_ok=True)
    rule.write_bytes(b"map.txt filter=guard\n")
    command = json.dumps(f": > {shlex.quote(str(qa.marker))}; exit 1", ensure_ascii=False)
    config = qa.home / ".gitconfig"
    config.write_text(f'[filter "guard"]\n clean = {command}\n required = true\n', encoding="utf-8")
    qa.call("active external filter", pin, request, reject=True)
    config.write_bytes(b"# empty fixture settings\n")
    rule.write_bytes(b"# no rules\n")
    assert qa.call("restored inputs", pin) == page


def versions(qa, tree, pin, page):
    # Neither the row number nor the two porcelain letters identify a blob.
    old = candidate(page, 1)
    qa.git(tree, "add", "--", "map.txt")
    (tree / "map.txt").write_bytes(b"Newer working edit\n")
    newer = qa.call("same MM list", pin)
    assert rows(newer) == rows(page) and newer["snapshot"] != page["snapshot"]
    qa.call("stale MM", pin, old, reject=True)
    reviewed(qa, "new index version", tree, pin, newer, mixed=True)

    # Moving the symbolic branch alone must also invalidate the observation.
    qa.git(tree, "branch", "same-tip")
    qa.git(tree, "symbolic-ref", "HEAD", "refs/heads/same-tip")
    moved = qa.call("same tip list", pin)
    assert moved["branch"] == "same-tip" and moved["head"] == newer["head"]
    assert rows(moved) == rows(newer) and moved["snapshot"] != newer["snapshot"]
    qa.call("stale branch", pin, candidate(newer, 1), reject=True)

    (tree / "map.txt").write_bytes(qa.git(tree, "show", ":map.txt"))
    staged = qa.call("no working edit list", pin)
    qa.call("working side changed", pin, candidate(moved, 1), reject=True)
    reviewed(qa, "staged only", tree, pin, staged, mixed=False)

    # A valid staged text patch must not disguise an unreadable working side.
    (tree / "map.txt").write_bytes(b"binary\0sample\n")
    mixed = qa.call("binary working list", pin)
    assert rows(mixed) == rows(page)
    expect(qa, "binary working", pin, mixed, 1, state="unknown", reason="evidence")
    qa.git(tree, "add", "--", "map.txt")
    binary = qa.call("binary list", pin)
    assert rows(binary) == rows(staged)
    expect(qa, "binary", pin, binary, 1, state="unknown", reason="evidence")

    (tree / "map.txt").write_bytes(qa.git(tree, "show", "HEAD:map.txt"))
    qa.git(tree, "add", "--", "map.txt")
    qa.git(tree, "mv", "--", "map.txt", "new map.txt")
    renamed = qa.call("renamed list", pin)
    row = rows(renamed).index(("R ", "new map.txt", "map.txt"))
    expect(qa, "rename", pin, renamed, row, state="blocked", reason="files")


def verify(binary):
    qa = Checks(binary, apple=False)
    tree, _, _, linked, *_ = organizer.members(qa.profile)
    checkout = qa.grant("main grant", tree)
    pin = member(checkout)
    page = qa.call("initial list", pin)
    assert checkout["main"] and page["head"] == practice.HEADS["Map 1k"]
    reviewed(qa, "mixed versions", tree, pin, page, mixed=True)
    scope(qa, tree, checkout, page)
    inputs(qa, tree, pin, page)
    versions(qa, tree, pin, page)

    (linked / "garden.txt").write_bytes(b"Edited in a linked checkout\n")
    qa.git(linked, "add", "--", "garden.txt")
    secondary = member(qa.grant("linked grant", linked))
    linked_page = qa.call("linked list", secondary)
    assert rows(linked_page) == [("M ", "garden.txt", None)]
    expect(qa, "linked outside review scope", secondary, linked_page, 0,
           state="blocked", reason="layout")

    report = dict(executable_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  git=qa.git(qa.home, "--version").decode().strip(), cases=qa.cases)
    with (qa.base / "evidence.json").open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2)
    refused = sum(case["rejected"] for case in qa.cases.values())
    print(f"{len(qa.cases)} packaged worker probes, {refused} refusals, "
          "all fingerprints unchanged, no filter invoked.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS and enable assertions to run this check.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
