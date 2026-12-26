"""Exercise the native browser with real local families and ambiguous labels."""

import json
import os
import subprocess
import time

from dogfood import qa_output
from polish_fixture import TABS, LONG_TABS, create
from verify import PROBE, read
from verify_locate import snapshot


def geometry(screen, widths, expected):
    rows = screen["mgrGeometry"]
    assert rows
    main, linked = set(), set()
    for item in rows:
        entry = expected[item["path"]]
        x, width, top, height = item["repoName"]
        branch, branch_width, branch_y, _ = item["repoBranch"]
        spaces, badge_width = item["repoSpaces"][:2]
        action, action_width = item["repoOpen"][:2]
        assert item["repoCheck"][0] == 8
        assert item["repoPath"][0] == x
        assert 0 < width and 0 < branch_width
        assert x + width <= branch or (x == branch and top + height <= branch_y)
        assert branch + branch_width <= spaces and x + width <= spaces
        if item["repoNameText"] == "atlas":
            assert width >= 40
        if entry["branch"] == "main":
            assert branch_width >= 38
        assert spaces + badge_width <= action and action + action_width <= item["width"]
        assert item["repoBranchText"] == entry["branch"]
        assert item["repoNameHelp"] == item["repoNameText"]
        assert item["repoPathHelp"] == entry["path"]
        if entry["main"]:
            main.add(x)
            assert item["repoDisclosure"][0] == 54
        else:
            linked.add(x)
            if len(entry["branch"]) > 30:
                assert min(width, branch_width) >= 104, item
                widths.append([screen["mgrWindow"][0], x, width, branch_width])
    assert len(main) == len(linked) == 1 and min(linked) > max(main)
    assert len({i["repoSpaces"][0] for i in rows}) == 1
    assert len({i["repoOpen"][0] for i in rows}) == 1


def run(output):
    output.mkdir(mode=0o700, parents=True)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    data = create(root)
    by_path = {item["path"]: item for item in data.values()}
    before = snapshot(root)
    home = str(root / ".home")

    def launch(actions):
        env = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(state),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "FIXTURE": str(root),
            "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
        }
        subprocess.run([PROBE, "--check", "--workspace"], env=env, cwd=home, timeout=80, check=True)

    def screen(name):
        return read(screens / (name + ".json"))

    def paths(*indices):
        return [data[TABS[i]]["path"] for i in indices]

    # Two ordinary parent folders and a valid checkout in a single panel.
    launch("empty|manager|start|m-add north;south;별빛 정원|mixed|m-dismiss|clear|"
           "m-add north/atlas;south/atlas;별빛 정원;north/Atlas Review|batch|m-details|details|"
           "m-dismiss|registered|m-star north/atlas|starred|m-browse favorites|one|"
           "m-browse all|all|m-row-open north/Atlas Review|single")
    mixed = screen("mixed")
    assert mixed["mgrAccepted"] == paths(4) and mixed["mgrMain"] == paths(4)
    assert mixed["mgrSearchable"] == [str(root / name) for name in ("north", "south")]
    assert not mixed["mgrRejected"]
    assert "2 to search" in mixed["mgrFolderSummary"]
    assert mixed["mgrFolderDetails"].count("Choose Find Repositories") == 2
    batch = screen("batch")
    assert batch["mgrAccepted"] == paths(0, 2, 4, 1) and not batch["mgrRejected"]
    assert batch["mgrFolderSummary"] == "4 selected    ·    2 added    ·    2 already registered    ·    0 failed"
    assert len(set(batch["mgrMain"])) == 3 and batch["mgrFocus"] == paths(1)[0]
    assert set(screen("one")["mgrVisible"]) <= set(paths(0, 1)) and screen("one")["mgrFavorites"] == paths(0)
    assert screen("single")["sha"].endswith(data[TABS[1]]["head"])

    # Keep an explicit shared member and a folded child that is the only
    # member of its family. Neither confers membership on the parent.
    launch("resumed|manager|first|m-check south/atlas|two|m-as|save|m-name Coast|named|m-apply|coast|"
           "manager|again|m-plus|new|m-name Ferry|name|m-check south/atlas|checked|m-apply|ferry|"
           "manager|groups|m-browse recent|recent|m-browse tabs|tabs|m-browse all|restored|m-work|work")
    fields = {item["path"]: item["repoSpacesText"] for item in screen("groups")["mgrGeometry"]}
    assert fields[paths(0)[0]] == "↳ 1 linked" and fields[paths(2)[0]] == "Coast · Ferry"
    assert screen("recent")["mgrVisible"][:2] == paths(2, 1)
    assert screen("tabs")["mgrVisible"] == paths(2)
    assert screen("work")["mgrGroups"] == [paths(1, 2), paths(2)]
    assert screen("work")["mgrOutside"] and screen("work")["mgrTarget"] == paths(1)[0]

    long_a, _, long_b, _ = LONG_TABS
    launch(f"before|manager|browse|m-add {long_a};{long_b}|long|m-dismiss|hidden|"
           f"m-find winter-trail|filter|m-clear|clear-filter|m-fold {long_a}|open-a|m-fold {long_b}|both|"
           "m-size 1440x800|wide|m-size 1190x650|normal|m-size 1080x625|narrow|"
           "m-check north/atlas|editing|m-cancel|discard|m-work|done")
    assert screen("filter")["mgrVisible"] == paths(9)
    widths = []
    for label in ("wide", "normal", "narrow", "editing"):
        record = screen(label)
        assert len(record["mgrMain"]) == 5
        geometry(record, widths, by_path)
        assert set(paths(6, 7, 8, 9)) <= {r["path"] for r in record["mgrGeometry"]}
    assert len(widths) == 8
    assert screen("editing")["mgrEditor"] and not screen("narrow")["mgrEditor"]
    assert screen("done")["mgrGroups"] == screen("work")["mgrGroups"]
    assert snapshot(root) == before
    result = dict(entries=len(before), unchanged=True, batch=batch["mgrFolderSummary"],
                  mixed=mixed["mgrFolderSummary"], long_rows=widths)
    (output / "verified.json").write_text(json.dumps(result, indent=2))
    print("Verified folder outcomes, row actions, membership, filters and long labels at three sizes.")


if __name__ == "__main__":
    run(qa_output())
