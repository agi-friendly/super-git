"""Offscreen Work-log selection. All clipboard assertions use a unique test board."""

import json
import os
import subprocess
import time

from dogfood import CHECKOUT, qa_output
from fixture import git
from selection_fixture import MESSAGE, SUBJECT, TABS, create
from verify import APP, PROBE, read
from verify_locate import snapshot


DRAFT = "Review last departure"


def tsv(rows):
    def cell(text):
        return text.replace("\t", " ").replace("\n", " ").replace("\r", " ")
    return "\n".join("\t".join(map(cell, row)) for row in rows)


def run(output):
    output.mkdir(parents=True)
    root, state, screens = output / "repos", output / "state", output / "screens"
    screens.mkdir()
    expected = create(root)
    north, south, linked, empty = [root / name for name in TABS]
    before = snapshot(root)
    home = str(root / ".home")
    ids = [item["sha"] for item in expected[TABS[0]]["commits"]]
    assert ids == [item["sha"] for item in expected[TABS[1]]["commits"]] and len(ids) > 100
    assert len(expected[TABS[0]]["commits"][1]["parents"]) == 2

    def launch(actions, binary=PROBE, tabs=False, profile=state):
        settings = {
            "PATH": os.environ["PATH"], "HOME": home, "XDG_CONFIG_HOME": home,
            "SUPER_GIT_HOME": str(output / "cli"), "SUPER_GIT_DESKTOP_HOME": str(profile),
            "SUPER_GIT_DOGFOOD_ROOT": str(output / "examples"),
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1", "GIT_ALLOW_PROTOCOL": "",
            "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0",
            "FIXTURE": str(root), "EVIDENCE": str(screens), "ACTIONS": actions, "STARTED": str(time.time()),
            "SELECTION_PROBE": "1",
        }
        args = [binary, "--check", "--workspace"]
        if tabs:
            args.extend(["--tabs", north, south, linked, empty])
        result = subprocess.run(args, cwd=home, env=settings, timeout=75, text=True, stdout=subprocess.PIPE, check=True)
        assert snapshot(root) == before
        return result.stdout

    def screen(name):
        return read(screens / (name + ".json"))

    def selection(name, *indexes):
        row = screen(name)
        assert row["selectedRows"] == list(indexes), (name, row["selectedRows"])
        if len(indexes) > 1:
            assert not row["logInspect"] and not row["logMark"]
            assert "⌘C" in row["sha"] and "Select one commit" in row["parents"]
            assert row["logSubject"] == f"{len(indexes)} commits selected"
        assert row["mgrTarget"] == str(north) and row["message"] == DRAFT and row["files"] == ["draft.txt"]
        return row

    def copied(name):
        row = screen(name)
        assert row["clipboard"] == tsv(row["visibleText"]), name
        return row

    launch("start|type " + DRAFT + "|typed|pick 0|draft|cue-pick 1|plain|cmd-click 4|separate|"
           "cmd-click 4|removed|cue-pick 1|anchor|shift-click 4|range|cue-pick 0|first|down|arrow|"
           "shift-down|extended|up|up-again|multi 0,3,5|group|cmd-copy|copied|log-menu 3|context|"
           "log-action sha|ids|log-button subject|subjects|log-move Author,1|moved|cmd-copy|reordered|"
           "log-menu 0|within|log-menu 1|outside|log-action details|detail|close-detail|back", tabs=True)
    selection("plain", 1)
    selection("separate", 1, 4)
    selection("removed", 1)
    selection("range", 1, 2, 3, 4)
    selection("arrow", 1)
    selection("extended", 1, 2)
    assert len(screen("up-again")["selectedRows"]) == 1
    selection("copied", 0, 3, 5)
    view = copied("copied")
    assert view["columns"] == ["Commit", "Subject", "Author", "Date"]
    top = "[HEAD → main]  " + SUBJECT
    assert view["visibleText"][0][0] == ids[0][:10] and view["visibleText"][0][1] == top
    assert view["clipboard"].splitlines()[0].split("\t")[1] == top.replace("\t", " ")
    multi = selection("context", 0, 3, 5)
    assert not multi["logMenu"]["message"] and "details" not in multi["logMenu"]
    assert screen("ids")["clipboard"] == "\n".join(ids[i] for i in (0, 3, 5))
    assert screen("subjects")["clipboard"] == "\n".join(view["rows"][i]["subject"] for i in (0, 3, 5))
    assert copied("reordered")["columns"] == ["Author", "Commit", "Subject", "Date"]
    selection("within", 0, 3, 5)
    assert selection("outside", 1)["logMenu"]["details"]
    assert screen("detail")["commitID"] == ids[1]

    launch("resumed-layout|nav-reset|single|cue-pick 0|top|log-action message|text|log-action sha|one-id|message-move 2|changed|"
           "message-replaced|replaced|copy-text draft|editor|find photo|filtered|copy-text search|field|"
           "clear|cleared|log-deselect|deselected")
    assert screen("resumed-layout")["columns"] == screen("reordered")["columns"]
    assert screen("single")["columns"] == view["columns"]
    text = screen("text")["clipboard"]
    assert text == MESSAGE + "\n" and text.encode() == git(north, "show", "-s", "--format=format:%B", ids[0])
    assert screen("one-id")["clipboard"] == screen("changed")["clipboard"] == ids[0]
    assert screen("changed")["changeCount"] == screen("one-id")["changeCount"]
    assert screen("replaced")["clipboard"] == "newer private copy"
    assert screen("editor")["copyFocus"] == "draft" and screen("editor")["clipboard"] == DRAFT
    assert screen("field")["copyFocus"] == "search" and screen("field")["clipboard"] == "photo" and screen("field")["selectedRows"] == [0]
    assert not screen("deselected")["logCopy"] and not screen("deselected")["sha"]

    # Append to the list, then cross the original page boundary. Reordering
    # a header must not move the logical commit, cues or review columns.
    launch("page|cue-pick 3|cursor|multi 0,99|ends|more|paged|cmd-copy|paged-copy|"
           "cue-pick 98|low|shift-click 101|boundary|log-action sha|boundary-ids|"
           "log-all|all-rows|log-action sha|all-ids|multi 0,2|temporary")
    assert len(selection("paged", 0, 99)["rows"]) == len(ids)
    copied("paged-copy")
    selection("boundary", 98, 99, 100, 101)
    assert screen("boundary-ids")["clipboard"] == "\n".join(ids[98:102])
    assert screen("all-rows")["selectedRows"] == list(range(len(ids)))
    assert screen("all-ids")["clipboard"] == "\n".join(ids)
    assert ids[98] in launch("", APP)
    launch("restored|multi 1,4|before-filter|find photo|photo|clear|unfiltered|multi 0,2|before-tab|"
           "tab 1|south|pair|both|multi 0,1|twins|cmd-copy|twins-rows|log-action paths|paths|"
           "log-action sha|twice|log-move Graph,2|moved-source|cmd-copy|reordered-source|"
           "more|older|log-action paths|paths-again|pair|separated")
    assert selection("restored", 98)["sha"].endswith(ids[98])
    assert len(screen("photo")["selectedRows"]) == 1 and "Source" in screen("photo")["columns"]
    assert len(screen("unfiltered")["selectedRows"]) == len(screen("south")["selectedRows"]) == 1
    pair = selection("twins", 0, 1)
    assert [row["sha"] for row in pair["rows"][:2]] == [ids[0], ids[0]]
    assert len({v[0] for v in pair["identities"][:2]}) == 2
    assert len({v[1] for v in pair["identities"][:2]}) == 2
    assert "north/atlas" in pair["target"] and "south/atlas" in pair["viewing"]
    assert pair["sources"][:2] == ["south/atlas", "north/atlas"]
    assert pair["rowPaths"][:2] == [str(south), str(north)]
    assert copied("twins-rows")["columns"][0] == "Source"
    paths = "\n".join(f"{tree}\t{ids[0]}" for tree in (south, north))
    assert screen("paths")["clipboard"] == paths == screen("paths-again")["clipboard"]
    assert screen("twice")["clipboard"] == ids[0] + "\n" + ids[0]
    assert copied("reordered-source")["columns"] == ["Commit", "Subject", "Source", "Author", "Date"]
    assert len(selection("older", 0, 1)["rows"]) == len(ids) * 2
    assert selection("separated", 0)["sha"].endswith(ids[0])

    # Switch scope after a batch. The reference snapshot and checkpoint
    # labels must stay aligned with actual rows as new pages arrive.
    launch("resumed-source|nav-reset|same|multi 0,1|two|ref-all|all-refs|checkpoint|sheet|check-ack|allowed|check-save|saved|"
           "cues|form|cue-enable|enabled|cue-authors Atlas Demo|authors|cue-apply|decorated|"
           "multi 0,1,4|marked|log-move Cues,1|moved-cues|cmd-copy|annotated|more|refs-more|"
           "cmd-copy|loaded-copy|ref-head|head|cue-pick 0|tip|ref-all|back-to-refs")
    assert screen("resumed-source")["navColumnOrder"] == screen("reordered-source")["navColumnOrder"]
    assert len(screen("all-refs")["selectedRows"]) == 1
    selection("marked", 0, 1, 4)
    annotated = copied("annotated")
    assert annotated["columns"][0] == "Cues" and "Since" in annotated["columns"]
    assert annotated["columns"] == copied("loaded-copy")["columns"]
    assert screen("loaded-copy")["clipboard"] == annotated["clipboard"]
    selection("refs-more", 0, 1, 4)
    assert len(screen("head")["selectedRows"]) == 1
    tip_index = next(i for i, row in enumerate(screen("back-to-refs")["rows"]) if row["sha"] == ids[0])
    launch(f"refs|cue-pick {tip_index}|ref-tip|log-button message|ref-copy|"
           "tab 2|sibling|tab 3|unborn")
    assert screen("ref-copy")["clipboard"] == text
    assert screen("sibling")["rowPaths"][0] == str(linked)
    assert not screen("unborn")["selectedRows"] and not screen("unborn")["logCopy"]
    assert not (state / "fetch.json").exists() and not (state / "work-run.json").exists()
    # A display name is not proof of a shared history. Two repositories
    # with identical aliases and object IDs must remain separate sources.
    launch("duplicate|nav-context-alias 0|name-north|nav-alias Map|north-name|nav-save|north-map|"
           "tab 1|other-map|nav-context-alias 1|name-south|nav-alias Map|south-name|nav-save|south-map|"
           "pair|both-maps|multi 0,1|same-id|cmd-copy|mapped|log-action paths|exact",
           tabs=True, profile=output / "aliases")
    alias_copy = copied("mapped")
    assert alias_copy["navAliases"][:2] == ["Map", "Map"]
    assert alias_copy["tabs"][:2] == ["Map · north", "Map · south"]
    assert alias_copy["sources"][:2] == ["Map · south/atlas", "Map · north/atlas"]
    assert alias_copy["rowPaths"][:2] == [str(south), str(north)]
    assert [r["sha"] for r in alias_copy["rows"][:2]] == [ids[0], ids[0]]
    assert screen("exact")["clipboard"] == paths
    assert snapshot(root) == before
    result = dict(sha=ids[0], combined=len(pair["rows"]), expanded=len(screen("older")["rows"]),
                  filtered_columns=screen("photo")["columns"], cue_columns=annotated["columns"],
                  entries=len(before), private_board=True, unchanged=True)
    (output / "verified.json").write_text(json.dumps(result, indent=2))
    print("Verified modified clicks, keys, visible-column copy, text focus, stable paging, references and duplicate SHAs.")


if __name__ == "__main__":
    run(qa_output())
