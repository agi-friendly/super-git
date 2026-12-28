"""Check the trial storage boundary without launching an app, Git or a QA runner."""

import ast
from contextlib import contextmanager, redirect_stderr
import io
import json
import os
from pathlib import Path
import shlex
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch

import dogfood
import legacy_launcher
import trial_fixture


ROOT = "SUPER_GIT_DOGFOOD_ROOT"
TESTS = Path(__file__).resolve().parent
LEGACY = {"practice", "demo", "history", "overview", "fetch", "https", "incremental", "cues", "refs", "checkpoints"}


@contextmanager
def refused(case, errors=SystemExit):
    try:
        yield
    except errors:
        return
    raise AssertionError(f"Accepted an unsafe or ambiguous location: {case}")


def entrypoints():
    # Inspect the real entrypoints without importing verifiers that can launch
    # helpers, build repositories or contact the loopback test service.
    assert set(legacy_launcher.PROFILES) == LEGACY
    assert len(set(legacy_launcher.PROFILES.values())) == len(LEGACY)
    for name in LEGACY:
        shell = TESTS.parent / (name + ".command")
        assert os.access(shell, os.X_OK)
        commands = [s.strip() for s in shell.read_text().splitlines() if s.strip() and not s.startswith("#")]
        assert shlex.split(commands[-1]) == [
            "exec", "python3", "-B", "desktop/tests/legacy_launcher.py", name, "$@"
        ], shell.name
        assert not any("target/" in command for command in commands), shell.name
        assert legacy_launcher.options(name, ["--check"]) == (name == "incremental", True, False)
        with refused("launcher path argument"):
            legacy_launcher.options(name, ["target/example"])
    assert legacy_launcher.options("refs", ["--fresh", "--all", "--check"]) == (True, True, True)

    scripts = sorted([*TESTS.glob("verify*.py"), *TESTS.glob("measure_*.py"), TESTS / "history_demo.py"])
    for path in scripts:
        module = ast.parse(path.read_text(), filename=path.name)
        guards = [node for node in module.body if isinstance(node, ast.If)
                  and any(isinstance(n, ast.Name) and n.id == "__name__" for n in ast.walk(node.test))]
        calls = [node.func for guard in guards for node in ast.walk(guard) if isinstance(node, ast.Call)]
        assert any((isinstance(f, ast.Name) and f.id == "qa_output") or
                   (isinstance(f, ast.Attribute) and f.attr == "qa_output") for f in calls), path.name
    return len(scripts)


def locations(root):
    # Model both the source checkout and the packaged resolver. Never read
    # a developer's ignored preference file or their actual home directory.
    checkout = root / "mock checkout"
    source = checkout / "desktop/tests/dogfood.py"
    source.parent.mkdir(parents=True)
    source.touch()
    target = checkout / "target"
    target.mkdir()
    override = target / "dogfood-root.txt"
    embedded = Path("target/Super Git Organizer.app/Contents/Resources/Trial/dogfood.py")
    assert dogfood.checkout_for(source) == checkout
    assert dogfood.checkout_for(checkout / embedded) == checkout
    assert dogfood.checkout_for(checkout / "target/ui-tests/Trial/dogfood.py") == checkout
    assert dogfood.checkout_for(root / "copy" / embedded) is None
    assert dogfood.checkout_for(root / "Applications" / embedded.relative_to("target")) is None

    home = Path.home()
    user = root / "review examples"
    local = root / "configured examples"
    with patch.object(dogfood, "CHECKOUT", checkout), patch.object(dogfood, "OVERRIDE", override):
        with patch.object(sys, "platform", "darwin"):
            default = home / "Library/Application Support/Super Git Organizer/Dogfood"
            assert dogfood.dogfood_root() == default and not default.exists()
        with patch.object(sys, "platform", "linux"):
            assert dogfood.dogfood_root() == home / ".local/share/super-git-organizer/dogfood"

        override.write_text(str(local) + "\n")
        assert dogfood.dogfood_root() == local
        old = target / "history-demo"
        old.mkdir()
        sentinel = old / "existing-draft"
        sentinel.write_text("prior session")
        with patch.dict(os.environ, {ROOT: str(user)}):
            assert dogfood.dogfood_root() == user
            assert dogfood.qa_path("target/history-demo", "history") == user / "qa/history-demo"
            with refused("absolute checkout destination"):
                dogfood.qa_path(str(old / "new"), "history")
            assert sentinel.read_text() == "prior session"
            override.write_text("invalid\nsetting")
            assert dogfood.dogfood_root() == user
        override.write_text(str(local))
        for value in ("", "relative", str(checkout / "old-demo")):
            with patch.dict(os.environ, {ROOT: value}), refused("invalid override from environment"):
                dogfood.dogfood_root()
        for bad in (b"", b"\xff", b"relative", b"one\ntwo", b"x" * 16385, str(checkout).encode()):
            override.write_bytes(bad)
            with refused("invalid checkout preference"):
                dogfood.dogfood_root()

        override.unlink()
        saved = root / "preference"
        saved.write_text(str(local))
        for link in (os.symlink, os.link):
            link(saved, override)
            with refused("linked checkout preference"):
                dogfood.dogfood_root()
            override.unlink()
        target.rename(checkout / "old target")
        target.symlink_to(checkout / "old target", target_is_directory=True)
        with refused("linked target directory"):
            dogfood.dogfood_root()
        assert not local.exists() and not user.exists()


def qa_paths(root):
    def output(*args):
        with patch.object(sys, "argv", ["verify_example.py", *args]):
            return dogfood.qa_output()

    destination = root / "isolated examples"
    with patch.dict(os.environ, {ROOT: str(destination)}):
        first, second = output(), output()
        assert first != second and first.parent == second.parent == destination / "qa"
        assert first.name.startswith("verify_example.") and not first.exists()
        explicit = root / "external output"
        assert output(str(explicit)) == explicit
        redirected = destination / "qa/review set/check"
        assert output("target/review set/check") == output("review set/check") == redirected
        assert not destination.exists()
        # Two readers can race before mkdir. Only exclusive creation may win.
        proposal = output("target/review set/check")
        redirected.mkdir(parents=True)
        with refused("concurrent output creation", FileExistsError):
            proposal.mkdir(parents=True, exist_ok=False)
        note = redirected / "keep.txt"
        note.write_text("existing results")
        assert dogfood.fixture_path("target/review set/check") == redirected
        for name in ("target/review set/check", str(redirected), str(note), "target", ".", "", "--fresh",
                     "~/example", "target/../escape", "one/../../escape", "bad\nname"):
            with refused("invalid or existing QA destination"):
                output(name)
        with refused("extra output argument"):
            output("first", "second")
        assert note.read_text() == "existing results"
        assert redirected.stat().st_mode & 0o077 == 0 and note.stat().st_mode & 0o077 == 0


def boundaries(root):
    for name, marker in (("checkout", ".git"), ("linked", ".git"), ("ide", ".idea"),
                         ("broken", ".git"), ("workspace", ".idea")):
        folder = root / name
        folder.mkdir()
        if name == "linked":
            (folder / marker).write_text("gitdir: ../admin\n")
        elif name in ("broken", "workspace"):
            (folder / marker).symlink_to(root / "absent")
        else:
            (folder / marker).mkdir()
        with refused(name):
            dogfood.external_path(folder / "nested/new")
    for name in ("refs", "packed-refs"):
        bare = root / ("bare-" + name)
        (bare / "objects").mkdir(parents=True)
        (bare / "HEAD").write_text("ref: refs/heads/main\n")
        if name == "refs":
            (bare / name).mkdir()
        else:
            (bare / name).touch()
        with refused("bare repository"):
            dogfood.external_path(bare / "nested")
    safe = root / "ordinary"
    safe.mkdir()
    link = root / "shortcut"
    link.symlink_to(safe, target_is_directory=True)
    dangling = root / "broken shortcut"
    dangling.symlink_to(root / "absent")
    for path in (link, link / "nested", dangling / "nested", safe / ".GiT/worktrees", safe / ".idea",
                 safe / ".." / "escape", Path("relative"), Path("/")):
        with refused("path traversal or redirection"):
            dogfood.external_path(path)
    with patch.dict(os.environ, {ROOT: str(root)}):
        (root / "qa").symlink_to(safe, target_is_directory=True)
        with refused("redirected QA parent"):
            dogfood.qa_path("target/new", "probe")
    assert not any(safe.iterdir())


def fake_profile(profile):
    # Only the directory layout and pointers are needed. No Git initialized.
    repos = profile / "repos"
    for name in ("state", "cli", "repos/.home", "repos/remotes/atlas.git", "repos/remotes/comet.git"):
        (profile / name).mkdir(parents=True, exist_ok=True)
    (repos / "expected.json").write_text("{}")
    for name in ("atlas", "comet", "beacon", "empty"):
        (repos / name / ".git").mkdir(parents=True)
    for name in ("Atlas Review", "Atlas Notes"):
        pointer = repos / name / ".git"
        pointer.parent.mkdir()
        admin = repos / "atlas/.git/worktrees" / name.replace(" ", "-")
        admin.mkdir(parents=True)
        pointer.write_text(f"gitdir: {admin}\n")
        (admin / "gitdir").write_text(f"{pointer}\n")
        (admin / "commondir").write_text("../..\n")
    for name in ("session.json", "review-checkpoints.json", "linked-work.json"):
        (profile / "state" / name).write_text("{}")


def preservation(root):
    errors = (OSError, ValueError, SystemExit)
    legacy = root / "legacy"
    fake_profile(legacy)
    owner = legacy_launcher.owned_profile
    with refused("unowned profile", errors), owner("demo", legacy, False):
        pass
    with owner("demo", legacy, True):
        with refused("concurrent owner", errors), owner("demo", legacy, False):
            pass
    session = legacy / "state/session.json"
    saved = '{"draft":"keep this text"}'
    session.write_text(saved)
    with owner("demo", legacy, False):
        assert session.read_text() == saved
    with refused("another walkthrough", errors), owner("overview", legacy, False):
        pass
    borrowed = root / "borrowed session"
    os.link(session, borrowed)
    with refused("hard-linked session", errors), owner("demo", legacy, False):
        pass
    borrowed.unlink()
    pointer = legacy / "repos/Atlas Review/.git"
    pointer.write_text("gitdir: ../unexpected\n")
    with refused("changed linked pointer", errors), owner("demo", legacy, False):
        pass
    assert session.read_text() == saved

    example = root / "trial/example"
    fake_profile(example)
    marker = example / trial_fixture.READY
    # A regression must fail the test before it can run a real fixture or app.
    with patch.object(trial_fixture, "create", side_effect=AssertionError("unexpected reinitialization")):
        with refused("unowned example", errors):
            trial_fixture.ensure(example, root)
        trial_fixture.store(marker, trial_fixture.profile_identity(example))
        session = example / "state/session.json"
        replacement = example / "state/updated"
        replacement.write_text(saved)
        replacement.replace(session)
        trial_fixture.ensure(example, root)
        assert session.read_text() == saved
        redirect = example / "state/redirect"
        redirect.symlink_to(root / "ordinary")
        with refused("link inside example", errors):
            trial_fixture.ensure(example, root)
        redirect.unlink()
        pointer = example / "repos/Atlas Review/.git"
        old_target = pointer.read_bytes()
        pointer.write_text("gitdir: ../different\n")
        with refused("edited example pointer", errors):
            trial_fixture.ensure(example, root)
        pointer.write_bytes(old_target)
        trial_fixture.ensure(example, root)
        (example / "repos/comet").rename(root / "retired")
        (example / "repos/comet/.git").mkdir(parents=True)
        with refused("replaced checkout", errors):
            trial_fixture.ensure(example, root)
        assert session.read_text() == saved


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    with TemporaryDirectory(dir=output) as temp:
        root = Path(temp)
        env = {name: str(root / name.lower()) for name in ("HOME", "TMPDIR", "XDG_CONFIG_HOME")}
        for folder in env.values():
            Path(folder).mkdir()
        with patch.dict(os.environ, env, clear=True), redirect_stderr(io.StringIO()):
            scripts = entrypoints()
            locations(root)
            qa_paths(root)
            boundaries(root)
            preservation(root)
    report = {"qa_entrypoints": scripts, "legacy_commands": len(LEGACY),
              "verified": ["defaults", "precedence", "redirection", "boundaries", "profile preservation"]}
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Verified {scripts} QA entrypoints, {len(LEGACY)} legacy routes and isolated profile reuse.")


if __name__ == "__main__":
    run(dogfood.qa_output())
