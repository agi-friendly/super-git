"""Capture the hidden Manager check. Summarize with python3 -IB manager_timing.py FILE."""

from collections import defaultdict
from contextlib import contextmanager, nullcontext
import io
import json
import os
from pathlib import Path
import re
import sys
import tempfile
from threading import Thread


LIMIT = 8192
LINE = 256
JOIN_SECONDS = 2
GROUPS = {"host", "stage", "invoke", "worker"}
ENDS = {"ok", "error", "cancel", "timeout", "returned"}
EDGES = ENDS | {"start", "mark", "spawn", "sent", "exit", "pipes", "dropped"}
FRAME = re.compile(rb"SGM1 ([0-9]{1,7}) ([a-z]+) ([0-9]{1,5}) ([a-z0-9_-]+) ([a-z]+)\r?\n")
CHILD = re.compile(rb"SGM2 ([0-9]{1,7}) ([0-9]{1,5}) ([a-z0-9_-]{1,64}) "
                   rb"([0-9]{1,5}) ([0-9]{1,9}) ([0-9]{1,9})\r?\n")


def names():
    allowed = json.loads(Path(__file__).with_name("manager_timing.json").read_bytes())
    if (not isinstance(allowed, dict) or allowed.keys() != GROUPS
            or any(not isinstance(items, list) or not items or any(
                not isinstance(name, str) or not re.fullmatch("[a-z0-9_-]{1,64}", name)
                for name in items) for items in allowed.values())):
        raise ValueError("Invalid timing manifest.")
    return allowed


def metric_names():
    labels = json.loads(Path(__file__).with_name("worker_metrics.json").read_bytes())
    if (not isinstance(labels, list) or not labels or any(
            not isinstance(label, str) or not re.fullmatch("[a-z0-9_-]{1,64}", label)
            for label in labels) or len(set(labels)) != len(labels)):
        raise ValueError("Invalid worker metric manifest.")
    return labels


def parse(line):
    frame = FRAME.fullmatch(line)
    if frame:
        ms, group, number, name, edge = frame.groups()
        return dict(ms=int(ms), group=group.decode(), id=int(number),
                    name=name.decode(), edge=edge.decode())
    frame = CHILD.fullmatch(line)
    if frame:
        ms, number, kind, count, total, longest = frame.groups()
        return dict(ms=int(ms), group="child", id=int(number), kind=kind.decode(),
                    count=int(count), self_us=int(total), max_us=int(longest))
    return None


def valid(event, allowed):
    if not (isinstance(event, dict) and event.keys() == {"ms", "group", "id", "name", "edge"}
            and type(event["ms"]) is int and 0 <= event["ms"] <= 9999999
            and type(event["id"]) is int and 0 <= event["id"] <= 65535
            and isinstance(event["group"], str) and event["group"] in allowed
            and event["name"] in allowed[event["group"]]
            and isinstance(event["edge"], str) and event["edge"] in EDGES):
        return False
    group, number, edge = event["group"], event["id"], event["edge"]
    if group == "stage":
        return number == 0 and edge == "mark"
    if group == "invoke":
        return number > 0 and edge in ("start", "ok", "error")
    if group == "worker":
        return number > 0 and edge not in ("mark", "dropped")
    if event["name"] == "report":
        return number == 0 and edge in ("ok", "error")
    if event["name"] == "watchdog":
        return number == 0 and edge in ("start", "timeout")
    return True


def write(stream, value):
    data = json.dumps(value, separators=(",", ":")).encode("ascii") + b"\n"
    if stream.write(data) != len(data):
        raise OSError("Incomplete timing record.")
    stream.flush()


class Workers:
    """Apply the same worker ownership rules on the pipe and on replay."""

    def __init__(self):
        self.kinds = metric_names()
        self.names = {}
        self.metrics = defaultdict(dict)
        self.ended = set()

    def accept(self, row, allowed):
        if isinstance(row, dict) and row.get("group") == "child":
            if not (row.keys() == {"ms", "group", "id", "kind", "count", "self_us", "max_us"}
                    and type(row["ms"]) is int and 0 <= row["ms"] <= 9999999
                    and type(row["id"]) is int and row["id"] in self.names and row["id"] not in self.ended
                    and type(row["count"]) is int and 1 <= row["count"] <= 65535
                    and type(row["self_us"]) is int and type(row["max_us"]) is int
                    and 0 <= row["max_us"] <= row["self_us"] <= 120000000
                    and row["kind"] in self.kinds and row["kind"] not in self.metrics[row["id"]]):
                return False
            self.metrics[row["id"]][row["kind"]] = row
            return True
        if not valid(row, allowed):
            return False
        if row["group"] == "worker":
            number = row["id"]
            if row["edge"] == "start":
                if number in self.names:
                    return False
                self.names[number] = row["name"]
            elif self.names.get(number) != row["name"] or number in self.ended:
                return False
            elif row["edge"] in ENDS:
                self.ended.add(number)
        return True

    def summary(self):
        # A watchdog can interrupt a child report mid-stream. Keep those
        # rows in the trace but never mix them into completed observations.
        coverage = defaultdict(lambda: dict(started=0, covered=0, missing=0, incomplete=0))
        by_kind, by_worker = defaultdict(list), defaultdict(list)
        for number, name in self.names.items():
            stats = coverage[name]
            stats["started"] += 1
            if number not in self.ended:
                stats["incomplete"] += 1
            elif not self.metrics[number]:
                stats["missing"] += 1
            else:
                stats["covered"] += 1
                for kind, row in self.metrics[number].items():
                    by_kind[kind].append(row)
                    by_worker[name, kind].append(row)

        def totals(rows):
            return dict(covered=len(rows), calls=sum(r["count"] for r in rows),
                        sum_us=sum(r["self_us"] for r in rows), max_us=max(r["max_us"] for r in rows))

        return {
            "child_coverage": [dict(name=n, **s) for n, s in sorted(coverage.items())],
            "child_by_kind": [dict(kind=k, **totals(rows)) for k, rows in sorted(by_kind.items())],
            "child_by_worker": [dict(name=n, kind=k, **totals(rows))
                                for (n, k), rows in sorted(by_worker.items())],
        }


class Trace:
    def __init__(self, stream, allowed):
        self.stream = stream
        self.allowed = allowed
        self.workers = Workers()
        self.invalid = False
        self.ended = False
        self.count = 0
        self.last = 0
        self.groups = set()
        self.stop = False
        self.watchdog = False
        self.timed_out = False
        self.report = None

    def drain(self, pipe):
        # Keep draining even if a capture fails. A full stderr pipe must
        # never turn an independent observation into a watchdog failure.
        try:
            while not self.stop:
                line = pipe.readline(LINE)
                if self.stop:
                    return
                if not line:
                    self.ended = True
                    return
                if not line.endswith(b"\n"):
                    if b"SGM" in line:
                        self.invalid = True
                    # A tail of an oversized diagnostic is never a new frame.
                    while not self.stop and line and not line.endswith(b"\n"):
                        line = pipe.readline(LINE)
                    continue
                if b"SGM" not in line:
                    continue
                event = parse(line)
                if (not event or self.count >= LIMIT or event["ms"] < self.last
                        or not self.workers.accept(event, self.allowed)):
                    self.invalid = True
                    continue
                self.last = event["ms"]
                group, name, edge = event["group"], event.get("name"), event.get("edge")
                if group != "child":
                    self.groups.add(group)
                self.count += 1
                if edge == "dropped":
                    self.invalid = True
                if group == "host" and name == "watchdog":
                    if edge == "start":
                        if self.watchdog:
                            self.invalid = True
                        self.watchdog = True
                    elif edge == "timeout":
                        self.timed_out = True
                if group == "host" and name == "report":
                    if self.report is not None:
                        self.invalid = True
                    self.report = event["edge"]
                try:
                    write(self.stream, event)
                except (OSError, ValueError):
                    self.invalid = True
        except (OSError, ValueError):
            self.invalid = True

    def receive(self, source):
        with source as pipe:
            self.drain(pipe)


@contextmanager
def capture(child, directory):
    """The launcher owns the validated private directory and stdout broker."""
    allowed = names()
    fd, path = tempfile.mkstemp(prefix="manager-timing-", suffix=".jsonl", dir=directory)
    # Do not defer a disk error until close: that could mask a failed child.
    with os.fdopen(fd, "wb", buffering=0) as stream:
        print("Manager timing:", Path(path).name, file=sys.stderr, flush=True)
        trace = Trace(stream, allowed)
        # A leaked descendant handle could hold stderr past the child exit.
        # Read a duplicate so Popen.close cannot wait on the reader's lock.
        try:
            source = os.fdopen(os.dup(child.stderr.fileno()), "rb")
        except io.UnsupportedOperation:
            source = nullcontext(child.stderr)
        reader = Thread(target=trace.receive, args=(source,), daemon=True)
        reader.start()
        # On a broker exception the caller must kill the child before any
        # pipe join. An interrupted capture deliberately has no final record.
        try:
            yield Path(path)
            reader.join(JOIN_SECONDS)
        finally:
            trace.stop = True
        code = child.returncode
        # A clean exit with a disconnected web probe is not usable evidence.
        broken = (code is None or reader.is_alive() or not trace.ended or trace.invalid or not trace.watchdog
                  or (code == 0 and (trace.timed_out or trace.report != "ok" or trace.groups != GROUPS)))
        try:
            write(stream, {"capture": "invalid" if broken else "complete", "code": code})
        except (OSError, ValueError):
            broken = True
        if trace.timed_out:
            print("The hidden Manager check reached its 120-second watchdog.", file=sys.stderr)
        if broken:
            print("Manager timing capture incomplete.", file=sys.stderr)
            if not code:
                raise ValueError("Incomplete timing capture.")


def summary(path):
    allowed = names()
    workers = Workers()
    samples = defaultdict(list)
    outcomes = defaultdict(lambda: defaultdict(int))
    phases = defaultdict(list)
    pending = {}
    stage = None
    last = 0
    terminal = None
    groups = set()
    footer = None
    dropped = False
    watchdog_start = None
    with Path(path).open("rb") as stream:
        for index in range(LIMIT + 2):
            raw = stream.readline(LINE)
            if not raw:
                break
            if not raw.endswith(b"\n") or footer is not None:
                raise ValueError("Invalid timing line.")
            row = json.loads(raw)
            if isinstance(row, dict) and row.keys() == {"capture", "code"}:
                if type(row["code"]) is not int or row["capture"] not in ("complete", "invalid"):
                    raise ValueError("Invalid timing footer.")
                footer = row
                continue
            if index >= LIMIT or not workers.accept(row, allowed) or row["ms"] < last:
                raise ValueError("Invalid timing record.")
            last = row["ms"]
            if row["group"] == "child":
                continue
            ms, group, name, edge = row["ms"], row["group"], row["name"], row["edge"]
            groups.add(group)
            key = (group, name, row["id"])
            if edge == "dropped":
                dropped = True
            elif group == "host" and name == "watchdog":
                if edge == "timeout":
                    terminal = "watchdog"
                elif watchdog_start is not None:
                    raise ValueError("Duplicate watchdog.")
                else:
                    watchdog_start = ms
            elif group == "host" and name == "report":
                if terminal in ("report_ok", "report_error"):
                    raise ValueError("Duplicate report.")
                if terminal != "watchdog":
                    terminal = "report_" + edge
            elif group == "stage" and edge == "mark":
                if stage:
                    samples[("stage", stage[0])].append(ms - stage[1])
                stage = (name, ms)
            elif edge == "start":
                if key in pending:
                    raise ValueError("Duplicate timing start.")
                pending[key] = (ms, edge, ms)
            elif key in pending:
                start, previous, previous_ms = pending[key]
                if group == "worker":
                    phases[(name, previous, edge)].append(ms - previous_ms)
                if edge in ENDS:
                    outcomes[(group, name)][edge] += 1
                    samples[(group, name)].append(ms - start)
                    del pending[key]
                else:
                    pending[key] = (start, edge, ms)
    if stage and terminal in ("report_ok", "report_error"):
        samples[("stage", stage[0])].append(last - stage[1])
        stage = None
    complete = bool(footer and footer["capture"] == "complete" and watchdog_start is not None
                    and not dropped)
    return {
        "terminal": terminal or "no_report", "elapsed_ms": last,
        "watchdog_ms": last - watchdog_start if watchdog_start is not None else None,
        "complete": complete, "exit_code": footer["code"] if footer else None,
        "reported_ok": complete and groups == GROUPS and terminal == "report_ok" and footer["code"] == 0,
        "missing_groups": sorted(GROUPS - groups),
        **workers.summary(),
        "stage": stage[0] if stage else None,
        "stage_ms": last - stage[1] if stage else None,
        "pending": [{"group": g, "name": n, "id": i, "edge": edge,
                     "age_ms": last - start, "edge_ms": last - change}
                    for (g, n, i), (start, edge, change) in pending.items()],
        "worker_phases": [{"name": n, "from": a, "to": b, "count": len(times),
                           "sum_ms": sum(times), "max_ms": max(times)}
                          for (n, a, b), times in sorted(phases.items())],
        # Concurrent spans can overlap. Their sum is not elapsed wall time.
        "spans": [{"group": g, "name": n, "count": len(times), "sum_ms": sum(times),
                   "max_ms": max(times), "outcomes": dict(outcomes[(g, n)])}
                  for (g, n), times in sorted(samples.items())],
    }


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 -IB manager_timing.py FILE")
    try:
        result = summary(sys.argv[1])
    except (OSError, ValueError, RecursionError):
        raise SystemExit("Cannot read timing capture.") from None
    print(json.dumps(result, indent=2))
    raise SystemExit(0 if result["reported_ok"] else 1)
