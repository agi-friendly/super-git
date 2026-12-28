"""Exercise the packaged macOS Workspace Changes workers, without starting the GUI.

Run python3 -I -B tests/verify_workspace_changes.py after packaging. Only
fixture setup and oracles use Git directly. The ordinary reader grants exact checkouts
under an empty home. The worktree reader must observe the fixture's settings.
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
from unittest.mock import patch

TAURI = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TAURI), str(TAURI / "tests")]
import organizer
import practice
from verify_reader import fingerprint


OFFLINE = dict(
    GIT_CONFIG_NOSYSTEM="1", GIT_ATTR_NOSYSTEM="1", GIT_TERMINAL_PROMPT="0",
    GIT_ALLOW_PROTOCOL="", GIT_NO_LAZY_FETCH="1", GIT_NO_REPLACE_OBJECTS="1",
    GIT_OPTIONAL_LOCKS="0", GIT_PAGER="cat", GIT_TRACE2="0",
    GIT_TRACE2_EVENT="0", GIT_TRACE2_PERF="0",
)
LIST = {"Changes": {"request": {"kind": "list"}}}
FAMILY = {"Family": {"boundary": None}}
NOTE = "notes/길 안내.txt"


def member(checkout):
    return {"Member": {"id": 0, "checkout": checkout, "boundary": None}}


def diff(page, path, side):
    row, = [i for i, change in enumerate(page["rows"]) if change["path"] == path]
    request = dict(kind="diff", snapshot=page["snapshot"], row=row, side=side)
    return {"Changes": {"request": request}}


def rows(page):
    assert page["kind"] == "list" and len(page["snapshot"]) == 64
    return [(r["index"] + r["worktree"], r["path"], r["original"]) for r in page["rows"]]


class Checks:
    def __init__(self, binary, apple):
        self.binary = binary
        self.apple = apple
        root = practice.dogfood_root()
        root.mkdir(parents=True, mode=0o700, exist_ok=True)
        self.base = Path(tempfile.mkdtemp(prefix="workspace-changes-", dir=root))
        print(f"Private Workspace Changes evidence: {self.base}", flush=True)
        self.home = self.base / "home"
        self.xdg = self.base / "xdg"
        self.profile = self.base / "profile"
        self.repos = self.base / "repos"
        self.marker = self.home / "SG_SENTINEL"
        for path in (self.home, self.xdg / "git", self.profile, self.repos):
            path.mkdir(parents=True)
        self.env = practice.isolated(self.home)
        if apple:
            # Only opt in on a host with the stock empty system locations.
            # Neither Apple's Git nor its config lookup sees a personal HOME.
            self.env["PATH"] = "/usr/bin"
            for name, path in (("GIT_CONFIG_SYSTEM", "/etc/gitconfig"),
                               ("GIT_ATTR_SYSTEM", "/etc/gitattributes")):
                if os.path.lexists(path):
                    raise SystemExit("This check requires empty Apple Git system locations.")
                env = {k: v for k, v in self.env.items() if k not in (
                    "GIT_CONFIG_GLOBAL", "GIT_ATTR_NOSYSTEM", "GIT_CONFIG_NOSYSTEM")}
                actual = subprocess.check_output(["/usr/bin/git", "var", name], env=env,
                                                 cwd=self.home, timeout=10)
                assert actual == os.fsencode(path) + b"\n"
        organizer.examples(self.profile, self.env)
        self.cases = {}

    def git(self, tree, *args):
        git = practice.git_executable(self.env["PATH"])
        return subprocess.check_output([git, *args], cwd=tree, env=self.env, timeout=60)

    def call(self, label, source, operation=LIST, *, worker=False, reject=False,
             protocol=False, overrides=None):
        assert label not in self.cases
        mode = "--worker" if worker else "--worktree-reader"
        payload = json.dumps([source, operation]).encode()
        with tempfile.TemporaryDirectory(dir=self.base) as scratch:
            env = dict(OFFLINE, PATH=self.env["PATH"], LC_ALL="C", TMPDIR=scratch,
                       HOME=scratch, XDG_CONFIG_HOME=scratch)
            if not worker:
                env.update(HOME=str(self.home), XDG_CONFIG_HOME=str(self.xdg),
                           SG_CHANGES_MODE="fixture")
                if self.apple:
                    env.pop("GIT_CONFIG_NOSYSTEM")
                    env.pop("GIT_ATTR_NOSYSTEM")
                    env["SG_CHANGES_MODE"] = "native"
            env.update(overrides or {})
            # Even a denied request must leave the index timestamp, work files,
            # user settings and every sibling's identity and refs untouched.
            roots = (self.repos, self.profile, self.home, self.xdg)
            before = [fingerprint(path) for path in roots]
            try:
                result = subprocess.run([self.binary, mode], cwd=scratch, env=env,
                                        input=payload, capture_output=True, timeout=60)
            finally:
                assert not self.marker.exists(), (label, "external command ran")
                for path, prior in zip(roots, before):
                    assert fingerprint(path) == prior, (label, path.name, "changed")
        assert self.base.name.encode() not in result.stderr and b"SG_SENTINEL" not in result.stderr
        if protocol and result.returncode == 1:
            assert reject and not result.stdout and result.stderr.strip(), label
            response = None
        else:
            assert result.returncode == 0 and result.stdout, (label, result.returncode)
            envelope = json.loads(result.stdout)
            if reject:
                assert set(envelope) == {"Err"}, label
                error = envelope["Err"]
                assert isinstance(error, str) and 0 < len(error) < 512
                assert all(s not in error for s in (self.base.name, "fatal:", "SG_SENTINEL")), label
                response = None
            else:
                assert set(envelope) == {"Ok"}, (label, envelope.get("Err"))
                response = envelope["Ok"]
        self.cases[label] = dict(mode=mode, rejected=reject, unchanged_sha256=hashlib.sha256(
            json.dumps(before, sort_keys=True).encode()).hexdigest())
        return response

    def grant(self, label, tree):
        entries = self.call(label, {"Folder": str(tree)}, FAMILY, worker=True)
        entry, = [e for e in entries if e["path"] == str(tree)]
        assert entry["identity"] and entry["member_id"] and entry["instance"]
        return entry

    def patch(self, label, checkout, page, path, side):
        operation = diff(page, path, side)
        result = self.call(label, member(checkout), operation)
        assert result["kind"] == "diff"
        for key in ("snapshot", "row", "side"):
            assert result[key] == operation["Changes"]["request"][key], (label, key)
        return result["patch"]


def selection(page, indices, **extra):
    return {"Changes": {"request": dict(kind="staged", snapshot=page["snapshot"], rows=indices, **extra)}}


def staged_set(qa, pin, page):
    # The worker knows Git but has no profile capability. Only the host may
    # add the saved message after checking the caller and target again.
    indices = [1, 0]
    answer = qa.call("staged selection", pin, selection(page, indices))
    assert answer["message"] is None and answer["kind"] == "staged"
    assert answer["head"] == page["head"] and answer["branch"] == page["branch"]
    assert answer["snapshot"] == page["snapshot"] and answer["rows"] == indices
    mapping = dict(zip(indices, answer["patches"]))
    assert len(answer["patches"]) == 2
    assert "-journey\n+Staged trail\n" in mapping[1] and "Working trail" not in mapping[1]
    assert "+Landmarks\n" in mapping[0] and "Staged trail" not in mapping[0]
    for name, picks in [("empty", []), ("duplicate", [0, 0]), ("untracked", [2]),
                        ("partial", [0, 2]), ("unknown", [0, 99]), ("limit", list(range(9)))]:
        qa.call("selection " + name, pin, selection(page, picks), reject=True)
    for name in ("message", "path", "approved", "plan_id", "execute"):
        qa.call("selection forged " + name, pin, selection(page, [0], **{name: "forged"}),
                reject=True, protocol=True)
    return selection(page, indices)


def versions(qa, history, checkout):
    pin = member(checkout)
    page = qa.call("mixed", pin)
    assert page["head"] == practice.HEADS["Map 1k"] and page["branch"] == "main"
    assert rows(page) == [("A ", "guide.md", None), ("MM", "map.txt", None), ("??", NOTE, None)]
    for side in ("staged", "unstaged"):
        patch = qa.patch(side, checkout, page, "map.txt", side)
        flags = ["--cached"] if side == "staged" else []
        assert patch.encode() == qa.git(history, "diff", "--full-index", "--no-ext-diff",
                                        "--no-textconv", *flags, "--", "map.txt")
    assert qa.patch("raw note", checkout, page, NOTE, "unstaged").endswith("+A note\n")
    qa.call("not staged", pin, diff(page, NOTE, "staged"), reject=True)
    qa.call("no working edit", pin, diff(page, "guide.md", "unstaged"), reject=True)

    selected = staged_set(qa, pin, page)

    # Same MM, same path, different index. A row-only hash cannot detect this.
    old = diff(page, "map.txt", "staged")
    qa.git(history, "add", "--", "map.txt")
    (history / "map.txt").write_bytes(b"An additional edit\n")
    qa.call("old index same status", pin, old, reject=True)
    qa.call("stale staged selection", pin, selected, reject=True)
    current = qa.call("refresh index", pin)
    assert rows(current) == rows(page) and current["snapshot"] != page["snapshot"]
    assert "+Working trail\n" in qa.patch("new index", checkout, current, "map.txt", "staged")
    assert "+An additional edit\n" in qa.patch("new working", checkout, current, "map.txt", "unstaged")
    (history / "guide.md").write_bytes(b"Changed after list\n")
    qa.call("old status row", pin, diff(current, "guide.md", "staged"), reject=True)
    fresh = qa.call("after row drift", pin)
    assert rows(fresh)[0] == ("AM", "guide.md", None)


def linked(qa, main, first):
    primary = qa.grant("main grant", main)
    checkout = qa.grant("linked grant", first)
    assert primary["main"] and not checkout["main"]
    assert primary["family"] == checkout["family"] and primary["instance"] == checkout["instance"]
    assert primary["member_id"] != checkout["member_id"]
    clean = qa.call("linked clean", member(checkout))
    assert rows(clean) == [] and clean["branch"] == "review-1"
    qa.git(first, "mv", "garden.txt", "new garden.txt")
    (first / "new garden.txt").write_bytes(b"Watering\n")
    page = qa.call("linked rename", member(checkout))
    assert rows(page) == [("RM", "new garden.txt", "garden.txt")]
    staged = qa.patch("linked staged", checkout, page, "new garden.txt", "staged")
    working = qa.patch("linked working", checkout, page, "new garden.txt", "unstaged")
    reviewed = qa.call("linked selection", member(checkout), selection(page, [0]))
    assert reviewed["patches"] == [staged] and reviewed["message"] is None
    assert "rename from garden.txt\nrename to new garden.txt\n" in staged
    assert "-north\n+Watering\n" in working
    original = qa.call("main still clean", member(primary))
    assert rows(original) == [] and original["head"] == page["head"] and original["branch"] == "main"
    qa.call("linked row on main", member(primary), diff(page, "new garden.txt", "staged"), reject=True)
    qa.call("wrong admin", member(dict(checkout, git_dir=primary["git_dir"])), reject=True)


def settings(qa, history, pin):
    global_config = qa.home / ".gitconfig"
    xdg = qa.xdg / "git"
    xdg_config = xdg / "config"
    info = history / ".git/info"
    # Practice deliberately initializes its repositories without Git templates.
    info.mkdir(exist_ok=True)
    # The marker makes accidental execution visible even without git-lfs.
    command = json.dumps(f": > {shlex.quote(str(qa.marker))}; exit 1", ensure_ascii=False)
    driver = f'[filter "lfs"]\n clean = {command}\n required = true\n'
    global_config.write_text(driver, encoding="utf-8")
    baseline = qa.call("unused global lfs", pin)
    assert ("MM", "map.txt", None) in rows(baseline)
    for label, rule in (("working", history / ".gitattributes"), ("info", info / "attributes"),
                        ("xdg", xdg / "attributes")):
        rule.write_bytes(b"map.txt filter=lfs\n")
        qa.call(label + " filter", pin, reject=True)
        rule.unlink()
    global_config.rename(xdg_config)
    assert rows(qa.call("unused xdg lfs", pin)) == rows(baseline)
    for name in ("private", "default", "custom"):
        (history / name).write_bytes(b"Untracked\n")
    (info / "exclude").write_bytes(b"private\n")
    (xdg / "ignore").write_bytes(b"default\n")
    custom = qa.home / "custom ignore"
    custom.write_bytes(b"custom\n")

    def visible(label):
        return {name for code, name, _ in rows(qa.call(label, pin)) if code == "??"}

    assert visible("info and xdg ignore") == {NOTE, "custom"}
    xdg_config.write_text('[core]\n excludesFile = "~/custom ignore"\n', encoding="utf-8")
    assert visible("xdg tilde override") == {NOTE, "default"}
    global_config.write_text('[core]\n excludesFile = "~/other"\n', encoding="utf-8")
    (qa.home / "other").write_bytes(b"default\n")
    assert visible("home wins over xdg") == {NOTE, "custom"}
    xdg_config.unlink()
    for label, value in (("relative", "ignore"), ("outside home", str(qa.xdg / "git/ignore")),
                         ("absolute", str(custom))):
        global_config.write_text(f'[core]\n excludesFile = {json.dumps(value, ensure_ascii=False)}\n',
                                 encoding="utf-8")
        if label == "absolute":
            assert visible("absolute private ignore") == {NOTE, "default"}
        else:
            qa.call(label + " override", pin, reject=True)
    for label, contents in (("custom attributes", "[core]\n attributesFile = ~/other\n"),
                            ("included config", "[include]\n path = ~/extra\n"),
                            ("malformed config", "[broken\n")):
        global_config.write_text(contents, encoding="utf-8")
        qa.call(label, pin, reject=True)
    global_config.write_bytes(b"[core]\n excludesFile = ~//other\n")
    qa.call("double slash override", pin, reject=True)
    global_config.write_bytes(b"# benign\n")
    xdg_config.write_bytes(b"# benign\n")
    for path in (global_config, xdg_config, xdg / "ignore", info / "exclude", history / ".git/index"):
        saved = path.with_suffix(".saved")
        path.rename(saved)
        path.symlink_to(saved.name)
        qa.call("symlink " + path.name, pin, reject=True)
        saved.replace(path)
    xdg_config.write_bytes(b"[invalid\n")
    qa.call("malformed xdg config", pin, reject=True)
    xdg_config.unlink()
    (xdg / "ignore").write_bytes(b"#" * (1024 * 1024 + 1))
    qa.call("oversized xdg ignore", pin, reject=True)
    (xdg / "ignore").write_bytes(b"default\n")
    assert visible("restored settings") == {NOTE, "custom"}


def authority(qa, history, checkout):
    pin = member(checkout)
    qa.call("ordinary worker", pin, worker=True, reject=True, protocol=True)
    qa.call("folder cannot read status", {"Folder": str(history)}, reject=True, protocol=True)
    qa.call("reader cannot grant", {"Folder": str(history)}, FAMILY, reject=True, protocol=True)
    bounded = member(checkout)
    bounded["Member"]["boundary"] = str(qa.repos)
    qa.call("practice boundary", bounded, reject=True, protocol=True)
    qa.call("config substitution", pin, overrides={"GIT_CONFIG_GLOBAL": os.devnull},
            reject=True, protocol=True)
    qa.call("wrong identity", member(dict(checkout, identity="0" * 64)), reject=True)
    lock = history / ".git/index.lock"
    lock.touch(exist_ok=False)
    qa.call("index in use", pin, reject=True)
    lock.unlink()
    index = history / ".git/index"
    backup = index.with_name("index.saved")
    index.rename(backup)
    index.write_bytes(b"invalid index\n")
    qa.call("invalid index", pin, reject=True)
    backup.replace(index)
    config = history / ".git/config"
    with config.open("ab") as stream:
        stream.write(b"\n# Changed after approval\n")
    qa.call("local config drift", pin, reject=True)
    refreshed = qa.grant("fresh grant", history)
    assert refreshed["identity"] != checkout["identity"]
    # Keep the old checkout intact. Same path, refs and bytes, new directories.
    original = history.with_name("original")
    history.rename(original)
    shutil.copytree(original, history, symlinks=True)
    qa.call("replaced checkout", member(refreshed), reject=True)
    replacement = qa.grant("replacement grant", history)
    assert replacement["member_id"] != refreshed["member_id"]
    assert qa.call("replacement verified", member(replacement))["head"] == practice.HEADS["Map 1k"]
    split_index(qa, history, replacement)


def split_index(qa, history, checkout):
    pin = member(checkout)
    index = history / ".git/index"

    def standalone(version):
        qa.git(history, "update-index", f"--index-version={version}", "--force-write-index")
        assert index.read_bytes()[:8] == b"DIRC" + version.to_bytes(4, "big")
        page = qa.call(f"standalone v{version}", pin)
        assert ("A ", "link", None) in rows(page)
        return page

    # A path named like the split extension is ordinary file data. Git needs
    # an extended entry (intent-to-add) to actually emit v3 instead of v2.
    (history / "link").write_bytes(b"Ordinary file\n")
    qa.git(history, "add", "--", "link")
    standalone(2)
    (history / "link-more").write_bytes(b"Shared path prefix\n")
    qa.git(history, "add", "--intent-to-add", "--", "link-more")
    assert (" A", "link-more", None) in rows(standalone(3))
    qa.git(history, "add", "--", "link-more")
    page = standalone(4)
    assert ("A ", "link-more", None) in rows(page)
    plain = index.read_bytes()
    request = diff(page, "link", "staged")
    assert "+Ordinary file\n" in qa.patch("standalone diff", checkout, page, "link", "staged")

    def refused(label):
        # Checks.call compares every file's bytes and raw st_mtime_ns on
        # both paths: even reading a split base through Git can freshen it.
        qa.call(label, pin, reject=True)
        qa.call(label + " diff", pin, request, reject=True)

    qa.git(history, "update-index", "--split-index")
    shared, = index.parent.glob("sharedindex.*")
    oid = shared.name.removeprefix("sharedindex.")
    split = index.read_bytes()
    # The link extension's payload starts with the actual shared base ID.
    payload = split.index(bytes.fromhex(oid))
    assert split[payload - 8:payload - 4] == b"link"
    old = 1_600_000_000_000_000_000
    os.utime(shared, ns=(old, old))
    refused("split index")

    # Use a different intermediate name even on case-insensitive volumes.
    upper = shared.with_name("SHAREDINDEX." + oid)
    with tempfile.TemporaryDirectory(dir=qa.base) as scratch:
        parked = Path(scratch) / shared.name
        shared.rename(parked)
        parked.rename(upper)
        assert upper.name in os.listdir(index.parent)
        refused("uppercase split base")
        upper.rename(parked)
        refused("missing split base")
        index.write_bytes(plain)
        parked.rename(upper)
        refused("standalone with retained uppercase base")
        upper.rename(parked)
        assert qa.call("standalone restored", pin) == page


def launcher_settings():
    # Exercise production environment selection without reading any real
    # configuration or invoking a native picker. The worker suite below
    # separately verifies interpretation of the selected config files.
    import pwd
    from types import SimpleNamespace
    home = "/mock/home"
    with patch.object(pwd, "getpwuid", return_value=SimpleNamespace(pw_dir=home)):
        def grant(**overrides):
            env = {"PATH": "/usr/bin"}
            organizer.changes_settings(env, {"HOME": home, **overrides})
            del env["PATH"]
            return env
        env = {"PATH": "/opt/homebrew/bin"}
        organizer.changes_settings(env, {"HOME": home})
        assert "SG_CHANGES_MODE" not in env
        assert grant() == {"SG_CHANGES_MODE": "native", "SG_CHANGES_HOME": home}
        assert grant(XDG_CONFIG_HOME="/mock/config")["SG_CHANGES_XDG"] == "/mock/config"
        for name in ("GIT_CONFIG_SYSTEM", "GIT_CONFIG_COUNT", "GIT_ATTR_NOSYSTEM",
                     "GIT_CONFIG_NOSYSTEM", "GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "HOME"):
            assert not grant(**{name: "untrusted"})


def verify(binary, apple):
    launcher_settings()
    qa = Checks(binary, apple)
    history, main, _, first, *_ = organizer.members(qa.profile)
    checkout = qa.grant("history grant", history)
    versions(qa, history, checkout)
    linked(qa, main, first)
    settings(qa, history, member(checkout))
    authority(qa, history, checkout)
    report = dict(system_lookup=apple, executable_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  git=qa.git(qa.home, "--version").decode().strip(), cases=qa.cases)
    with (qa.base / "evidence.json").open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2)
    refused = sum(c["rejected"] for c in qa.cases.values())
    print(f"{len(qa.cases)} packaged worker probes, {refused} refusals, "
          "all fingerprints unchanged, no filter invoked.")


if __name__ == "__main__":
    if not __debug__ or sys.platform != "darwin":
        raise SystemExit("Use macOS and enable assertions to run this check.")
    os.umask(0o077)
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--binary", type=Path, default=practice.APP)
    parser.add_argument("--apple-empty-system", action="store_true",
                        help="Also exercise native config lookup with stock Apple Git and no system files")
    args = parser.parse_args()
    verify(args.binary.resolve(strict=True), args.apple_empty_system)
