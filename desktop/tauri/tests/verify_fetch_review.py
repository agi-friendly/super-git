"""Verify the standard release's offline review protocol without a remote service."""
import hashlib
import json
import os
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from verify_workspace_changes import Checks, member, practice


def verify():
    if not __debug__ or sys.platform != "darwin" or "SUPER_GIT_DOGFOOD_ROOT" not in os.environ:
        raise SystemExit("Use an explicit external test directory on macOS.")
    qa = Checks(practice.APP, False)
    repo = qa.repos / "Local branch"
    repo.mkdir(mode=0o700)

    def git(*args):
        return qa.git(repo, *args).decode().strip()

    git("init", "-q", "--template=", "-b", "main", "--object-format=sha1")
    git("config", "user.name", "Fixture")
    git("config", "user.email", "fixture@example.invalid")
    (repo / "guide.txt").write_text("original\n")
    git("add", "guide.txt")
    git("commit", "-qm", "Local example")
    head = git("rev-parse", "HEAD")
    (repo / "guide.txt").write_text("staged\n")
    git("add", "guide.txt")
    (repo / "guide.txt").write_text("working\n")
    review = {"FetchReview": {"others": []}}

    def check(label, expected=None):
        entry = qa.grant("open " + label, repo)
        result = qa.call(label, member(entry), review, worker=True)
        raw = json.dumps(result)
        assert all(part not in raw for part in ["https://", "project.git", "plan_id",
                                               "origin_id", "super-secret", str(repo), "SG_SENTINEL"])
        assert (result["blocked"] is None) == bool(expected), label
        if expected:
            assert result["host"] == "code.example.com" and not result["incremental"]
            assert result["transport"] == "https" and result["previous"] is None
            assert result["members"] == [dict(repo=0, branch="main", head=head,
                                              upstream="refs/remotes/origin/main", tip=head)]
        return entry

    check("no upstream")
    url = "https://code.example.com/Team/project.git"
    git("remote", "add", "origin", url)
    git("update-ref", "refs/remotes/origin/main", head)
    git("config", "branch.main.remote", "origin")
    git("config", "branch.main.merge", "refs/heads/main")
    original = check("offline supported", True)
    qa.call("not a worktree operation", member(original), review, reject=True, protocol=True)
    for key in ("credential", "token", "path", "url", "approved", "confirm", "target"):
        injected = {"FetchReview": {"others": [], key: True}}
        qa.call("unknown " + key, member(original), injected, worker=True, reject=True, protocol=True)
    forged = dict(original, member_id="sha256:" + "1" * 64)
    assert qa.call("replaced generation", member(forged), review, worker=True)["blocked"]
    for label, value in [
        ("credential in url", "https://super-secret@code.example.com/Team/project.git"),
        ("synthetic loopback unavailable", "https://127.0.0.1:1234/Team/project.git"),
        ("no local path authority", str(qa.base)),
    ]:
        git("remote", "set-url", "origin", value)
        check(label)
        assert qa.call("stale " + label, member(original), review, worker=True)["blocked"]
    git("remote", "set-url", "origin", url)
    git("config", "remote.origin.fetch", "+refs/heads/*:refs/heads/*")
    check("refspec outside tracking")
    git("config", "remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*")
    check("valid again", True)
    assert git("rev-parse", "HEAD") == head and git("show", ":guide.txt") == "staged"
    assert (repo / "guide.txt").read_bytes() == b"working\n"
    output = dict(cases=qa.cases, binary=hashlib.sha256(practice.APP.read_bytes()).hexdigest())
    (qa.base / "readiness.json").write_text(json.dumps(output, indent=2))
    print(len(qa.cases), "native review probes, no authorization fields or changed Git state.")


if __name__ == "__main__":
    os.umask(0o077)
    verify()
