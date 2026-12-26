"""Build two real Work Commit records in an exclusively new demo folder."""

from pathlib import Path
import sys

from fixture import git
from verify import read
from verify_work import APPROVE, TWO, Case


def prepare(output):
    case = Case(output)
    work = case.screens

    def run(name, setup, tree):
        case.screens = work / name
        case.screens.mkdir()

        def edit_after_review():
            # A deliberate index change on the disposable second target
            # leaves the first successful result and a real refusal to inspect.
            notes = tree / "route notes.md"
            notes.write_text("Updated ferry schedule for the evening walk.\n")
            git(tree, "add", "--", "route notes.md")

        case.intervene(setup + "|prepare-work|plan|" + APPROVE +
                       "|target-row 1|ready|execute-after-change|partial", edit_after_review)
        assert case.screen("partial")["workStates"] == ["succeeded", "failed"]
        return read(case.run)["id"]

    # The first checkout has two selected files, including an indexed version
    # with later edits. The drill-down must show only committed content.
    first = run("harbor", TWO.replace("pick 0|a|", "staged|a|"), case.tree(1))
    case.probe("resume|work|retry|review-target|fresh|approve|approved|execute-work|finished|new-work|archived")
    assert case.screen("finished")["workLinked"] == 2
    assert (case.home / f"work-{first}.json").is_file()

    second = run("night",
                 "second|tab 2|timetable|pin|pin-c|type Update the lighthouse timetable|typed-c|pick 0|c|"
                 "tab 3|map|pin|pin-d|type Add the evening ferry stop|typed-d|pick 2|d|"
                 "work|new|work-name Night service|named|choose 0|one|choose 1|two", case.tree(3))
    case.screens = work
    (output / "prepared").write_text(first + "\n" + second + "\n")
    return case


if __name__ == "__main__":
    if not __debug__ or len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -B desktop/tests/history_demo.py <new-output-directory>")
    prepare(Path(sys.argv[1]).resolve())
