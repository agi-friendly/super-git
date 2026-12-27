"""Exercise the quoted merge exception with Git's own writer and ref checks."""

import json
import shlex
import subprocess

from dogfood import qa_output
from fixture import git
from verify_discovery_parity import CANARY, Checks, family


def exercise(checks, scope, relative):
    main, linked = family(scope, relative)
    trees = (main, linked)
    config = main / ".git/config"
    git(main, "config", "remote.별빛.url", "offline-example")
    git(main, "config", "branch.main.remote", "별빛")
    git(main, "config", "branch.main.merge", "refs/heads/ordinary")
    entries = checks.read(main)["data"]["entries"]
    checks.compare(scope, trees, entries)
    if checks.previous:
        for tree in trees:
            assert checks.read(tree, binary=checks.previous)["ok"]
            assert checks.read(tree, scope, binary=checks.previous)["ok"]

    # Only the merge target changes. Neither the upstream label nor the
    # remote name may become the local branch or appear in diagnostics.
    prior = None
    for name in ("harbor-#42", "ferry;v2", "검토/지도-#7;v2", f"night/{CANARY}#3"):
        ref = f"refs/heads/{name}"
        git(main, "check-ref-format", ref)
        git(main, "config", "branch.main.merge", ref)
        assert f'merge = "{ref}"' in config.read_text()
        assert git(main, "config", "--get", "branch.main.merge") == (ref + "\n").encode()
        checks.compare(scope, trees, entries)
        if checks.previous:
            for tree in trees:
                for root in (None, scope):
                    assert "settings" in checks.refuse(tree, root, binary=checks.previous)
        if prior is not None:
            checks.refuse(linked, scope, review_proof=prior)
        prior = checks.read(linked, scope, assess=True)["data"]["proof"]

    # Do not ask Git to parse hostile setup. Only the catalog reads these
    # variations. An earlier permitted ref cannot override a later denial.
    pristine = config.read_bytes()
    sentinel = shlex.quote(str(checks.sentinel))
    bad = [
        'merge = "refs/tags/test#1"',
        'merge = "refs/heads/map#1" # extra',
        r'merge = "refs/heads/map#1\ntext"',
        'merge = "refs/heads/map#1" "extra"',
        'merge = "refs/heads/map#1',
        'merge = "refs/heads/map#1;$(id)"',
        'remote = "refs/heads/map#1"',
        '[unknown]\n label = map',
        '[include]\n path = hidden',
        f'[core]\n fsmonitor = touch {sentinel}',
        f'[credential]\n helper = !touch {sentinel}',
        f'[filter "test"]\n clean = touch {sentinel}',
    ]
    for name in ("bad..#1", ".hidden;1", "#1/bad.lock", "x#1//y", "x;1.", "x#1:other"):
        ref = f"refs/heads/{name}"
        try:
            git(main, "check-ref-format", ref)
        except subprocess.CalledProcessError as error:
            assert error.returncode == 1
        else:
            raise AssertionError("Fixture must be an invalid Git ref")
        bad.append(f'merge = "{ref}"')

    for extra in bad:
        config.write_bytes(pristine + f'\n[branch "other"]\n {extra}\n'.encode())
        checks.refuse(main)
        checks.refuse(linked, scope)
        checks.refuse(main, scope, assess=True)
        checks.refuse(linked, scope, review_proof=prior)

    config.write_bytes(pristine + b"[project]\n label = routes\n")
    pending = checks.read(linked, scope, assess=True)["data"]
    assert pending["needs_review"] and not pending["entries"]
    checks.refuse(linked, scope, review_proof=prior)
    assert checks.read(linked, scope, review_proof=pending["proof"])["data"]["entries"] == entries[1:]
    config.write_bytes(pristine)


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    checks = Checks(output)
    for style in ("absolute", "relative"):
        exercise(checks, checks.root / style, style == "relative")
    result = dict(git=git(checks.root, "--version").decode().strip(), reads=checks.calls,
                  baseline=checks.previous is not None, exact_comparisons=checks.comparisons,
                  refusals=checks.refusals, unchanged=True, external_command=False)
    (output / "verified.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Verified {checks.comparisons} checkout comparisons and {checks.refusals} refusals "
          f"in {checks.calls} reads. No external command or Git changes.")


if __name__ == "__main__":
    run(qa_output())
