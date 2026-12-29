"""Contrast a discovered main with a usable Workspace member on macOS.

Set SUPER_GIT_DOGFOOD_ROOT to a private external directory. Run
python3 -IB tests/verify_selected_boundary.py [--binary <standard release>].
Test the ordinary worker boundary and hidden Organizer on the same family.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from verify_reader import Checks, check_page, practice
from verify_staged_boundary import FAILED, LIST
import organizer
import primary_check


FAMILY = {"Family": {"boundary": None}}
SCAN = {"Scan": dict(prior=None, expected=None)}
MISSING = ("Cannot verify a linked worktree folder. It may be missing, moved, unreadable "
           "or redirected. Check the family in a trusted Git tool.")
INVALID = "Unsupported or invalid Git settings. Check the local configuration in a trusted tool."
CHANGED = "The checkout or its settings changed. Reopen the folder."
STANDALONE = "Choose an exact, standalone checkout without linked worktrees."


def member(entry):
    return {"Member": dict(id=0, checkout=entry, boundary=None)}


def read(entry):
    return {"Read": dict(identity=entry["identity"],
                         request=dict(repo=0, scope="HEAD", offset=0, mode="page", snapshot=None))}


class DisconnectedFamily(primary_check.Fixture):
    slots = (("absent", False), ("healthy", False), ("locked", True),
             ("marker", False), ("moved", False), ("offline", True))


def verify(binary):
    qa = Checks(binary)
    base = qa.root / "organizer/v1"
    base.mkdir(parents=True)
    fixture = Path(tempfile.mkdtemp(prefix="main-check-", dir=base))
    for name in ("home", "other", "profile"):
        (fixture / name).mkdir()
    root = fixture / "repos"
    main = root / "Atlas"
    main.mkdir(parents=True)
    links = root / "siblings"
    away = fixture / "away"
    links.mkdir()
    away.mkdir()
    qa.env.update(GIT_CEILING_DIRECTORIES=str(fixture), GIT_COMMITTER_NAME="Builder",
                  GIT_COMMITTER_EMAIL="builder@example.invalid", GIT_COMMITTER_DATE="1701000000 +0000")
    qa.git(main, "init", "-q", "--initial-branch=trunk", "--object-format=sha1", "--template=")
    subprocess.run([practice.git_executable(qa.env["PATH"]), "fast-import", "--quiet", "--done"],
                   cwd=main, env=qa.env, input=primary_check.history(1000),
                   check=True, capture_output=True, timeout=45)
    qa.git(main, "read-tree", "-m", "-u", "HEAD")
    names = ("healthy", "absent", "locked", "offline", "moved", "marker")
    for name in names:
        qa.git(main, "-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "-b",
               name, str(links / name), "HEAD~1")
    for name in ("locked", "offline"):
        qa.git(main, "worktree", "lock", str(links / name))
    edges = [line.split() for line in qa.git(main, "rev-list", "--topo-order", "--parents",
                                              "HEAD", "--").splitlines()]
    assert len(edges) == 1000 and edges[0][0] == "d147d4843aa8305cdfacf32da0c6d25e728eeb7b"
    paths = {str(main), *(str(links / name) for name in names)}
    parent, folder = {"Folder": str(root)}, {"Folder": str(main)}
    env = practice.isolated(qa.home)
    env.pop("GIT_CONFIG_GLOBAL")
    env.update(LC_ALL="C", GIT_PAGER="cat", GIT_TRACE2="0", GIT_TRACE2_EVENT="0",
               GIT_TRACE2_PERF="0", GIT_NO_REPLACE_OBJECTS="1")
    counts = dict(ok=0, denied=0, wrong_role=0)

    def worker(source, operation, *, deny=None, mode="--worker"):
        result = subprocess.run([qa.binary, mode], cwd=qa.home, env=env, capture_output=True,
                                input=json.dumps([source, operation]).encode(), timeout=45)
        assert not any(qa.home.iterdir()), "The reader left state in its private home."
        if mode != "--worker":
            assert result.returncode == 1 and not result.stdout and result.stderr.strip() == FAILED.encode()
            counts["wrong_role"] += 1
            return
        assert result.returncode == 0 and not result.stderr
        response = json.loads(result.stdout)
        if deny is not None:
            assert response == {"Err": deny}, (deny, response.get("Err"))
            counts["denied"] += 1
            return
        assert set(response) == {"Ok"}, response.get("Err")
        counts["ok"] += 1
        return response["Ok"]

    def scan(expected):
        result = worker(parent, SCAN)
        assert result["root"] == str(root) and result["root_id"]
        assert result["partial"] is result["next"] is None and result["remaining"] == 0
        assert result["checked"] == len(result["entries"]) == len(expected)
        assert not result["issues"] and not result["issue_count"]
        assert {c["path"] for c in result["entries"]} == expected
        row, = [c for c in result["entries"] if c["main"]]
        assert row["scope"]["root"] == str(root) and row["scope"]["proof"]
        assert row["identity"] and row["identity"] != direct["identity"]
        for key in ("path", "git_dir", "family", "instance", "member_id", "name", "branch"):
            assert row[key] and row[key] == direct[key], key
        return row, {"Verify": dict(root_id=result["root_id"], entries=[row])}

    with qa.protect(fixture, "healthy"):
        slots = main / ".git/worktrees"
        assert {p.name for p in slots.iterdir() if (p / "locked").is_file()} == {"locked", "offline"}
        family = worker(folder, FAMILY)
        assert len(family) == 7 and {c["path"] for c in family} == paths
        direct, = [c for c in family if c["main"]]
        assert direct["path"] == str(main) and direct["git_dir"] == str(main / ".git")
        assert direct["branch"] == "trunk" and direct["scope"] is None
        assert worker(member(direct), "ReviewFamily") == family
        scoped, registration = scan(paths)
        assert worker(parent, registration) is None
        for row in (direct, scoped):
            repo, = worker(member(row), "Catalog")
            assert repo["available"] and repo["head"] == edges[0][0] and repo["branch"] == "trunk"
            assert repo["identity"] == row["identity"]
            check_page(repo, worker(member(row), read(row)), edges, 0)

    # Every recorded endpoint is still *inside* the approved search root.
    # Move the files elsewhere so an outside-scope refusal cannot mask the
    # distinction between a fresh preview and family-wide verification.
    moves = [(links / name, away / name) for name in ("absent", "locked", "offline", "moved")]
    moves.append((links / "marker/.git", away / "marker"))
    for source, destination in moves:
        source.rename(destination)
    with qa.protect(fixture, "disconnected"):
        worker(folder, FAMILY, deny=MISSING)
        candidate, registration = scan({str(main), str(links / "healthy")})
        assert candidate == scoped
        worker(parent, registration, deny=MISSING)
        worker(member(direct), "ReviewFamily", deny=MISSING)
        for row in (direct, candidate):
            worker(member(row), "Catalog", deny=MISSING)
            worker(member(row), read(row), deny=MISSING)
        worker(member(candidate), "ReviewFamily",
               deny="Cannot verify the selected checkout, linked worktree records or Git settings.")
        worker(folder, "Catalog", deny=STANDALONE)
        worker(folder, read(candidate), deny=STANDALONE)
        worker(member(candidate), LIST, deny=FAILED)
        for role in ("--family-observer", "--worktree-reader", "--main-reader"):
            worker(member(candidate), read(candidate), mode=role)

    # Use the exact checkout just denied by the ordinary worker. Its
    # temporary read must finish and close before any local receipt exists.
    # A subsequent, independently confirmed receipt cannot repair the family.
    example = DisconnectedFamily(fixture, [edge[0] for edge in edges])
    runs = [organizer.launch(example.profile, None, True, fixture / "home", qa.binary,
                             fixture=example, restart=restart) for restart in (False, True)]
    assert runs[0]["temporary"]["matches"] == 300 and runs[1]["temporary"] is None
    with qa.protect(fixture, "main-only receipt"):
        worker(parent, registration, deny=MISSING)
        worker(member(candidate), read(candidate), deny=MISSING)

    # Restore only our synthetic moves before testing shared corruption.
    # Otherwise the earlier linked failure could hide a missing config check.
    for source, destination in moves:
        destination.rename(source)
    with qa.protect(fixture, "reconnected"):
        assert worker(folder, FAMILY) == family
        restored, registration = scan(paths)
        assert worker(parent, registration) is None
    (main / ".git/config").write_bytes(b"[core\nSG_SENTINEL\n")
    with qa.protect(fixture, "invalid shared config"):
        worker(folder, FAMILY, deny="Unsupported or unsafe Git settings prevented verification. "
                                   "Review the family settings in a trusted Git tool.")
        damaged = worker(parent, SCAN)
        assert not damaged["entries"] and damaged["partial"] is None
        assert damaged["checked"] == damaged["issue_count"] == len(paths)
        assert {i["path"] for i in damaged["issues"]} == paths
        assert all(i["reason"] == INVALID for i in damaged["issues"])
        worker(parent, registration, deny=CHANGED)
        worker(member(restored), read(restored), deny=CHANGED)

    print(json.dumps(dict(healthy=7, unavailable=5, discovered=2, checks=counts,
                          temporary=runs[0]["temporary"], receipt_still_restricted=True,
                          restart_without_temporary=True, unchanged=qa.unchanged), sort_keys=True))


if __name__ == "__main__":
    if sys.platform != "darwin" or not __debug__ or not os.environ.get("SUPER_GIT_DOGFOOD_ROOT"):
        raise SystemExit("Use macOS without -O and set a private external SUPER_GIT_DOGFOOD_ROOT.")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    os.umask(0o077)
    verify(parser.parse_args().binary.resolve(strict=True))
