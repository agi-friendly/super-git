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
import primary_check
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
        review = PICK + (PICK + CONFIRM) * 2
        replies = [{"path": None}, valid[0], {"confirmed": False}, *valid]
        self.assertEqual(run_pipe(review, picker, check=True), replies)
        self.assertEqual(fixture.check.call_count, 5)
        self.assertEqual(run_pipe(review, picker, check=True), replies)
        self.assertEqual(fixture.check.call_count, 10)
        self.assertEqual(picker.steps, [])
        picker = native.CheckPicker(fixture, True)
        self.assertEqual(run_pipe(PICK + CONFIRM, picker, check=True), valid)
        self.assertEqual(fixture.check.call_count, 12)
        for line in (PICK, b"SG_PICK folder\n", b"SG_PICK root\n"):
            with self.assertRaises(ValueError):
                run_pipe(line, picker, check=True)
        self.assertFalse(self.dialog.called)

    def test_temporary_choice_cannot_authorize_registration_or_save_a_profile(self):
        fixture = SimpleNamespace(check=Mock(), tree=PROFILE.parent / "repos/Atlas")
        picker = native.CheckPicker(fixture, False)
        run_pipe(PICK + (PICK + CONFIRM) * 2, picker, check=True)
        with self.assertRaises(ValueError):
            picker.confirm()
        fixture.check.side_effect = ValueError("Unexpected save before registration.")
        with self.assertRaisesRegex(ValueError, "Unexpected save"):
            run_pipe(PICK, picker, check=True)
        self.assertEqual(len(picker.steps), 5)
        self.assertFalse(self.dialog.called)

    def test_valid_registered_history_cannot_mask_a_wrong_temporary_page(self):
        rows = [f"{i:040x}" for i in range(1, 202)]
        fixture = SimpleNamespace(rows=rows, check_source=Mock(), before="unchanged", saved=None,
                                  slots=primary_check.Fixture.slots,
                                  saved_record=Mock(return_value=("receipt", 1, 2)))
        history = dict(head=rows[0], total=len(rows), warnings=4, locked=1, mode="indexed")
        pages = [dict(offset=i, shas=rows[i:i + 100]) for i in (0, 100, 0, 200, 0)]
        registered = dict(history, ok=True, saved=False, pages=pages)
        temporary = dict(history, pages=pages[:3], cancelled=2)
        wrong = [pages[0], dict(offset=100, shas=rows[:100]), pages[2]]
        for invalid in (None, dict(temporary, pages=wrong), dict(temporary, cancelled=1)):
            with self.assertRaisesRegex(ValueError, "disagrees with Git"):
                primary_check.Fixture.verify(fixture, dict(registered, temporary=invalid), False)
        fixture.saved_record.assert_not_called()
        first = primary_check.Fixture.verify(fixture, dict(registered, temporary=temporary), False)
        self.assertEqual(first["temporary"], dict(offsets=[0, 100, 0], matches=300, cancelled=2))
        with self.assertRaisesRegex(ValueError, "disagrees with Git"):
            primary_check.Fixture.verify(fixture, dict(registered, saved=True, temporary=temporary), True)
        restart = primary_check.Fixture.verify(fixture, dict(registered, saved=True, temporary=None), True)
        self.assertIsNone(restart["temporary"])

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
