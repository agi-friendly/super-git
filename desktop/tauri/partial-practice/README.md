# Partial Family Practice

A separate macOS app shows how to read one healthy checkout when other
worktree records cannot be verified. Each launch generates a disposable
family. The native sheet offers only the two folders created for that launch.
There is no entry point for an existing checkout, path or profile.
Ordinary Organizer, Main Only and Windows keep their current capabilities.

## Use the example

1. Click **Choose example folder…**. In the macOS sheet choose
   **main-parent/main** or **selected/linked**. No folder starts selected.
   Check the branch and full HEAD from setup, then confirm the read in
   the same sheet. Cancel is the default.
2. The reader rechecks the selected folder, Main’s shared Git metadata
   and refs before opening the history. **Next** continues the same HEAD
   in pages of up to 100 commits. Switching or cancelling retires the old
   choice and clears its rows. The original five-minute limit starts
   when the choice is issued and covers the review and all pages.
3. **Unverified** lists admin labels only. A lock may preserve an
   intentionally offline checkout. No warning can open a folder, create
   a tab or become a favorite or Work Target. A returning folder must
   never inherit a grant. If the original identity or markers changed,
   even a new choice can fail. Start a fresh disposable session.

## Native boundary

Main Only uses NSOpenPanel to browse real folders. The example reuses its
owner and sheet lifecycle pattern. It uses a constrained AppKit accessory
with two fixed directory URLs instead of a system browser, which could let
someone navigate outside the fixture. There is no path entry, alias
resolution, Finder command or parent directory enumeration in this sheet.

The webview can request a chooser with a generation only. Native code
compares the chosen URL's literal UTF-8 bytes with the sealed candidate
before making a read decision. It never opens the returned string. The
reader resolves the choice against its original fixture, checks the
checkout and shared identities and rejects a stale selection or cursor.
The other checkout's folder is not inspected during a Main read. The
setup and the independent filesystem oracle have a separate lifetime.

## Build and check

Use the macOS toolchain and locked offline caches described in the
[desktop guide](../README.md). Set `SUPER_GIT_DOGFOOD_ROOT` explicitly
to a new, private, local directory outside any checkout. Use a canonical
ASCII location and a fresh private TMPDIR for the offscreen component
test. The isolated build also accepts the existing checkout-local test
root preference. From `desktop/tauri` run

```sh
(cd web && npm ci --offline --ignore-scripts)
./partial-practice/package-macos.sh
node partial-practice/web/tests.cjs
./PartialFamilyPractice.command --check
python3 -IB partial-practice/tests/verify.py
/usr/bin/xcrun --sdk macosx clang -fobjc-arc -fblocks -Wall -Wextra -Werror \
  -framework AppKit partial-practice/tests/verify_folder_sheet.m -o "$TMPDIR/check-folder-sheet"
"$TMPDIR/check-folder-sheet"
```

The app uses its own Cargo workspace, lockfile, bundle identifier, assets
and local IPC allowlist. The launcher creates a new private home and scratch
folder. The native builder alone creates the Git data before any webview
opens. It runs fixed local Git commands with inherited settings cleared,
no protocols, hooks or prompts, and pins both expected tips. The launcher
frame prevents accidental direct invocation. It provides no checkout
authority. There is no import, write, remote or arbitrary path action.
Never point the test root at an existing workspace.

The hidden check uses the same AppKit folder controls with the actual
generated URLs. It requires a hidden window and prohibited activation.
A fixed test sequence supplies the simulated decisions. No visible sheet
is presented and no approval button is pressed. The test cancels once,
reviews both examples, checks the merge at row 101 and compares all
208 and 212 SHA/parent records to
independent Git walks on a private object copy. Only that external test
harness inventories every generated endpoint to compare fingerprints.
The refusal check covers lock markers, moving a folder away and back,
and a byte-identical replacement of its gitfile in separate examples.
The offscreen component test checks the two URLs, empty initial selection,
choice updates and Cancel keys against in-memory counters. No test
certifies a live sheet, user timing, focus or physical keyboard input.
The hidden launcher bounds the full run to 120 seconds. In manual mode
startup and individual worker intervals have a 45-second watchdog.
A forced exit can leave private scratch data.

After separate approval for manual testing, launch
`./PartialFamilyPractice.command` without arguments. Check Return, Escape
and Cancel first, then explicitly review each example. Cancel an in-flight
page read, choose the other example and check that old rows stay gone.

## Limits

The reader validates the exact selected member, main, common admin records
and private object copy again for each page. It has no directory discovery,
implicit fallback or saved approval. A switch or cancellation suppresses
late publication. It does not immediately kill an in-flight Git command.
See the [bounded reader](../PARTIAL-FAMILY-MODEL.md) for storage limits,
supported metadata and remaining work. Real folders, general linked reads,
physical sheet behavior, concurrent same-user file replacement and a
Windows adapter require separate validation before product activation.
