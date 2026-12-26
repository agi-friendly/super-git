"""Exercise long, similar folder and branch labels in Repo Manager."""

import json
from pathlib import Path

from dogfood import qa_output
from fixture import expected_log, git
import manager_fixture


# Shared prefixes make clipping and ambiguous short labels easy to spot.
LONG_TABS = (
    "Coastal Observatory and Lighthouse Navigation Field Guide",
    "Coastal Observatory and Lighthouse Navigation Field Guide Evening Route Review",
    "별빛 정원 해안 산책로 야간 관측 자료실",
    "별빛 정원 해안 산책로 야간 관측 자료실 겨울 개정판 Winter Route Review",
)
TABS = manager_fixture.TABS + LONG_TABS


def create(root: Path):
    expected = manager_fixture.create(root)
    manager_fixture.build_family(
        root / LONG_TABS[0], root / LONG_TABS[1],
        "feature/evening-shuttle/review-lighthouse-connections-and-observatory-departures",
        "coastal observatory",
    )
    manager_fixture.build_family(
        root / LONG_TABS[2], root / LONG_TABS[3],
        "feature/winter-trail/별빛-정원-야간-산책로-조명-점검-및-교통편-안내",
        "winter walking trail",
    )
    for name in LONG_TABS:
        tree = root / name
        entry = expected_log(tree)
        entry["head"] = entry["commits"][0]["sha"]
        entry["path"] = git(tree, "rev-parse", "--show-toplevel").decode().rstrip("\n")
        entry["git_dir"] = git(tree, "rev-parse", "--absolute-git-dir").decode().rstrip("\n")
        entry["common_dir"] = git(tree, "rev-parse", "--path-format=absolute", "--git-common-dir").decode().rstrip("\n")
        entry["main"] = entry["git_dir"] == entry["common_dir"]
        expected[name] = entry

    # Replace only the initial manifest just created in this fresh fixture.
    updated = root / "extended.json"
    with updated.open("x", encoding="utf-8") as stream:
        json.dump(expected, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    updated.replace(root / "expected.json")
    return expected


if __name__ == "__main__":
    create(qa_output())
