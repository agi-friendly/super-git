"""Pipe-only tests for ManagerPractice --check --timing. No app or Git needed."""

from contextlib import redirect_stderr
import io
import json
import os
from pathlib import Path
import sys
import tempfile
from threading import Event
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import manager_timing as timing


START = b"SGM1 0 host 0 watchdog start\n"
REPORT = b"SGM1 500 host 0 report ok\n"
TIMEOUT = b"SGM1 120000 host 0 watchdog timeout\n"


class TimingChecks(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.base = Path(root.name)
        self.names = timing.names()
        self.events = (START + self.event(0, "stage", 0, "mark")
                       + self.event(0, "invoke", 1, "start") + self.event(0, "worker", 1, "start")
                       + self.event(0, "worker", 1, "ok") + self.event(0, "invoke", 1, "ok"))

    def event(self, ms, group, number, edge):
        return f"SGM1 {ms} {group} {number} {self.names[group][0]} {edge}\n".encode("ascii")

    def capture(self, data, code=0):
        pipe = io.BytesIO(data)
        child = SimpleNamespace(stderr=pipe, returncode=code)
        try:
            with redirect_stderr(io.StringIO()) as stderr:
                with timing.capture(child, self.base) as path:
                    pass
        finally:
            self.assertEqual(pipe.tell(), len(data))
            self.assertNotIn("PRIVATE", stderr.getvalue())
        return path

    def test_summary_keeps_overlapping_workers_separate(self):
        data = START + self.event(2, "stage", 0, "mark") + self.event(4, "invoke", 1, "start")
        for ms, number, edge in [(5, 1, "start"), (10, 2, "start"), (12, 2, "spawn"),
                                 (20, 1, "ok"), (30, 2, "cancel")]:
            data += self.event(ms, "worker", number, edge)
        path = self.capture(data + self.event(31, "invoke", 1, "ok") + REPORT.replace(b"\n", b"\r\n"))
        if os.name != "nt":
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        report = timing.summary(path)
        self.assertTrue(report["reported_ok"])
        self.assertEqual(report["elapsed_ms"], 500)
        self.assertEqual(report["pending"], [])
        worker, = [row for row in report["spans"] if row["group"] == "worker"]
        self.assertEqual((worker["count"], worker["sum_ms"], worker["max_ms"]), (2, 35, 20))
        self.assertNotEqual(path, self.capture(self.events + REPORT))

    def test_child_totals_exclude_unfinished_workers_and_keep_old_traces(self):
        kind = timing.metric_names()[0]
        name, other = self.names["worker"][:2]
        old = timing.summary(self.capture(self.events + REPORT))
        self.assertTrue(old["reported_ok"])
        self.assertEqual(old["child_by_kind"], [])
        self.assertEqual(old["child_coverage"][0]["missing"], 1)
        data = (self.events + self.event(1, "worker", 2, "start")
                + f"SGM1 2 worker 3 {other} start\n".encode()
                + f"SGM2 3 3 {kind} 4 71 29\r\n".encode()
                + f"SGM2 4 2 {kind} 2 50 31\n".encode()
                + f"SGM1 5 worker 3 {other} ok\n".encode()
                + self.event(6, "worker", 2, "ok"))
        passed = timing.summary(self.capture(data + REPORT))
        self.assertTrue(passed["reported_ok"])
        self.assertEqual(passed["child_by_kind"],
                         [dict(kind=kind, covered=2, calls=6, sum_us=121, max_us=31)])
        self.assertIn(dict(name=name, kind=kind, covered=1, calls=2, sum_us=50, max_us=31),
                      passed["child_by_worker"])
        pending = data + self.event(7, "worker", 4, "start") + f"SGM2 8 4 {kind} 1 12 12\n".encode()
        failed = timing.summary(self.capture(pending + TIMEOUT, 7))
        self.assertEqual((failed["reported_ok"], failed["exit_code"]), (False, 7))
        self.assertEqual(failed["child_by_kind"], passed["child_by_kind"])
        self.assertIn(dict(name=name, started=3, covered=1, missing=1, incomplete=1),
                      failed["child_coverage"])

    def test_child_frames_require_a_live_worker_and_unique_allowed_metrics(self):
        kind = timing.metric_names()[0].encode("ascii")
        start = self.events + self.event(1, "worker", 2, "start")
        end = self.event(3, "worker", 2, "ok") + REPORT
        frame = b"SGM2 2 2 " + kind + b" 1 9 9\n"
        for bad in (frame * 2, frame.replace(b" 2 2 ", b" 2 1 "), frame.replace(b" 2 2 ", b" 2 3 "),
                    frame.replace(kind, b"PRIVATE"), frame.replace(kind, b"unknown-kind"),
                    frame.replace(b"1 9 9", b"0 9 9"), frame.replace(b"1 9 9", b"65536 9 9"),
                    frame.replace(b"1 9 9", b"1 120000001 9"), frame.replace(b"1 9 9", b"1 9 10"),
                    frame[:-1] + b" PRIVATE\n", frame[:-1]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.capture(start + bad + end)
        with patch.object(timing, "LIMIT", 9), self.assertRaises(ValueError):
            self.capture(start + frame + end)
        path = self.capture(start + frame + end)
        rows = path.read_bytes().splitlines(keepends=True)
        metric = next(row for row in rows if b'"group":"child"' in row)
        for bad in (metric * 2, metric.replace(b'"count":1', b'"count":true')):
            path.write_bytes(b"".join(rows).replace(metric, bad))
            with self.assertRaises(ValueError):
                timing.summary(path)

    def test_watchdog_without_report_keeps_last_stage_and_pending(self):
        data = (START + self.event(20, "stage", 0, "mark") + self.event(30, "invoke", 1, "start")
                + self.event(160, "worker", 2, "start") + self.event(170, "worker", 2, "sent"))
        report = timing.summary(self.capture(data + TIMEOUT, 1))
        self.assertEqual(report["terminal"], "watchdog")
        self.assertEqual(report["stage"], self.names["stage"][0])
        self.assertEqual([r["edge"] for r in report["pending"]], ["start", "sent"])
        self.assertEqual(report["pending"][1]["age_ms"], 119840)
        self.assertEqual(report["pending"][1]["edge_ms"], 119830)
        self.assertEqual(report["stage_ms"], 119980)
        self.assertFalse(report["reported_ok"])

    def test_worker_timeout_is_distinct_from_the_launch_watchdog(self):
        data = self.events + self.event(5, "worker", 2, "start")
        data += self.event(15, "worker", 2, "spawn") + self.event(18, "worker", 2, "sent")
        data += self.event(45018, "worker", 2, "timeout")
        data += b"SGM1 45020 host 0 report error\n"
        result = timing.summary(self.capture(data, 1))
        self.assertEqual(result["terminal"], "report_error")
        self.assertFalse(result["reported_ok"])
        self.assertEqual(result["pending"], [])
        worker, = [r for r in result["spans"] if r["group"] == "worker"]
        self.assertEqual(worker["outcomes"], {"ok": 1, "timeout": 1})
        last, = [r for r in result["worker_phases"] if r["to"] == "timeout"]
        self.assertEqual(last["max_ms"], 45000)

    def test_pending_worker_visible_before_child_exit(self):
        # Block the simulated child at a pipe boundary, never on a timer.
        waiting, finish = Event(), Event()

        class Pipe(io.BytesIO):
            def readline(self, size):
                line = super().readline(size)
                if line == TIMEOUT:
                    waiting.set()
                    finish.wait(5)
                return line

        pipe = Pipe(START + self.event(15, "worker", 1, "start") + TIMEOUT)
        child = SimpleNamespace(stderr=pipe, returncode=None)
        with redirect_stderr(io.StringIO()), timing.capture(child, self.base) as path:
            try:
                self.assertTrue(waiting.wait(5))
                current = timing.summary(path)
                self.assertFalse(current["complete"])
                self.assertEqual(current["pending"][0]["group"], "worker")
            finally:
                child.returncode = 1
                finish.set()
        self.assertEqual(timing.summary(path)["terminal"], "watchdog")

    def test_failed_exit_is_not_replaced_by_capture_error(self):
        path = self.capture(START + b"SGM1 bad PRIVATE\n" + TIMEOUT, 7)
        self.assertEqual(json.loads(path.read_bytes().splitlines()[-1])["code"], 7)
        self.assertFalse(timing.summary(path)["complete"])
        self.assertNotIn(b"PRIVATE", path.read_bytes())
        failed = self.capture(START + REPORT.replace(b"ok", b"error"), 1)
        self.assertEqual(timing.summary(failed)["terminal"], "report_error")
        self.assertFalse(timing.summary(self.capture(START + REPORT, 1))["reported_ok"])

    def test_unrelated_stderr_is_not_carried_into_evidence(self):
        path = self.capture(self.events + b"PRIVATE " * 100 + REPORT + b"\xff\n" + REPORT)
        self.assertNotIn(b"PRIVATE", path.read_bytes())
        self.assertEqual(len(path.read_bytes().splitlines()), 8)

    def test_missing_probes_never_pass(self):
        for group in (b"stage", b"invoke", b"worker"):
            data = b"".join(line for line in self.events.splitlines(keepends=True)
                            if group != line.split()[2])
            with self.subTest(group=group), self.assertRaises(ValueError):
                self.capture(data + REPORT)

    def test_unclosed_pipe_cannot_block_or_pass(self):
        release = Event()

        class Pipe(io.BytesIO):
            def readline(self, size):
                line = super().readline(size)
                if not line:
                    release.wait(5)
                return line

        child = SimpleNamespace(stderr=Pipe(self.events + REPORT), returncode=0)
        try:
            with patch.object(timing, "JOIN_SECONDS", 0.05), redirect_stderr(io.StringIO()):
                with self.assertRaises(ValueError), timing.capture(child, self.base):
                    pass
        finally:
            release.set()

    def test_bad_framing_cannot_succeed(self):
        for bad in (b"SGM1 1 host 0 PRIVATE ok\n", b"SGM1 10000000 host 0 watchdog start\n",
                    b"SGM1 2 host 65536 report ok\n", b"SGM1 2 host 0 report ok PRIVATE\n",
                    b"SGM1 2 host 0 report bad\n", b"SGM1 " + b"x" * 900 + b"\n",
                    b"SGM1 2 worker 0 watchdog ok\n", TIMEOUT, REPORT,
                    b"SGM1 1 host 0 limit dropped\n",
                    self.event(30, "invoke", 1, "start") + self.event(25, "invoke", 1, "ok"),
                    self.event(1, "worker", 0, "dropped")):
            with self.subTest(frame=bad[:20]), self.assertRaises(ValueError):
                self.capture(self.events + bad + REPORT)
        for data in (self.events, REPORT, self.events + REPORT + b"SGM1 123", self.events + REPORT + b"SGM1"):
            with self.assertRaises(ValueError):
                self.capture(data)

    def test_limits_and_io_failure_keep_draining(self):
        with patch.object(timing, "LIMIT", 8):
            with self.assertRaises(ValueError):
                self.capture(self.events + self.event(0, "stage", 0, "mark") * 30 + REPORT)
        with patch.object(timing, "write", side_effect=OSError()):
            with self.assertRaises(ValueError):
                self.capture(self.events + REPORT)
            self.capture(START + TIMEOUT, 8)

    def test_truncated_or_injected_file_is_never_reported_ok(self):
        path = self.capture(self.events + REPORT)
        rows = path.read_bytes().splitlines(keepends=True)
        path.write_bytes(b"".join(rows[:-1]))
        self.assertFalse(timing.summary(path)["reported_ok"])
        for bad in (b'{"PRIVATE":1}\n', rows[0].replace(b"watchdog", b"PRIVATE"), rows[1][:-1]):
            path.write_bytes(rows[0] + bad)
            with self.assertRaises(ValueError):
                timing.summary(path)


if __name__ == "__main__":
    unittest.main()
