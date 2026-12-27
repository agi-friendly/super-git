"""A reviewed working version belongs to one repository incarnation."""

from concurrent.futures import ThreadPoolExecutor
import json
import shutil
import time

from discovery_fixture import checkout, snapshot
from dogfood import qa_output
from verify import PROBE, launch, read
from verify_commit import invoke


def run(output):
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    root, evidence, state = output / "repos", output / "screens", output / "state"
    evidence.mkdir()
    (root / ".home").mkdir(parents=True)
    (root / "expected.json").write_text("{}")
    target = root / "Harbor"
    checkout(target)
    checkout(root / "Garden")
    (target / "draft.txt").write_text("A working version\n")
    request = dict(path=str(target), metadata_only=True)

    def identity():
        return invoke(root / ".home", "desktop-reader", request)["data"]

    original = identity()
    before = snapshot(root)
    # Only this fresh fixture's admin directory moves. Retain both copies.
    actions = ("start|type Preserve this draft|typed|pick 0|selection|stage-review|review|ack|"
               "waiting|after-drift|rejected|cancel|kept")
    with ThreadPoolExecutor(max_workers=1) as pool:
        attempt = pool.submit(launch, PROBE, root, evidence, state, actions=actions, tabs=("Harbor", "Garden"))
        deadline = time.monotonic() + 20
        while not (evidence / "waiting.json").exists():
            if attempt.done():
                attempt.result()
            assert time.monotonic() < deadline, "The staging preview did not open"
            time.sleep(0.02)
        assert snapshot(root) == before
        original_admin = output / "first-admin"
        admin = target / ".git"
        admin.rename(original_admin)
        shutil.copytree(original_admin, admin)
        replaced = identity()
        for key in ("path", "family", "git_dir", "head", "branch"):
            assert replaced[key] == original[key]
        assert replaced["instance"] != original["instance"]
        assert (original_admin / "index").read_bytes() == (admin / "index").read_bytes()
        # The replacement is the only external change. Neither side may
        # receive even a lock, a loose object or an execution receipt.
        swapped, backup = snapshot(root), snapshot(original_admin)
        (evidence / "continue").touch()
        attempt.result()
    assert snapshot(root) == swapped and snapshot(original_admin) == backup
    rejected = read(evidence / "rejected.json")
    assert not rejected["confirm"] and "identity" in rejected["review"].lower(), rejected.get("review")
    kept = read(evidence / "kept.json")
    assert kept["message"] == "Preserve this draft" and kept["working"] == ["draft.txt"]
    assert read(state / "session.json")["target"]["instance"] == original["instance"]
    proof = dict(instance_changed=True, draft_preserved=True, unchanged=True, entries=len(swapped) + len(backup))
    (output / "verified.json").write_text(json.dumps(proof, indent=2) + "\n")
    print("Verified stale approval refusal and unchanged original and replacement repositories.")


if __name__ == "__main__":
    run(qa_output())
