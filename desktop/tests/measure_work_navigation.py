"""Time native Work navigation separately from an audit of on-demand Git reads."""

import json
import os
import shlex
import shutil
import statistics
import subprocess
import time

from discovery_fixture import checkout, snapshot
from dogfood import CHECKOUT, qa_output
from verify import PROBE, read
from verify_filter_safety import executable
from verify_refs import REMOTE, rev
from verify_work_log import LINKED, MAIN, TABS, create


TRIAL = CHECKOUT / "desktop/trial.command"


def audit_path(output, root):
    # Keep the wrapper out of timed samples. Record only the kind of read
    # and a fixed role, never command lines, checkout paths or commit data.
    tools = output / "tools"
    tools.mkdir()
    real = shutil.which("git")
    assert real and os.path.isabs(real)
    executable(tools / "git", f"""\
events={shlex.quote(str(output / "reads"))}
real={shlex.quote(real)}
main={shlex.quote(str(root / MAIN))}
linked={shlex.quote(str(root / LINKED))}
""" + r"""
record() {
    role=other
    while [ "$#" -gt 0 ]; do
        case "$1" in
            -C)
                case "$2" in
                    "$main") role=main ;;
                    "$linked") role=linked ;;
                    *) role=other ;;
                esac
                shift ;;
            -c|--git-dir|--work-tree) shift ;;
            --no-pager|--no-lazy-fetch|--no-replace-objects|--literal-pathspecs) ;;
            *) break ;;
        esac
        shift
    done
    case "$1" in
        log)
            kind=head
            patch=yes
            for arg do
                case "$arg" in
                    --no-patch) patch=no ;;
                    -p|--patch|--stat|--raw) patch=yes ;;
                    --stdin) kind=ref ;;
                esac
            done
            if [ "$patch" = no ]; then echo "$kind $role"; else echo patch; fi ;;
        diff*|show|blame|whatchanged|rev-list) echo history-or-diff ;;
        for-each-ref) echo "refs $role" ;;
        status) echo "status $role" ;;
    esac >> "$events"
}
record "$@"
exec "$real" "$@"
""")
    return str(tools) + os.pathsep + os.environ["PATH"]


def summarize(samples):
    result = {}
    for key in samples[0]:
        values = [sample[key] for sample in samples]
        result[key] = dict(samples_ms=[round(value, 1) for value in values],
                           median_ms=round(statistics.median(values), 1))
    return result


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root = output / "repos"
    home = root / ".home"
    expected = create(root)
    remote = rev(root / MAIN, REMOTE)
    (output / "tmp").mkdir()
    # The detached sibling and this independent repository remain unopened.
    checkout(root / "untouched")
    paths = [str(root / name) for name in (*TABS, "untouched")]
    before = snapshot(root)
    env = {
        "PATH": os.environ["PATH"], "HOME": str(home), "XDG_CONFIG_HOME": str(home),
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_ALLOW_PROTOCOL": "", "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
        "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
        "FIXTURE": str(root), "SELECTION_PROBE": "1", "TMPDIR": str(output / "tmp"),
    }

    def launch(name, actions, *, restore=False, binary=PROBE, path=env["PATH"]):
        run_dir = output / name
        if not restore:
            run_dir.mkdir()
        settings = dict(env, PATH=path, SUPER_GIT_DESKTOP_HOME=str(run_dir / "state"),
                        EVIDENCE=str(run_dir), ACTIONS=actions)
        args = [binary, "--check", "--workspace"]
        if not restore:
            args += ["--tabs", *paths]
        settings["STARTED"] = str(time.time())
        result = subprocess.check_output(args, env=settings, cwd=home, text=True, timeout=120)
        assert snapshot(root) == before
        return result

    def sample(run, name, tab, cursor, *, switch=False):
        row = read(output / run / (name + ".json"))
        current = expected[tab]
        assert row["mgrTabs"] == paths and row["mgrTab"] == TABS.index(tab), name
        assert row["mgrTarget"] == paths[0] and row["refScope"] == "head", name
        assert row["actualHead"] == current["head"] and row["actualBranch"] == current["branch"], name
        assert row["rows"] == current["commits"][:100] and row["selectedRows"] == [cursor], name
        assert row["sha"].endswith(current["commits"][cursor]["sha"]), name
        values = dict(ready=row["navReadyMs"], settled=row["navSettledMs"])
        assert 0 < values["ready"] <= values["settled"], (name, values)
        if switch:
            values["response"] = row["navRespondMs"]
            assert 0 <= values["response"] <= values["ready"], (name, values)
        return values

    starts, restores, first_visits, switches = [], [], [], []
    for trial in range(3):
        name = f"trial-{trial}"
        launch(name, "start|cue-pick 3|main|tab 1|first|cue-pick 4|linked|"
               "tab 0|back|tab 1|next|tab 0|again|tab 1|second|tab 0|last")
        starts.append(sample(name, "start", MAIN, 0))
        first_visits.append(sample(name, "first", LINKED, 0, switch=True))
        for index, label in enumerate(("back", "next", "again", "second", "last")):
            tab, cursor = (MAIN, 3) if index % 2 == 0 else (LINKED, 4)
            switches.append(sample(name, label, tab, cursor, switch=True))
        launch(name, "restart", restore=True)
        restores.append(sample(name, "restart", MAIN, 3))

    path = audit_path(output, root)
    events = output / "reads"
    result = launch("bundle", "", binary=TRIAL, path=path)
    assert expected[MAIN]["head"] in result
    app_reads = events.read_text().splitlines()
    events.write_text("")
    launch("audit", "start|tab 1|switched", path=path)
    sample("audit", "switched", LINKED, 0, switch=True)
    tab_reads = events.read_text().splitlines()
    # A restored remote view still verifies the local checkout. It should
    # only walk the selected ref, even when HEAD points to another commit.
    launch("remote", "start|ref-quick|named")
    events.write_text("")
    result = launch("remote", "", restore=True, binary=TRIAL, path=path)
    assert REMOTE in result and remote in result
    ref_reads = events.read_text().splitlines()
    for reads, logs in ((app_reads, ["head main"]), (tab_reads, ["head main", "head linked"]),
                        (ref_reads, ["ref main"])):
        assert [event for event in reads if event.startswith(("head ", "ref "))] == logs, reads
        allowed = {*logs, "refs main", "status main"}
        if "head linked" in logs:
            allowed.add("refs linked")
        assert all(event in allowed for event in reads), reads
    report = {key: summarize(values) for key, values in (
        ("fresh_profile", starts), ("relaunch", restores), ("first_visit", first_visits),
        ("open_tab_switch", switches))}
    report["reads"] = dict(bundle=app_reads, switch=tab_reads, relaunch_ref=ref_reads)
    report["fingerprint_entries"] = len(before)
    report["unchanged"] = True
    (output / "results.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report))


if __name__ == "__main__":
    run(qa_output())
