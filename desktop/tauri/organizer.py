"""Launch the local organizer or its isolated examples with a native folder broker."""

import argparse
from contextlib import nullcontext
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
import practice

MEMBERS = ("Map 1k", "north/Garden", "south/Garden", "north/기록 하나", "north/Second", "south/Third")
REPORT_LIMIT = 256 * 1024
BRANCH_APP = (Path(__file__).resolve().parents[2] / "target/manager-branches-build/release/bundle/macos"
              / "Super Git Branch Manager.app/Contents/MacOS/super-git-log")


def members(profile):
    return [profile.parent / "repos" / name for name in MEMBERS]


def examples(profile, env):
    executable = practice.git_executable(env["PATH"])
    family_env = dict(env, GIT_AUTHOR_DATE="1700100000 +0000", GIT_COMMITTER_DATE="1700100000 +0000")

    def git(tree, *args):
        subprocess.run([executable, *args], cwd=tree, env=family_env, check=True, timeout=60,
                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)

    history, north, south, first, second, third = members(profile)
    practice.history(history, 1_000, env)
    # Give only newly generated examples a synthetic local identity.
    # A missing identity in an older example remains a real review blocker.
    git(history, "config", "--local", "user.name", "Builder")
    git(history, "config", "--local", "user.email", "build@example.invalid")
    # The same path has three distinct versions for Changes. Keep a separate
    # staged addition and an untracked file to catch accidental side mixing.
    (history / "map.txt").write_bytes(b"Staged trail\n")
    (history / "guide.md").write_bytes(b"Landmarks\n")
    git(history, "add", "--", "map.txt", "guide.md")
    (history / "map.txt").write_bytes(b"Working trail\n")
    (history / "notes").mkdir()
    (history / "notes/길 안내.txt").write_bytes(b"A note\n")

    for primary in (north, south):
        primary.mkdir(parents=True)
        git(primary, "init", "-q", "--initial-branch=main", "--object-format=sha1", "--template=")
        (primary / "garden.txt").write_bytes((primary.parent.name + "\n").encode())
        git(primary, "add", "--", "garden.txt")
        git(primary, "-c", "user.name=Builder", "-c", "user.email=build@example.invalid",
            "commit", "-q", "-m", "Start the garden")
    for index, linked in enumerate((first, second, third), start=1):
        git(linked.parent / "Garden", "worktree", "add", "-q", "-b", f"review-{index}", linked)


def statistics_history(tree, env, tour=False):
    # Keep HEAD and every linked checkout untouched. The extra branch gives
    # the changed-files viewer a real merge and a mix of small and large edits.
    data = bytearray()

    def commit(mark, title, parents, edits, branch="file-statistics"):
        data.extend((
            f"commit refs/heads/{branch}\nmark :{mark}\n"
            f"committer Builder <build@example.invalid> {1700100100 + mark} +0000\n"
            f"data {len(title) + 1}\n{title}\nfrom {parents}\n"
        ).encode())
        for name, content in edits.items():
            data.extend(f"M 100644 inline {name}\ndata {len(content)}\n".encode())
            data.extend(content + b"\n")
        data.extend(b"\n")

    commit(1, "Add two guides", "refs/heads/main", {
        "src/guide.txt": b"old\n", "docs/guide.txt": b"red\nblue\n", "old.txt": b"kept\n",
    })
    commit(2, "Mark the west route", ":1", {"west.txt": b"west\n"})
    commit(3, "Mark the east route", ":1", {"east.txt": b"east\n"})
    commit(4, "Merge the routes", ":2\nmerge :3", {"east.txt": b"east\n"})
    commit(5, "Update the guides and move a note", ":4\nR old.txt new.txt", {
        "src/guide.txt": b"new\n", "docs/guide.txt": b"green\n", "empty": b"",
        "image.bin": b"\x00\xff", "generated.txt": b"item\n" * 4096, "안내.txt": b"map\n",
    })
    if tour:
        # One approved Manager example can demonstrate both a true no-op
        # across two commits and a single-commit table without changing HEAD.
        commit(6, "Try an alternate route", ":5", {"src/guide.txt": b"detour\n"}, "viewer-tour")
        commit(7, "Revert the alternate route", ":6", {"src/guide.txt": b"new\n"}, "viewer-tour")
    import_history(tree, env, data)


def split_history(tree, env):
    # Both real parents change the same path against the merge. A long
    # unchanged middle separates two unequal runs, with no final LF.
    data = bytearray()
    center = [f"Garden {n}" for n in range(1, 17)]
    for mark, gate, approach, exit_count, parents in (
        (1, "West", 2, 3, "refs/heads/main"),
        (2, "East", 6, 1, "refs/heads/main"),
        (3, "Joined", 4, 2, ":1\nmerge :2"),
    ):
        lines = [f"{gate} 입구 {n}" for n in range(approach)]
        lines.extend(center)
        lines.extend(f"{gate} 출구 {n}" for n in range(exit_count))
        blob = "\r\n".join(lines).encode()
        title = f"{gate} garden route\n"
        data.extend((
            f"commit refs/heads/split-inspection\nmark :{mark}\n"
            f"committer Builder <build@example.invalid> {1700100200 + mark} +0000\n"
            f"data {len(title)}\n{title}from {parents}\n"
            f"M 100644 inline 정원 산책로.txt\ndata {len(blob)}\n"
        ).encode())
        data.extend(blob + b"\n\n")
    import_history(tree, env, data)


def import_history(tree, env, data):
    data.extend(b"done\n")
    subprocess.run([practice.git_executable(env["PATH"]), "-c", "gc.auto=0", "-c", "maintenance.auto=false",
                    "fast-import", "--quiet", "--done"], input=data, cwd=tree, env=env,
                   check=True, timeout=60, stdout=subprocess.DEVNULL)


def private(directory):
    info = practice.external_path(directory).lstat()
    if not practice.WINDOWS and (info.st_uid != os.getuid() or info.st_mode & 0o077):
        raise ValueError("Expected a private profile directory.")


def digest(repos):
    # practice.fingerprint omits its own marker. Our stamp lives outside
    # the examples so no file or directory inside the examples is exempt.
    practice.external_path(repos)
    if practice.dogfood.metadata(repos / practice.MARKER) is not None:
        raise ValueError("Unexpected practice marker.")
    return practice.fingerprint(repos)


def prepare(base, demo, check, fresh, tour=False, *, branches=False):
    # The hidden probe changes layout and tabs. Never reuse a manual session.
    name = "practice-v1" if demo else "local"
    if check:
        name = "practice-check"
    if fresh:
        root = Path(tempfile.mkdtemp(prefix=name + "-", dir=base))
        new = True
    else:
        root = practice.external_path(base / name)
        new = practice.dogfood.metadata(root) is None
        if new:
            root.mkdir(mode=0o700)
    private(root)
    profile = root / "profile"
    if new:
        profile.mkdir(mode=0o700)
    private(profile)
    if not demo:
        return profile, None

    repos = root / "repos"
    stamp = root / "examples.sha256"
    if new:
        repos.mkdir(mode=0o700)
        with tempfile.TemporaryDirectory(dir=base) as home:
            env = practice.isolated(home)
            examples(profile, env)
            if sys.platform == "darwin":
                statistics_history(members(profile)[1], env, tour)
                if branches:
                    import manager_branches
                    manager_branches.extend(profile, env)
            if not tour and not branches:
                split_history(members(profile)[1], env)
        with stamp.open("x", encoding="ascii") as stream:
            stream.write(digest(repos))
    info = stamp.lstat()
    if (practice.redirected(info) or not stat.S_ISREG(info.st_mode)
            or info.st_nlink != 1 or info.st_size != 64
            or (not practice.WINDOWS and info.st_uid != os.getuid())):
        raise ValueError("Unsafe evidence file.")
    expected = stamp.read_text(encoding="ascii")
    if digest(repos) != expected:
        raise ValueError("Examples changed.")
    return profile, expected


# Use the built-in macOS dialogs even when Python has no working Tk.
# argv contains only fixed labels, never renderer data or script fragments.
MAC_PICKER = """
on run argv
    try
        if (count of argv) is 1 then
            return POSIX path of (choose folder with prompt (item 1 of argv))
        end if
        set choices to rest of argv
        set picked to choose from list choices with prompt (item 1 of argv)
        if picked is false then return ""
        repeat with i from 1 to (count of choices)
            if (item 1 of picked) is (item i of choices) then return i
        end repeat
    on error number -128
        return ""
    end try
end run
"""


def windows_picker(title, labels):
    import tkinter as tk
    from tkinter import filedialog

    panel = tk.Tk()
    try:
        if not labels:
            panel.withdraw()
            return filedialog.askdirectory(parent=panel, title=title, mustexist=True)
        panel.title("Super Git · Manager Practice")
        tk.Label(panel, text=title, padx=20, pady=12).pack()
        selected = tk.StringVar()

        def pick(value):
            selected.set(value)
            panel.quit()

        for index, name in enumerate(labels, start=1):
            tk.Button(panel, text=name, command=lambda n=index: pick(str(n))).pack(fill="x", padx=12, pady=2)
        tk.Button(panel, text="Cancel", command=panel.quit).pack(pady=12)
        panel.bind("<Escape>", lambda event: panel.quit())
        panel.protocol("WM_DELETE_WINDOW", panel.quit)
        panel.mainloop()
        return selected.get()
    finally:
        panel.destroy()


def choose(scan, profile, demo, home):
    title = "Choose a parent folder to search" if scan else "Choose an existing Git worktree"
    labels = []
    if demo:
        labels = ["All six example worktrees"] if scan else list(MEMBERS)
        title = "Search the examples" if scan else "Choose an example worktree"
    if practice.WINDOWS:
        answer = windows_picker(title, labels)
    else:
        raw = subprocess.check_output(["/usr/bin/osascript", "-e", MAC_PICKER, title, *labels],
                                      stdin=subprocess.DEVNULL, env=practice.isolated(home), cwd=home)
        answer = raw.decode("utf-8").removesuffix("\n")
    if not answer:
        return None
    if not demo:
        # Tk uses '/' even on Windows. AppleScript appends a folder slash.
        # Remove only that dialog syntax. Rust checks the exact path.
        if practice.WINDOWS:
            return answer.replace("/", "\\")
        return answer.removesuffix("/") if answer != "/" else answer
    if answer not in {str(i + 1) for i in range(len(labels))}:
        raise ValueError("Unexpected example selection.")
    return profile.parent / "repos" if scan else members(profile)[int(answer) - 1]


def broker(child, profile, expected, check, home, *, primary=None):
    # The direct reader never borrows the ordinary picker or a search root.
    # A selection is good for one immediately following confirmation only.
    waiting = False
    pending = iter(members(profile))
    report = None
    while True:
        line = child.stdout.readline(REPORT_LIMIT + 1)
        if not line:
            break
        if report is not None or len(line) > REPORT_LIMIT or not line.endswith(b"\n"):
            raise ValueError("Invalid launcher message.")
        message = line[:-1].removesuffix(b"\r")
        pending_confirmation, waiting = waiting, False
        alternate = b"SG_CONFIRM primary-spelling "
        if message in (b"SG_PICK primary", b"SG_CONFIRM primary") or message.startswith(alternate):
            if primary is None or expected is not None or sys.platform != "darwin":
                raise ValueError("This launcher cannot review a main checkout.")
            import primary_picker
            try:
                if message == b"SG_PICK primary":
                    folder = primary.pick()
                    waiting = folder is not None
                    reply = {"path": str(folder) if waiting else None}
                else:
                    if not pending_confirmation:
                        raise ValueError("No pending main checkout selection.")
                    if message.startswith(alternate):
                        spelling = json.loads(message[len(alternate):])
                        if not isinstance(spelling, str):
                            raise ValueError("Invalid native spelling.")
                        reply = {"confirmed": primary.confirm(spelling)}
                    else:
                        reply = {"confirmed": primary.confirm()}
            except primary_picker.DialogFailure:
                # The strict Rust request decoder treats this as a picker
                # failure. The app stays open and the owner can try again.
                reply = {"failed": True}
            child.stdin.write(json.dumps(reply, ensure_ascii=True).encode("ascii") + b"\n")
            child.stdin.flush()
        elif message == b"SG_VERIFY sample":
            if expected is None:
                raise ValueError("A workspace cannot request fixture verification.")
            try:
                valid = digest(profile.parent / "repos") == expected
            except (OSError, ValueError):
                valid = False
            child.stdin.write(b'{"intact":true}\n' if valid else b'{"intact":false}\n')
            child.stdin.flush()
        elif message in (b"SG_PICK root", b"SG_PICK folder"):
            if check and primary is not None:
                raise ValueError("A main-only check cannot ask for a family or root.")
            scan = message == b"SG_PICK root"
            if check:
                folder = profile.parent / "repos" if scan else next(pending, None)
            else:
                folder = choose(scan, profile, expected is not None, home)
            if expected is not None and digest(profile.parent / "repos") != expected:
                raise ValueError("Examples changed during selection.")
            if folder is not None and not Path(folder).is_absolute():
                raise ValueError("Expected an absolute folder.")
            reply = json.dumps({"path": str(folder) if folder is not None else None}, ensure_ascii=True)
            if len(reply) >= 65536:
                # A truncated JSON reply would corrupt the next picker request.
                print("The selected path exceeds the picker limit.", file=sys.stderr)
                reply = '{"path":null}'
            child.stdin.write(reply.encode("ascii") + b"\n")
            child.stdin.flush()
        elif check:
            data = json.loads(message.decode("utf-8"))
            if not isinstance(data, dict) or not isinstance(data.get("ok"), bool):
                raise ValueError("Invalid check report.")
            report = message
        else:
            raise ValueError("Unknown launcher request.")
    return report


def changes_settings(env, source):
    # The GUI and history workers retain their private HOME. Pass only
    # coordinates, and decline a shell-specific Git configuration rather
    # than silently showing results under a different effective setup.
    import pwd
    home = source.get("HOME")
    if env.get("PATH") != "/usr/bin" or not home or home != pwd.getpwuid(os.getuid()).pw_dir:
        return
    if any(key.startswith(("GIT_CONFIG", "GIT_ATTR_")) or key in (
            "GIT_DIR", "GIT_COMMON_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_NAMESPACE")
           for key in source):
        return
    env.update(SG_CHANGES_MODE="native", SG_CHANGES_HOME=home)
    if "XDG_CONFIG_HOME" in source:
        env["SG_CHANGES_XDG"] = source["XDG_CONFIG_HOME"]


def workspace_check(base):
    # Never run the check driver against a person's catalog or settings.
    root = Path(tempfile.mkdtemp(prefix="workspace-check-", dir=base))
    profile, repos, home = root / "profile", root / "repos", root / "home"
    for path in (profile, repos, home):
        path.mkdir(mode=0o700)
    env = practice.isolated(home)
    examples(profile, env)
    main, north, _, linked, _, filtered = members(profile)
    # Exercise the ordinary log against a reversible pair and a real merge
    # without changing the HEAD, index or staged fixture used by Changes.
    statistics_history(north, env, tour=True)
    (main / "ghost.ignore").write_text("Ignored through XDG\n", encoding="utf-8")
    (linked / "garden.txt").write_bytes(b"Linked index\n")
    subprocess.run([practice.git_executable(env["PATH"]), "add", "--", "garden.txt"],
                   cwd=linked, env=env, stdin=subprocess.DEVNULL, check=True, timeout=30)
    (linked / "garden.txt").write_bytes(b"Linked disk\n")
    (filtered / ".gitattributes").write_bytes(b"garden.txt filter=example\n")
    (filtered / "garden.txt").write_bytes(b"Inspect separately\n")
    (home / ".gitconfig").write_bytes(b'[filter "example"]\n  clean = false\n')
    xdg = root / "xdg" / "git"
    xdg.mkdir(mode=0o700, parents=True)
    (xdg / "ignore").write_bytes(b"ghost.ignore\n")
    return profile


def launch(profile, expected, check, home, app, *, timing=False, fixture=None, restart=False):
    mode = "--manager-practice" if expected is not None else "--organizer"
    if app == BRANCH_APP:
        if expected is None:
            raise ValueError("Branch inspection requires the branch examples.")
        mode = "--manager-branches"
    flags = ["--check"] if check else []
    env = practice.isolated(home)
    primary = None
    if fixture is not None:
        if (not check or sys.platform != "darwin" or expected is not None or app != practice.APP
                or profile != fixture.profile or home != profile.parent / "home"
                or not profile.parent.name.startswith("main-check-")
                or fixture.tree != profile.parent / "repos" / (
                    "Atlas 별빛" if profile.parent.name.startswith("main-check-large-") else "Atlas")):
            raise ValueError("Invalid main-only test profile.")
        import primary_picker
        primary = primary_picker.CheckPicker(fixture, restart)
    elif sys.platform == "darwin" and expected is None:
        if check:
            env.update(SG_CHANGES_MODE="fixture", SG_CHANGES_HOME=str(profile.parent / "home"),
                       SG_CHANGES_XDG=str(profile.parent / "xdg"))
        else:
            if app == practice.APP:
                # Keep workspace settings coordinates out of the panel process.
                import primary_picker
                primary = primary_picker.Picker(home, env.copy())
            changes_settings(env, os.environ)
    if timing:
        if not check or expected is None or app != practice.APP:
            raise ValueError("Timing requires a hidden Manager Practice check.")
        import manager_timing
        env["SG_MANAGER_CHECK_TIMING"] = "1"
    with subprocess.Popen([app, *flags, mode, profile], cwd=home, env=env,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE if timing else None) as child:
        try:
            # Keep the stdout picker and final report protocol unchanged.
            with manager_timing.capture(child, profile.parent.parent) if timing else nullcontext():
                report = broker(child, profile, expected, check, home, primary=primary)
                code = child.wait()
        except BaseException:
            child.kill()
            raise
    if fixture is not None:
        if code or report is None or primary.steps:
            raise ValueError("Incomplete main-only check.")
        result = json.loads(report)
        if not result.get("ok") or result.get("secondary") is not None:
            raise ValueError("Unexpected main-only check result.")
        return fixture.verify(result.get("primary"), restart)
    if report is not None:
        if app == BRANCH_APP and code == 0 and json.loads(report)["ok"]:
            import manager_branches
            manager_branches.verify(profile, env, json.loads(report)["primary"])
        sys.stdout.buffer.write(report + b"\n")
        if not code and not json.loads(report)["ok"]:
            return 1
    elif check and code == 0:
        raise ValueError("Missing check report.")
    return code


def copied(base, identifier):
    if str(uuid.UUID(identifier)) != identifier:
        raise ValueError("Invalid copy identifier.")
    root = base / f"local-copy-{identifier}"
    profile = root / "profile"
    private(root)
    private(profile)
    # Never fall through to an empty workspace on a missing copy.
    for name in ("workspace.json", "workspace.lock"):
        info = (profile / name).lstat()
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or info.st_uid != os.getuid() or info.st_mode & 0o077):
            raise ValueError("Unsafe copy.")
    return profile


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("mode", choices=("organizer", "practice"))
    parser.add_argument("--fresh", action="store_true", help="Use a new profile for this invocation only")
    parser.add_argument("--setup-only", action="store_true", help="Print the profile directory and exit")
    parser.add_argument("--check", action="store_true", help="Check a disposable catalog in a hidden window")
    parser.add_argument("--timing", action="store_true", help="Keep a private timing trace of --check")
    parser.add_argument("--check-changes", action="store_true",
                        help="Test an empty macOS Organizer on new synthetic checkouts")
    parser.add_argument("--check-primary", action="store_true",
                        help="Verify main-only history and restart on a new synthetic macOS checkout")
    parser.add_argument("--large", action="store_true",
                        help="Exercise --check-primary with a paged 10,001-commit checkout")
    parser.add_argument("--branches", action="store_true",
                        help="Use the macOS Branch Manager practice build and its own examples")
    parser.add_argument("--selected-files", action="store_true",
                        help="Use the separate macOS Selected Practice app and example profile")
    copies = parser.add_mutually_exclusive_group()
    copies.add_argument("--copy-appkit", metavar="CLOSED_PROFILE",
                        help="Review a closed macOS AppKit profile in Terminal and save a separate copy")
    copies.add_argument("--copied", metavar="ID", help="Open a previously verified copy on this Mac")
    args = parser.parse_args()
    demo = args.mode == "practice"
    if args.large and not args.check_primary:
        parser.error("--large requires --check-primary.")
    if args.check_primary and (demo or sys.platform != "darwin" or args.fresh or args.setup_only
                               or args.check or args.check_changes or args.timing or args.branches
                               or args.selected_files or args.copy_appkit is not None or args.copied is not None):
        parser.error("--check-primary requires its own disposable macOS Organizer profile.")
    if args.timing and (not demo or not args.check or args.branches or args.selected_files or args.setup_only or args.check_changes):
        parser.error("--timing requires a standard hidden Manager Practice check.")
    app = practice.APP
    if args.branches:
        if not demo or sys.platform != "darwin" or args.selected_files or args.check_changes:
            parser.error("Branch inspection requires its own macOS Manager Practice build.")
        app = BRANCH_APP
    if args.selected_files:
        if not demo or sys.platform != "darwin":
            parser.error("Selected Files requires macOS Manager Practice.")
        from selected_practice import SELECTED_APP
        app = SELECTED_APP
    if args.copy_appkit is not None or args.copied is not None:
        if demo or sys.platform != "darwin" or args.fresh or args.check or args.check_changes:
            parser.error("Profile copies require a separate macOS Organizer launch.")
        if args.copy_appkit is not None and (args.setup_only or not sys.stdin.isatty() or not sys.stdout.isatty()):
            parser.error("Review the copy in an interactive terminal.")
    if args.check and not demo:
        parser.error("--check requires Manager Practice.")
    if args.check_changes and (demo or sys.platform != "darwin" or args.fresh or args.setup_only):
        parser.error("--check-changes requires the macOS Organizer and its own fresh profile.")
    if not args.setup_only and (not app.is_file() or not os.access(app, os.X_OK)):
        raise SystemExit("Build the release app before running Organizer.")
    practice.git_executable(os.environ.get("PATH", ""))
    root = practice.dogfood_root()
    if args.branches:
        root /= "branch-manager"
    if args.selected_files:
        root /= "selection-preview"
    base = practice.external_path(root / "organizer/v1")
    if args.copy_appkit is not None:
        source = Path(args.copy_appkit)
        if (not source.is_absolute() or str(source) != args.copy_appkit or ".." in source.parts
                or not args.copy_appkit.isprintable()
                or base.is_relative_to(source) or source.is_relative_to(base)):
            parser.error("Choose a separate, absolute AppKit profile directory.")
        # APFS can resolve two Unicode spellings or case variants to the same
        # folder. Check physical ancestry before creating even a scratch home.
        original = practice.external_path(source).lstat()
        if any(os.path.samestat(original, info) for parent in (base, *base.parents)
               if (info := practice.dogfood.metadata(parent)) is not None):
            parser.error("Choose a data root outside the closed profile.")
    if args.copied is None:
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
    private(base)
    if args.check_primary:
        import primary_check
        fixture = primary_check.prepare(base, args.large)
        runs = [launch(fixture.profile, None, True, fixture.profile.parent / "home", app,
                       fixture=fixture, restart=restart) for restart in (False, True)]
        print(json.dumps(dict(ok=True, evidence=fixture.profile.parent.name, runs=runs)))
        return 0
    if args.copy_appkit is not None:
        with tempfile.TemporaryDirectory(dir=base) as home:
            return subprocess.call([practice.APP, "--copy-appkit", source, base],
                                   cwd=home, env=practice.isolated(home))
    if args.copied is not None:
        profile, expected = copied(base, args.copied), None
    elif args.check_changes:
        profile, expected = workspace_check(base), None
        before = digest(profile.parent / "repos")
    else:
        profile, expected = prepare(base, demo, args.check, args.fresh, args.selected_files,
                                    branches=args.branches)
    if args.setup_only:
        if args.copied is not None:
            with tempfile.TemporaryDirectory(dir=base) as home:
                result = subprocess.call([practice.APP, "--verify-copy", profile],
                                         cwd=home, env=practice.isolated(home), stdin=subprocess.DEVNULL)
                if result:
                    return result
        sys.stdout.buffer.write((str(profile) + "\n").encode("utf-8"))
        return 0
    with tempfile.TemporaryDirectory(dir=base) as home:
        result = launch(profile, expected, args.check or args.check_changes, home, app, timing=args.timing)
        if args.check_changes and digest(profile.parent / "repos") != before:
            raise ValueError("Workspace check changed its Git fixtures.")
        return result


if __name__ == "__main__":
    os.umask(0o077)
    try:
        raise SystemExit(main())
    except KeyboardInterrupt:
        raise SystemExit("Stopped. The AppKit profile was not changed.") from None
    except (OSError, ValueError, ImportError, subprocess.SubprocessError):
        raise SystemExit("Cannot open Organizer. Check the private data root and native picker. "
                         "Existing data kept. Use --fresh for a separate profile.") from None
