"""Check the packaged macOS working review against git add in a private copy.

Run python3 -IB tests/verify_working_review.py after packaging the standard app.
No working review can apply an edit or issue a token.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_workspace_changes import Checks, fingerprint, member, organizer, practice, rows


MIXED = "map.txt"
EXECUTABLE = "tools/route.sh"
EXCLUDED = "other.txt"
SPARES = [f"trail-{i}.txt" for i in range(6)]
GAP = b"middle\n" * 14
HEAD = b"A0\n" + GAP + b"B0\n"
WORKING = b"A2 working\n" + GAP + b"B1 working\n"


def fixture(qa):
    tree = qa.repos / "standalone" / "Review"
    (tree / "tools").mkdir(parents=True)
    qa.git(tree, "init", "--template=", "--initial-branch=main", "--object-format=sha1", "-q")
    (tree / MIXED).write_bytes(HEAD)
    (tree / EXECUTABLE).write_bytes(b"route one\n")
    (tree / EXECUTABLE).chmod(0o755)
    for name in [EXCLUDED, "staged.txt", *SPARES]:
        (tree / name).write_bytes(b"original\n")
    qa.git(tree, "add", "--", ".")
    qa.git(tree, "-c", "user.name=Builder", "-c", "user.email=builder@example.invalid",
           "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "Prepare the routes")

    (tree / EXCLUDED).write_bytes(b"Unselected index\n")
    (tree / "staged.txt").write_bytes(b"Staged only\n")
    (tree / "added.txt").write_bytes(b"Staged addition\n")
    # Prepare a second legitimate index before granting the reader anything.
    # Switching the fixture later must not require a live staging operation.
    (tree / MIXED).write_bytes(b"Different staged version\n" + GAP + b"B0\n")
    qa.git(tree, "add", "--", MIXED, EXCLUDED, "staged.txt", "added.txt")
    shutil.copyfile(tree / ".git/index", qa.base / "next-index")
    (tree / MIXED).write_bytes(b"A1 staged\n" + GAP + b"B0\n")
    qa.git(tree, "add", "--", MIXED)
    (tree / MIXED).write_bytes(WORKING)
    (tree / EXECUTABLE).write_bytes(b"route two\nroute three\n")
    (tree / EXCLUDED).write_bytes(b"Unselected working\n")
    (tree / "untracked.txt").write_bytes(b"Untracked only\n")
    for name in SPARES:
        (tree / name).write_bytes(b"updated route\n")
    return tree


def operation(page, indices, **extra):
    return {"Changes": {"request": dict(kind="working", snapshot=page["snapshot"], rows=indices, **extra)}}


def position(page, name):
    i, = [i for i, (_, path, _) in enumerate(rows(page)) if path == name]
    return i


def oracle(qa, tree, names):
    # Even git diff can refresh index metadata. Keep all patch reads, object
    # writes, index locks and the work tree itself inside an independent copy.
    original = fingerprint(tree)
    with tempfile.TemporaryDirectory(dir=qa.base, prefix="add-oracle-") as tmp:
        home = Path(tmp)
        copy = home / "copy"
        shutil.copytree(tree, copy, symlinks=True)
        admin = copy / ".git"
        assert not any(p.is_symlink() for p in copy.rglob("*"))
        assert not (admin / "objects/info/alternates").exists()
        env = practice.isolated(home)
        env.update(GIT_DIR=str(admin), GIT_WORK_TREE=str(copy), GIT_INDEX_FILE=str(admin / "index"),
                   GIT_OBJECT_DIRECTORY=str(admin / "objects"), LC_ALL="C")
        executable = practice.git_executable(env["PATH"])

        def git(*args):
            return subprocess.check_output(
                [executable, "--literal-pathspecs", "-c", "core.hooksPath=/dev/null",
                 "-c", "core.fsmonitor=false", "-c", "diff.autoRefreshIndex=false",
                 "-c", "core.quotePath=false", *args],
                cwd=copy, env=env, stdin=subprocess.DEVNULL, timeout=30)

        def entries():
            result = {}
            for row in git("ls-files", "--stage", "-z").split(b"\0")[:-1]:
                info, name = row.decode().split("\t", 1)
                mode, blob, stage = info.split()
                assert stage == "0" and name not in result
                result[name] = (mode, blob)
            return result

        assert git("rev-parse", "--absolute-git-dir").decode().strip() == str(admin)
        assert (admin / "index").read_bytes() == (tree / ".git/index").read_bytes()
        before = entries()
        flags = ("diff", "--full-index", "--no-ext-diff", "--no-textconv")
        working = {name: git(*flags, "--", name).decode() for name in names}
        staged = {name: git(*flags, "--cached", "--", name).decode() for name in names}
        git("add", "--", *names)
        after = entries()
        assert set(before) == set(after)
        assert {name for name in before if before[name] != after[name]} == set(names)
        assert EXCLUDED in before and EXCLUDED not in names and "untracked.txt" not in after
        expected = []
        for name in names:
            mode, new_blob = after[name]
            assert mode == before[name][0] and mode in ("100644", "100755")
            assert git("cat-file", "blob", new_blob) == (tree / name).read_bytes()
            assert working[name] and not git(*flags, "--", name)
            expected.append(dict(path=name, mode=mode, index_blob=before[name][1],
                                 working_blob=new_blob, patch=working[name], staged_patch=staged[name] or None))
    assert fingerprint(tree) == original
    return expected


def reviewed(qa, label, tree, pin, page, names):
    request = operation(page, [position(page, name) for name in names])
    expected = oracle(qa, tree, names)
    reply = qa.call(label, pin, request)
    # A profile message, command, path of an unselected file or approval ID
    # must never accompany this read-only result.
    assert reply == dict(**request["Changes"]["request"], head=page["head"],
                         branch=page["branch"], files=expected), label
    return reply


def scope(qa, tree, checkout, page):
    pin = member(checkout)
    index = position(page, MIXED)
    request = operation(page, [index])
    qa.call("no folder authority", {"Folder": str(tree)}, request, reject=True, protocol=True)
    qa.call("no ordinary worker", pin, request, reject=True, worker=True, protocol=True)
    bounded = member(checkout)
    bounded["Member"]["boundary"] = str(qa.repos)
    qa.call("practice boundary", bounded, request, reject=True, protocol=True)
    for field in ("identity", "instance", "member_id"):
        qa.call("wrong " + field, member(dict(checkout, **{field: "0" * 64})), request, reject=True)
    for field in ("path", "target", "scope", "branch", "head", "row", "index_blob", "working_blob",
                  "mode", "approval", "approved", "execute", "plan_id", "message", "command"):
        qa.call("forged " + field, pin, operation(page, [index], **{field: True}),
                reject=True, protocol=True)
    for label, picks in [
        ("empty", []), ("duplicate", [index, index]), ("absent", [index, len(rows(page))]),
        ("nine", [position(page, name) for name in [MIXED, EXECUTABLE, EXCLUDED, *SPARES]]),
        ("staged", [position(page, "staged.txt")]), ("addition", [position(page, "added.txt")]),
        ("untracked after valid", [index, position(page, "untracked.txt")]),
    ]:
        qa.call(label, pin, operation(page, picks), reject=True)
    qa.call("malformed rows", pin, operation(page, [-1]), reject=True, protocol=True)
    for name, value in (("short", "a"), ("other", "f" * 64)):
        qa.call(name + " snapshot", pin, operation(dict(page, snapshot=value), [index]), reject=True)

    batch = qa.call("discovery", {"Folder": str(tree.parent)}, {"Scan": dict(prior=None, expected=None)},
                    worker=True)
    scoped, = [entry for entry in batch["entries"] if entry["path"] == str(tree)]
    assert scoped["scope"] and scoped["member_id"] == checkout["member_id"]
    scoped_page = qa.call("scoped list", member(scoped))
    assert rows(scoped_page) == rows(page)
    qa.call("no discovery grant", member(scoped), operation(scoped_page, [index]), reject=True)

    linked = organizer.members(qa.profile)[3]
    (linked / "garden.txt").write_bytes(b"Another garden\n")
    link = qa.grant("linked grant", linked)
    linked_page = qa.call("linked list", member(link))
    assert not link["main"] and rows(linked_page) == [(" M", "garden.txt", None)]
    qa.call("linked target", member(link), operation(linked_page, [0]), reject=True)

    # A different checkout with identical refs, working files and index is
    # independently reviewable but cannot consume the first snapshot.
    other = qa.repos / "Twin"
    shutil.copytree(tree, other)
    twin = qa.grant("twin grant", other)
    twin_page = qa.call("twin list", member(twin))
    assert twin["member_id"] != checkout["member_id"] and twin_page["head"] == page["head"]
    assert rows(twin_page) == rows(page) and twin_page["snapshot"] != page["snapshot"]
    qa.call("foreign snapshot", member(twin), request, reject=True)
    reviewed(qa, "twin own snapshot", other, member(twin), twin_page, [MIXED])


def denials(qa, tree, pin, page):
    index = tree / ".git/index"
    request = operation(page, [position(page, EXECUTABLE), position(page, MIXED)])
    for name in ("index.lock", "HEAD.lock", "refs/heads/main.lock", "packed-refs.lock", "config.lock"):
        lock = tree / ".git" / name
        lock.touch(exist_ok=False)
        qa.call(name, pin, request, reject=True)
        lock.unlink()
    data = index.read_bytes()
    index.write_bytes(data[:-1] + bytes([data[-1] ^ 1]))
    qa.call("invalid index checksum", pin, request, reject=True)
    index.write_bytes(data)
    assert qa.call("restored index", pin) == page

    path = tree / MIXED
    for label, content in (("reverts HEAD", HEAD), ("binary", b"binary\0test\n"),
                           ("invalid UTF-8", b"invalid\xff\n"), ("large patch", b"x" * (1024 * 1024 + 10))):
        path.write_bytes(content)
        assert qa.call(label + " list", pin) == page
        qa.call(label, pin, request, reject=True)
    path.write_bytes(WORKING)
    path.chmod(0o755)
    qa.call("mode changed", pin, request, reject=True)
    path.chmod(0o644)
    alias = qa.base / "alias"
    os.link(path, alias)
    qa.call("hard link", pin, request, reject=True)
    alias.unlink()

    # The synthetic driver's marker is checked by Checks.call on all exits.
    # No oracle runs while the active filter configuration is present.
    rule = tree / ".git/info/attributes"
    rule.parent.mkdir(exist_ok=True)
    rule.write_bytes(b"map.txt filter=guard\n")
    command = json.dumps(f": > {shlex.quote(str(qa.marker))}; exit 1", ensure_ascii=False)
    (qa.home / ".gitconfig").write_text(f'[filter "guard"]\n clean = {command}\n required = true\n')
    qa.call("active external filter", pin, request, reject=True)


def verify(binary):
    qa = Checks(binary, apple=False)
    tree = fixture(qa)
    checkout = qa.grant("direct grant", tree)
    pin = member(checkout)
    page = qa.call("initial list", pin)
    assert checkout["main"] and not checkout.get("scope")
    assert page["head"] == qa.git(tree, "rev-parse", "HEAD").decode().strip() and page["branch"] == "main"
    assert ("MM", MIXED, None) in rows(page) and (" M", EXECUTABLE, None) in rows(page)
    assert ("MM", EXCLUDED, None) in rows(page)
    pair = [EXECUTABLE, MIXED]
    first = reviewed(qa, "two selected", tree, pin, page, pair)
    script, mixed = first["files"]
    assert first["rows"][0] > first["rows"][1]
    assert script["mode"] == "100755" and script["staged_patch"] is None
    assert mixed["mode"] == "100644" and mixed["patch"].count("\n@@ -") == 2
    assert "-A0\n+A1 staged\n" in mixed["staged_patch"] and "+B1" not in mixed["staged_patch"]
    assert "-A1 staged\n+A2 working\n" in mixed["patch"] and "-B0\n+B1 working\n" in mixed["patch"]
    reviewed(qa, "eight selected", tree, pin, page, pair + SPARES)
    scope(qa, tree, checkout, page)

    # The list binds statuses, not the mutable contents behind an M row.
    # A fresh review of the same positions must observe the new disk bytes.
    changed = WORKING.replace(b"A2", b"A3")
    assert len(changed) == len(WORKING) and changed != WORKING
    (tree / MIXED).write_bytes(changed)
    assert qa.call("same-size list", pin) == page
    second = reviewed(qa, "same-size review", tree, pin, page, pair)
    assert second["files"][0] == script
    fresh = second["files"][1]
    assert fresh["index_blob"] == mixed["index_blob"] and fresh["staged_patch"] == mixed["staged_patch"]
    assert fresh["working_blob"] != mixed["working_blob"] and "+A3 working\n" in fresh["patch"]
    assert "+A2 working\n" not in fresh["patch"]

    (qa.base / "next-index").replace(tree / ".git/index")
    next_page = qa.call("index drift list", pin)
    assert rows(next_page) == rows(page) and next_page["snapshot"] != page["snapshot"]
    qa.call("stale index", pin, operation(page, first["rows"]), reject=True)
    updated = reviewed(qa, "new index review", tree, pin, next_page, pair)
    assert updated["files"][1]["index_blob"] != fresh["index_blob"]
    assert updated["files"][1]["working_blob"] == fresh["working_blob"]
    denials(qa, tree, pin, next_page)

    evidence = dict(executable_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                    git=qa.git(qa.home, "--version").decode().strip(), cases=qa.cases)
    with (qa.base / "evidence.json").open("x", encoding="utf-8") as stream:
        json.dump(evidence, stream, indent=2)
    refused = sum(case["rejected"] for case in qa.cases.values())
    print(f"{len(qa.cases)} packaged working review probes, {refused} refusals, "
          "private git add matched, all fingerprints unchanged, no filter invoked.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS with Python assertions enabled.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    verify(parser.parse_args().binary.resolve(strict=True))
