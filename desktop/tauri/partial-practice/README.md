# Partial Family Practice

A separate macOS app shows how to read one healthy checkout when other
worktree records cannot be verified. Each launch generates a disposable
family. No folder picker, existing checkout or profile can be supplied.
Ordinary Organizer, Main Only and Windows keep their current capabilities.

## Use the example

1. Select **Main · main** or **Linked · topic**. The native sheet identifies
   the checkout, its full HEAD and the shared metadata and objects required
   for the read. Cancel is the default. The other button explicitly opens
   just this history. The sheet expires after five minutes.
2. Read up to 100 commits at a time. **Next** continues the same approved
   HEAD. **Clear** retires the selection. Switching examples starts a new
   review. The read also expires five minutes after review starts.
3. **Unverified** lists local admin labels only. A lock may preserve an
   intentionally disconnected worktree. No row offers selection, tracking,
   registration, cleanup, tabs, favorites or a Work Target. A returned
   folder does not gain access. The practice app offers only the original
   two examples. If either identity changes, begin a fresh session.

## Build and check

Use the macOS toolchain and locked offline caches described in the
[desktop guide](../README.md). Set `SUPER_GIT_DOGFOOD_ROOT` explicitly
to a new, private, local directory outside any checkout. Use a canonical
ASCII location. The isolated build also accepts the existing checkout-local
test root preference. From `desktop/tauri` run

```sh
(cd web && npm ci --offline --ignore-scripts)
./partial-practice/package-macos.sh
node partial-practice/web/tests.cjs
./PartialFamilyPractice.command --check
python3 -IB partial-practice/tests/verify.py
```

The app uses its own Cargo workspace, lockfile, bundle identifier, assets
and local IPC allowlist. The launcher creates a new private home and scratch
folder. The native builder alone creates the Git data before any webview
opens. It runs fixed local Git commands with inherited settings cleared,
no protocols, hooks or prompts, and pins both expected tips. The launcher
frame prevents accidental direct invocation. It provides no checkout
authority. There is no import, write, remote or arbitrary path action.
Never point the test root at an existing workspace.

The hidden check exercises the same controls and page reader with a fixed
native decision sequence. It cancels once, reviews both examples, checks
the merge at row 101 and compares all 208 and 212 SHA/parent records to
independent Git walks on a private object copy. Only that external test
harness inventories every generated endpoint to compare fingerprints.
The refusal check also inserts temporary lock markers into fresh disposable
fixtures before opening the hidden UI. Neither test exercises a live native
sheet or real keyboard input. The hidden launcher bounds the full run to
120 seconds. In manual mode startup and individual worker intervals have
a 45-second watchdog. A forced exit can leave private scratch data.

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
