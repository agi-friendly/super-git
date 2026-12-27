"""Check Work ref labels, original Git timestamps and visible-column copying."""

import json
import os
import subprocess
import time

from discovery_fixture import snapshot
from dogfood import CHECKOUT, external_path, qa_output
from fixture import build_atlas, git
from verify import PROBE, read
from verify_commit import init_repo
from verify_refs import REMOTE, catalog, rev, walk
from verify_refs_ui import check_graph
from verify_selection_ui import tsv


TABS = ("atlas", "Atlas Review", "별빛 산책")
MAIN, LINKED, DETACHED = TABS
LOCAL = "refs/heads/main"
SYMBOLIC = "refs/remotes/origin/HEAD"
TAG = "refs/tags/main"
MESSAGE = "Check the last ferry before publishing"


def add_route(tree, subject, author, authored, step):
    # Use Git's own author-date handling. The committer and the commit clock
    # come from the separate, deterministic environment in fixture.git.
    (tree / "timetable.md").write_text(subject + "\n", encoding="utf-8")
    git(tree, "add", "timetable.md")
    git(tree, "commit", "-q", "--author", author + " <writer@example.invalid>",
        "--date", authored, "-m", subject, step=step)
    return rev(tree, "HEAD")


def create(root):
    root = external_path(root)
    root.mkdir(mode=0o700, parents=True, exist_ok=False)
    (root / ".home").mkdir()
    atlas, _, detached = (root / name for name in TABS)
    init_repo(atlas)
    build_atlas(root)
    git(atlas, "branch", "-m", "develop")
    base = add_route(atlas, "Reserve the last ferry", "Mira Park", "2025-02-17T08:07:06+09:00", 220)
    git(atlas, "switch", "-q", "-c", "main")
    stop = add_route(atlas, "Check the pier lights", "Noah Lee", "2025-02-18T19:18:17-05:00", 230)
    tip = add_route(atlas, "별빛 정원\tAdd the evening ferry", "김하늘", "2025-02-19T09:17:31+09:00", 240)
    git(atlas, "switch", "-q", "develop")
    git(atlas, "worktree", "add", "-q", "--detach", str(detached), stop)

    # The local branch, a remote ref, its symbolic alias and two types of
    # tag share a tip. The annotated tag object itself is not a commit.
    git(atlas, "update-ref", REMOTE, tip)
    git(atlas, "symbolic-ref", SYMBOLIC, REMOTE)
    git(atlas, "tag", "-a", "main", "-m", "Last departure", tip, step=241)
    git(atlas, "tag", "v2.0", tip)
    git(atlas, "tag", "pier", stop)
    git(atlas, "tag", "summer", base)
    git(atlas, "update-ref", "refs/remotes/origin/develop", base)
    git(atlas, "tag", "first-map", walk(atlas, [base])[100]["sha"])

    (atlas / "draft.txt").write_text("Check departures\n")
    git(atlas, "add", "draft.txt")
    (atlas / "draft.txt").write_text("Check departures\nConfirm Sunday sailings\n")
    (atlas / "notes.txt").write_text("Bring a flashlight\n")

    expected = {}
    for name in TABS:
        tree = root / name
        head = rev(tree, "HEAD")
        branch = None if name == DETACHED else git(tree, "symbolic-ref", "--short", "HEAD").decode().strip()
        expected[name] = dict(path=str(tree), branch=branch, head=head, commits=walk(tree, [head]))
    assert len({row["head"] for row in expected.values()}) == len(TABS)
    assert expected[MAIN]["head"] == base and expected[DETACHED]["head"] == stop
    assert len(expected[MAIN]["commits"]) > 105
    return expected


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    atlas = root / MAIN
    refs = catalog(atlas)
    head = expected[MAIN]["head"]
    tips = [head] + [ref["tip"] for ref in refs.values() if ref["tip"]]
    all_rows = walk(atlas, tips)
    remote = walk(atlas, [refs[REMOTE]["tip"]])
    assert refs[LOCAL]["tip"] == refs[SYMBOLIC]["tip"] == refs[TAG]["tip"] == remote[0]["sha"]
    assert refs[SYMBOLIC]["symbolic"] == REMOTE and refs[TAG]["object"] != refs[TAG]["tip"]
    assert remote[0]["author"] != remote[0]["committer"] and remote[2]["sha"] == head
    assert remote[0]["authored_at"][:10] != remote[0]["date"] == remote[0]["committed_at"][:10]
    assert remote[0]["authored_at"].endswith("+09:00") and remote[1]["authored_at"].endswith("-05:00")
    before = snapshot(root)
    home = root / ".home"

    def launch(actions, initial=False, binary=PROBE):
        env = {
            "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"), "TMPDIR": str(output),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens), "ACTIONS": actions,
            "STARTED": str(time.time()), "SELECTION_PROBE": "1",
        }
        args = [binary, "--check", "--workspace"]
        if initial:
            args += ["--tabs", *(root / name for name in TABS)]
        result = subprocess.check_output(args, env=env, cwd=home, timeout=100, text=True)
        assert snapshot(root) == before
        return result

    def screen(name):
        return read(screens / (name + ".json"))

    def log(name, rows, scope="head", tab=MAIN):
        page = screen(name)
        checkout = expected[tab]
        assert page["rows"] == rows and page["refScope"] == scope, name
        assert page["actualBranch"] == (checkout["branch"] or ""), name
        assert page["navHead"] == page["actualHead"] == checkout["head"], name
        assert page["mgrTarget"] == str(atlas) and page["mgrTab"] == TABS.index(tab), name
        assert page["files"] == ["draft.txt"] and page["message"] == MESSAGE, name
        assert page["rowPaths"] == [str(root / tab)] * len(rows), name
        assert len(page["navSubjects"]) == len(rows) == len(page["navNames"]), name

        # Compare every row against independently peeled refs. Only the
        # checkout's actual HEAD can supply the special HEAD marker.
        marker = "HEAD → " + checkout["branch"] if checkout["branch"] else "HEAD (detached)"
        for row, names, subject in zip(rows, page["navNames"], page["navSubjects"]):
            targets = [key for key, ref in refs.items() if ref["tip"] == row["sha"]]
            if row["sha"] == checkout["head"]:
                targets.insert(0, marker)
            assert set(names) == set(targets) and len(names) == len(targets), (name, row["sha"], names)
            if scope in targets:
                assert names[0] == scope
            elif marker in targets:
                assert names[0] == marker
            if names:
                # HEAD already names its local branch. Keep both identities
                # in the menu but count only the other labels in the badge.
                extra = len(names) - 1
                branch = checkout["branch"]
                if names[0] == marker and branch and "refs/heads/" + branch in names:
                    extra -= 1
                suffix = f" +{extra}" if extra else ""
                assert subject.endswith(f"{suffix}]  {row['subject']}"), (name, subject)
                if names[0] == marker:
                    assert subject == f"[{marker}{suffix}]  {row['subject']}", (name, subject)
            else:
                assert subject == row["subject"], name
        return page

    def copied(name, rows, indexes):
        page = screen(name)
        assert page["selectedRows"] == list(indexes), name
        columns = page["columns"]
        assert "Graph" not in columns and len(columns) == len(set(columns)), name
        visible = []
        for i in indexes:
            obj = rows[i]
            values = {
                "Commit": obj["sha"][:10], "Subject": page["navSubjects"][i], "Author": obj["author"],
                "Date": obj["date"], "AuthorTime": obj["authored_at"], "Committer": obj["committer"],
                "CommitTime": obj["committed_at"], "Source": MAIN,
            }
            visible.append([values[key] for key in columns])
        assert page["visibleText"] == visible and page["clipboard"] == tsv(visible), name
        return page

    launch(f"start|type {MESSAGE}|typed|pick 0|draft|cue-pick 0|tip|nav-refs|head-menu|"
           "cue-pick 4|anchor|multi 0,99|ends|more|continued|cmd-copy|page-copy|cue-pick 98|low|"
           "shift-click 101|range|log-action sha|range-ids|cue-pick 100|cursor", initial=True)
    develop = expected[MAIN]["commits"]
    defaults = ["Commit", "Subject", "Author", "Date"]
    first = log("tip", develop[:100])
    assert first["columns"] == defaults and first["actualBranch"] == "develop"
    assert "HEAD" in first["navSubjects"][0] and "develop" in first["navSubjects"][0]
    assert "refs/heads/develop" in "".join(screen("head-menu")["navRefMenu"])
    assert log("continued", develop)["navNames"][100] == ["refs/tags/first-map"]
    copied("page-copy", develop, (0, 99))
    assert screen("range-ids")["clipboard"] == "\n".join(row["sha"] for row in develop[98:102])
    cursor = develop[100]["sha"]
    assert screen("cursor")["sha"].endswith(cursor)
    original = read(state / "session.json")

    # The actual branch stays on develop while the newer cached default
    # branch and the annotated tag are inspected in different scopes.
    launch("resume|ref-all|all|more|all-pages|cue-pick 0|all-tip|nav-refs|all-menu|ref-quick|remote|"
           "cue-pick 0|remote-tip|nav-refs|remote-menu|multi 0,1,2|batch|nav-column Committer|who|"
           "nav-column AuthorTime|authored|nav-column CommitTime|committed|nav-column Source|source|"
           "nav-column Date|no-date|nav-width AuthorTime,245|wider|nav-width Commit,152|hash|"
           "nav-width Subject,460|title|log-move Committer,0|moved|nav-column Commit|hidden|"
           "cmd-copy|visible|nav-column Subject|without-title|cmd-copy|metadata|nav-column Subject|with-title|"
           "log-action sha|ids|log-action paths|paths|log-action subject|subjects|"
           "more|remote-pages|cmd-copy|copied-again|cue-pick 100|deep")
    assert log("resume", develop)["sha"].endswith(cursor)
    check_graph(log("all", all_rows[:100], "all"), log("all-pages", all_rows, "all"), all_rows, tips)
    check_graph(log("remote", remote[:100], REMOTE), log("remote-pages", remote, REMOTE),
                remote, [remote[0]["sha"]])
    assert screen("all-tip")["navNames"][0] == [LOCAL, REMOTE, TAG, "refs/tags/v2.0", SYMBOLIC]
    tip = screen("remote-tip")
    assert tip["navNames"][0] == [REMOTE, LOCAL, TAG, "refs/tags/v2.0", SYMBOLIC]
    assert "origin/main" in tip["navSubjects"][0] and not tip["refCanPin"]
    menu = screen("remote-menu")["navRefMenu"]
    assert all(name in menu for name in (LOCAL, REMOTE, TAG, "refs/tags/v2.0"))
    assert SYMBOLIC + " → " + REMOTE in menu
    assert "origin/main" in tip["refCaption"] and "develop" in tip["refCaption"]
    group = range(3)
    for label in ("batch", "who", "authored", "committed", "source", "no-date", "wider", "hash",
                  "title", "moved", "hidden"):
        assert screen(label)["selectedRows"] == list(group), label
    visible = copied("visible", remote, group)
    assert visible["columns"][0] == "Committer"
    assert set(visible["columns"]) == {"Source", "Subject", "Author", "AuthorTime", "Committer", "CommitTime"}
    metadata = copied("metadata", remote, group)
    assert metadata["columns"] == [key for key in visible["columns"] if key != "Subject"]
    assert copied("copied-again", remote, group)["clipboard"] == visible["clipboard"]
    for label, values in (("ids", [row["sha"] for row in remote[:3]]),
                          ("paths", [str(atlas) + "\t" + row["sha"] for row in remote[:3]]),
                          ("subjects", [row["subject"] for row in remote[:3]])):
        assert screen(label)["clipboard"] == "\n".join(values), label
    deep = remote[100]["sha"]
    assert screen("deep")["sha"].endswith(deep)
    assert deep in launch("", binary=CHECKOUT / "desktop/trial.command")

    # Follow the row's exact reference rather than resolving a short name.
    # The same SHA must still distinguish an annotated tag from a symbolic alias.
    launch("restored|multi 0,1,2|again|cmd-copy|repeated|find ferry|filter|clear|clear-all|"
           f"nav-column Commit|unhide|nav-reset|default|cue-pick 0|for-tag|nav-view {TAG}|tag|"
           f"cue-pick 0|selected-tag|nav-view {SYMBOLIC} → {REMOTE}|alias|cue-pick 0|alias-tip|"
           "cue-pick 2|checked-out|nav-view HEAD → develop|checkout|tab 1|linked|tab 2|detached|cue-pick 0|"
           "detached-tip|nav-refs|detached-menu|tab 0|back")
    restored = log("restored", remote, REMOTE)
    assert restored["sha"].endswith(deep) and restored["selectedRows"] == [100]
    for field in ("columns", "navColumnOrder", "navHidden"):
        assert restored[field] == visible[field], field
    assert copied("repeated", remote, group)["clipboard"] == visible["clipboard"]
    assert screen("filter")["columns"].count("Source") == 1
    for key, width in (("AuthorTime", 245), ("Commit", 152), ("Subject", 460)):
        assert abs(screen("unhide")["navColumnWidths"][key] - width) < 1, key
    assert screen("default")["columns"] == defaults
    assert screen("default")["navColumnOrder"] == first["navColumnOrder"]
    assert screen("default")["navColumnWidths"]["Commit"] == first["navColumnWidths"]["Commit"]
    tag = log("selected-tag", remote[:100], TAG)
    assert tag["navNames"][0][0] == TAG and tag["sha"].endswith(refs[TAG]["tip"])
    alias = log("alias-tip", remote[:100], SYMBOLIC)
    assert alias["navNames"][0][0] == SYMBOLIC and alias["sha"] == tag["sha"]
    assert log("checkout", develop)["sha"].endswith(cursor)
    log("linked", expected[LINKED]["commits"][:100], tab=LINKED)
    detached = log("detached-tip", expected[DETACHED]["commits"][:100], tab=DETACHED)
    assert detached["navNames"][0] == ["HEAD (detached)", "refs/tags/pier"]
    assert "refs/tags/pier" in "".join(screen("detached-menu")["navRefMenu"])
    assert log("back", develop)["sha"].endswith(cursor)

    launch("defaults")
    assert log("defaults", develop)["columns"] == defaults
    assert screen("defaults")["navColumnOrder"] == first["navColumnOrder"]
    final = read(state / "session.json")
    for key in ("drafts", "space", "target"):
        assert original[key] == final[key], key
    assert not (state / "work-run.json").exists() and not (state / "fetch.json").exists()
    report = dict(head=len(develop), all=len(all_rows), remote=len(remote), tip=refs[REMOTE]["tip"],
                  original_tag=refs[TAG]["object"], restored=deep, columns=visible["columns"],
                  private_clipboard=True, entries=len(before), unchanged=True)
    (output / "verified.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Verified checkout and viewing refs, both Git identities and timestamps, private TSV, paging and restart.")


if __name__ == "__main__":
    run(qa_output())
