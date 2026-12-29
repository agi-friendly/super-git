"""Check the main-only chooser protocol without opening a window or reading a checkout."""

from contextlib import redirect_stderr
import io
import json
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import organizer
import primary_picker as native

PICK = b"SG_PICK primary\n"
CONFIRM = b"SG_CONFIRM primary\n"
MAIN = '/example/\u1100\u1161 Garden /$() "한글" 🦉'
PROFILE = Path("/example/main-check-test/profile")


def run_pipe(data, picker=None, *, check=False, demo=False):
    child = SimpleNamespace(stdin=io.BytesIO(), stdout=io.BytesIO(data))
    organizer.broker(child, PROFILE, "stamp" if demo else None, check, PROFILE.parent, primary=picker)
    return [json.loads(line) for line in child.stdin.getvalue().splitlines()]


class PickerSyntax(unittest.TestCase):
    def test_scripts_parse_without_running_native_code(self):
        for script in (native.PICKER, native.CONFIRM):
            subprocess.run(["node", "--check"], input=script.encode("utf-8"), check=True)


class PrimaryPickerTests(unittest.TestCase):
    def setUp(self):
        # A failed test must never fall through to the OS dialog.
        block = patch.object(subprocess, "run", side_effect=AssertionError("No external process"))
        self.dialog = block.start()
        self.addCleanup(block.stop)
        platform = patch.object(sys, "platform", "darwin")
        platform.start()
        self.addCleanup(platform.stop)
        self.picker = native.Picker(PROFILE.parent, {"HOME": "/example"})

    def answers(self, *values):
        self.dialog.side_effect = [SimpleNamespace(returncode=0, stdout=json.dumps(v).encode() + b"\n")
                                   for v in values]

    def test_exact_path_passes_by_stdin_only(self):
        self.answers(MAIN, True)
        self.assertEqual(run_pipe(PICK + CONFIRM, self.picker), [{"path": MAIN}, {"confirmed": True}])
        choose, confirm = self.dialog.call_args_list
        for call, script in ((choose, native.PICKER), (confirm, native.CONFIRM)):
            self.assertEqual(call.args[0], ["/usr/bin/osascript", "-l", "JavaScript", "-e", script])
            self.assertNotIn(MAIN, str(call.args))
            self.assertNotIn(MAIN, str(call.kwargs["env"]))
            self.assertEqual(call.kwargs["stderr"], subprocess.DEVNULL)
        self.assertEqual(choose.kwargs["input"], b"")
        self.assertEqual(json.loads(confirm.kwargs["input"]), MAIN)
        self.assertFalse(self.picker.confirm())
        self.assertEqual(self.dialog.call_count, 2)

    def test_only_the_same_unicode_spelling_can_be_confirmed(self):
        def exact(value):
            return b"SG_CONFIRM primary-spelling " + json.dumps(value).encode("ascii") + b"\n"

        self.answers("/Main/가", True)
        self.assertEqual(run_pipe(PICK + exact("/Main/가"), self.picker)[-1], {"confirmed": True})
        self.assertEqual(json.loads(self.dialog.call_args.kwargs["input"]), "/Main/가")
        for spelling in ("/MAIN/가", "/Main/나", "/unrelated", "/Main//가"):
            self.answers("/Main/가")
            self.assertEqual(run_pipe(PICK + exact(spelling), self.picker)[-1], {"failed": True})
            self.assertFalse(self.picker.confirm())

    def test_only_explicit_cancellation_is_a_cancel(self):
        self.answers(None, MAIN, False)
        self.assertEqual(run_pipe(PICK + PICK + CONFIRM, self.picker),
                         [{"path": None}, {"path": MAIN}, {"confirmed": False}])
        for answer in (None, "true", 1, {"confirmed": True}):
            self.answers(MAIN, answer)
            self.assertEqual(run_pipe(PICK + CONFIRM, self.picker)[-1], {"failed": True})
            self.assertFalse(self.picker.confirm())

    def test_failed_process_or_invalid_output_is_recoverable(self):
        valid = SimpleNamespace(returncode=0, stdout=json.dumps(MAIN).encode())
        yes = SimpleNamespace(returncode=0, stdout=b"true")
        errors = [OSError("private"), subprocess.SubprocessError("private"),
                  SimpleNamespace(returncode=1, stdout=b'"private"')]
        errors.extend(SimpleNamespace(returncode=0, stdout=out) for out in
                      (b"", b"private", b"\xff", b"true\ntrue", b" " * 65537, b"[" * 8192))
        for error in errors:
            self.dialog.side_effect = [error, valid, error, valid, yes]
            self.assertEqual(run_pipe(PICK + (PICK + CONFIRM) * 2, self.picker),
                             [{"failed": True}, {"path": MAIN}, {"failed": True},
                              {"path": MAIN}, {"confirmed": True}])
            self.assertFalse(self.picker.confirm())

    def test_invalid_or_misleading_path_never_prompts(self):
        for value in (False, "x", "/", "/example/.", "/a//b", "/example/../b", "/x/",
                      "/a/.Git/b", "/a/b:c", "/a\nb", "/a\tb", "/a\u202eb", "/a\u2067b",
                      "/a\u0000b", "/a\ud800", "/" + "x" * 1023):
            self.answers(value)
            self.assertEqual(run_pipe(PICK, self.picker), [{"failed": True}])
            self.assertFalse(self.picker.confirm())

    def test_choice_cannot_cross_replay_or_another_picker(self):
        self.answers(MAIN, True)
        with self.assertRaises(ValueError):
            run_pipe(PICK + CONFIRM + CONFIRM, self.picker)
        self.answers(None)
        with self.assertRaises(ValueError):
            run_pipe(PICK + CONFIRM, self.picker)
        self.answers(MAIN)
        with patch.object(organizer, "choose", return_value=None), self.assertRaises(ValueError):
            run_pipe(PICK + b"SG_PICK folder\n" + CONFIRM, self.picker)
        self.answers(MAIN, "/example/next", True)
        run_pipe(PICK + PICK + CONFIRM, self.picker)
        self.assertEqual(json.loads(self.dialog.call_args.kwargs["input"]), "/example/next")

    def test_only_fixed_messages_and_explicit_roles(self):
        for line in (PICK, CONFIRM, b'SG_PICK primary /\n', b'SG_CONFIRM primary true\n',
                     b'{"path":"/x"}\n', b"SG_PICK primary\x00\n"):
            with self.assertRaises(ValueError):
                run_pipe(line)
        with self.assertRaises(ValueError):
            run_pipe(PICK, self.picker, demo=True)
        with patch.object(sys, "platform", "win32"), self.assertRaises(ValueError):
            run_pipe(PICK, self.picker)
        self.assertFalse(self.dialog.called)

    def test_hidden_check_has_separate_positive_and_negative_steps(self):
        fixture = SimpleNamespace(check=Mock(), tree=PROFILE.parent / "repos/Atlas")
        valid = [{"path": str(fixture.tree)}, {"confirmed": True}]
        picker = native.CheckPicker(fixture, False)
        results = run_pipe(PICK + (PICK + CONFIRM) * 2, picker, check=True)
        self.assertEqual(results, [{"path": None}, valid[0], {"confirmed": False}, *valid])
        self.assertEqual(picker.steps, [])
        picker = native.CheckPicker(fixture, True)
        self.assertEqual(run_pipe(PICK + CONFIRM, picker, check=True), valid)
        self.assertEqual(fixture.check.call_count, 7)
        for line in (PICK, b"SG_PICK folder\n", b"SG_PICK root\n"):
            with self.assertRaises(ValueError):
                run_pipe(line, picker, check=True)
        self.assertFalse(self.dialog.called)

    def test_hidden_flags_cannot_target_an_existing_profile(self):
        for args in (["practice", "--check-primary"], ["organizer", "--large"],
                     ["organizer", "--check-primary", "--check-changes"],
                     ["organizer", "--check-primary", "--copied", "other"],
                     ["organizer", "--check-primary", "--copy-appkit", "other"],
                     ["organizer", "--check-primary", "--setup-only"],
                     ["organizer", "--check-primary", "--fresh"]):
            with patch.object(sys, "argv", ["organizer.py", *args]), redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    organizer.main()
                self.assertEqual(error.exception.code, 2)
        self.assertFalse(self.dialog.called)


if __name__ == "__main__":
    unittest.main()
