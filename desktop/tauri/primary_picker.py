"""Native main-only selection and a separate single-use read decision on macOS."""

import json
import subprocess
import sys
import unicodedata


# No webview data or selected path is ever interpolated into a script or
# command line. Return ASCII to preserve the exact UTF-16 units over stdout.
PICKER = r"""
ObjC.import("AppKit");

function chooseMain() {
    var app = $.NSApplication.sharedApplication;
    var panel = $.NSOpenPanel.openPanel;
    panel.title = "Super Git — Read Main Only";
    panel.message = "Select the main checkout itself. You will confirm the read scope next.";
    panel.prompt = "Review";
    panel.canChooseFiles = false;
    panel.canChooseDirectories = true;
    panel.canCreateDirectories = false;
    panel.allowsMultipleSelection = false;
    panel.resolvesAliases = false;
    app.activateIgnoringOtherApps(false);
    var choice = panel.runModal;
    if (choice === 0) return null; // NSModalResponseCancel
    if (choice !== 1) throw Error("Unexpected panel result");
    var url = panel.URL;
    if (!url.isFileURL) throw Error("Expected a local folder");
    var path = ObjC.unwrap(url.path);
    if (typeof path !== "string") throw Error("Missing selection");
    return path;
}

JSON.stringify(chooseMain()).replace(/[^\x20-\x7e]/g, function (c) {
    return "\\u" + ("0000" + c.charCodeAt(0).toString(16)).slice(-4);
});
"""


# The host holds the chosen directory open during this second modal. Only
# the path remembered by this broker can be shown. The first button is
# AppKit's default and an explicit second-button response is required.
CONFIRM = r"""
ObjC.import("AppKit");
var input = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
var path = JSON.parse(ObjC.unwrap($.NSString.alloc.initWithDataEncoding(input, $.NSUTF8StringEncoding)));
var app = $.NSApplication.sharedApplication;
var alert = $.NSAlert.alloc.init;
alert.messageText = "Read main checkout history only?";
alert.informativeText = path + "\n\n" +
    "Super Git will verify the shared Git metadata and objects to read the current HEAD. " +
    "Linked records stay unverified. Their checkout folders will not be opened.\n\n" +
    "No Git writes or network access. Registration can later save one local record for this main.";
alert.addButtonWithTitle("Cancel");
alert.addButtonWithTitle("Read Main Only");
app.activateIgnoringOtherApps(false);
// A missing bridge value is an error, not a user decision.
var choice = alert.runModal;
if (choice !== 1000 && choice !== 1001) throw Error("Unexpected alert result");
JSON.stringify(choice === 1001);
"""


class DialogFailure(Exception):
    """The picker did not provide a valid decision. Never include raw output."""


def dialog(script, home, env, data=b""):
    try:
        result = subprocess.run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script],
                                env=env, cwd=home, input=data,
                                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        if result.returncode or len(result.stdout) > 65536:
            raise DialogFailure
        return json.loads(result.stdout.decode("ascii"))
    except (OSError, subprocess.SubprocessError, ValueError, RecursionError):
        raise DialogFailure from None


def valid_path(path):
    # Never stat, resolve, trim or normalize here. Reject ambiguous prompt
    # text, including newlines and bidi overrides, before asking Rust to bind.
    return (isinstance(path, str) and path.startswith("/") and path.isprintable()
            and ":" not in path and len(path.encode("utf-8")) < 1024
            and all(part not in ("", ".", "..") and part.lower() != ".git"
                    for part in path.split("/")[1:]))


class Picker:
    def __init__(self, home, env):
        if sys.platform != "darwin":
            raise ValueError("Main-only selection requires macOS.")
        self.home = home
        self.env = env
        self.pending = None

    def pick(self):
        self.pending = None
        path = dialog(PICKER, self.home, self.env)
        if path is not None and not valid_path(path):
            raise DialogFailure
        self.pending = path
        return self.pending

    def confirm(self, spelling=None):
        path, self.pending = self.pending, None
        if path is None:
            return False
        if spelling is not None:
            # Compare only for display. The kernel supplies the actual bytes.
            # Never case-fold or use a normalized string to locate a checkout.
            if (not valid_path(spelling) or spelling == path
                    or unicodedata.normalize("NFD", spelling) != unicodedata.normalize("NFD", path)):
                raise DialogFailure
            path = spelling
        data = json.dumps(path, ensure_ascii=True).encode("ascii")
        decision = dialog(CONFIRM, self.home, self.env, data)
        if not isinstance(decision, bool):
            raise DialogFailure
        return decision


class CheckPicker:
    """Only the hidden disposable profile uses scripted decisions."""

    def __init__(self, fixture, restart):
        self.fixture = fixture
        approved = [("pick", fixture.tree), ("confirm", True)]
        # Read Once and registration each require a fresh pick and consent.
        # The first pick after Read Once also checks for an unexpected save.
        review = [("pick", None), ("pick", fixture.tree), ("confirm", False)] + approved
        self.steps = approved if restart else review + review

    def answer(self, action):
        if not self.steps or self.steps[0][0] != action:
            raise ValueError("Unexpected main-only check step.")
        self.fixture.check()
        return self.steps.pop(0)[1]

    def pick(self):
        path = self.answer("pick")
        return None if path is None else unicodedata.normalize("NFD", str(path))

    def confirm(self, spelling=None):
        actual = str(self.fixture.tree)
        if spelling != (actual if actual != unicodedata.normalize("NFD", actual) else None):
            raise ValueError("Wrong check path spelling.")
        return self.answer("confirm")
