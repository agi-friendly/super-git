# Desktop history demo

The prototype displays local Git history on macOS. Use the included disposable
repositories to try switching logs and resuming a commit. No system-wide
keyboard input or screen recording is needed for the automated tests.

## Try the demo

Use a macOS development machine with Swift and the macOS SDK, Cargo, Rust,
Python 3.9 or later and a Git build that supports `git --no-lazy-fetch --version`.
The build targets macOS 13 or later. From the checkout root, run

```sh
desktop/demo.command
```

This builds the app if missing, creates synthetic histories once under
`target/desktop-demo/repos` and runs the app with its own session in
`target/desktop-demo/state`. The generator creates commits and staged and
unstaged changes **only in the new fixture**. The app reads those repositories.
Rebuild after source changes with `desktop/build.sh`.

1. Start on `atlas` / `main`. Inspect the merge's two outgoing edges and the
   two full parent IDs, in Git order, below the table.
2. Choose **Switch Log** → **Atlas Review**. Choose **Load More** (⌘L).
   Move from row 100 to 101 with ↓. The graph continues between pages.
3. Try **Atlas Notes** and use **Open Folder** (⌘O) to choose the sibling
   `comet` repository. The work target stays on `atlas` / `main`. Only
   **Set Target to Viewed Worktree** moves the pin. The pin grants no write
   permission.
4. Return to **Atlas Review** using **Switch Log** or the **History** menu
   (⌘1 through ⌘9). Check the selected SHA, quit with ⌘Q and rerun the same
   command. The same review checkout and full SHA should return.
5. Open the `empty` sibling to see an unborn branch. Use ⌘R to reload a log
   after a branch update. Hover over either location for its path and family ID.

## Open a trusted local folder

The app also starts independently. Build it once and pass a folder, or launch
the bundle and use ⌘O. Run without a path to resume.

```sh
desktop/build.sh
app="target/Super Git.app/Contents/MacOS/SuperGit"
"$app" "/path/to/worktree"
"$app"
```

The normal session lives in `~/Library/Application Support/Super Git/session.json`.
Set `SUPER_GIT_DESKTOP_HOME` to an absolute directory outside the repositories
to isolate it. The file contains local paths, worktree identities, branch labels
and selections. Keep it private. Desktop history does not use the CLI registry.
Use one instance per session. The last save wins across concurrent instances.

Opening a missing or mismatched saved checkout reports an error. Reconnect
the checkout or explicitly open a folder. An unavailable SHA leaves the table
unselected until the user chooses a commit. The log covers the current HEAD's
ancestry, so a commit may still exist on another branch. The viewer expects
UTF-8 paths. Bare repositories need a working checkout.

## Verify

Run the Rust checks in [the contributor guide](../AGENTS.md), then use a new
output directory for each verification run.

```sh
desktop/build.sh --tests
python3 -B desktop/tests/verify.py target/desktop-check
cmp target/desktop-check/before.json target/desktop-check/after.json
desktop/demo.command --check
```

The Swift probe adds a test driver to the same window and entrypoint. It
renders the window content offscreen and delivers arrow-key events directly
to the table. The Python runner also launches the regular app binary in
`--check` mode, which loads the window without activation, prints its selection
and exits. Both modes save the session. They need a macOS graphical session.

The fixture has 119 commits on `atlas`, 120 on each linked worktree, four on
`comet` and none on `empty`. The merge's first parent appears at row 110.
The verifier compares the table, parent edges and lane transitions to an
independent Git walk. It checks saved worktree identity, reselecting a menu
item, returning through a subfolder, a new process, and deliberately stale
copies of the session. It compares HEAD, refs, raw index checksum, staged
entries and working files on all five checkouts before and after the run.

See `run-3/*.png` for window captures, adjacent JSON for row evidence and
`timings.json` for samples. These are local build outputs. Do not publish
session files or captures from real repositories.

## Interpreting timings

First open and restore start immediately before spawning a fresh process.
Switches start before the menu action or folder request. Each timed sample
includes reading Git, rendering a bitmap and handling Down and Up with
selection checks and session saves. Compilation, fixture creation and PNG
encoding are excluded. The empty session and restored session both use the
machine's existing OS cache. This measures a usable offscreen table. It does
not measure Finder startup, display latency or a cold disk.

### Sample from the prototype

One arm64 run on macOS 27.3 with Git 2.98.0, Rust 1.100.1 and Swift 6.4.4
used the release reader and an optimized Swift probe.

| Action | Samples | Median | Range |
| --- | ---: | ---: | ---: |
| New session to first usable log | 3 | 250.5 ms | 241.0–591.1 ms |
| Switch between logs | 12 | 124.6 ms | 112.0–132.6 ms |
| Relaunch into row 101 of the review checkout | 3 | 346.3 ms | 333.7–372.5 ms |

All three runs returned to the same full commit ID on the review worktree.
The five before/after snapshots matched. Empty, missing folder, mismatched
family, missing selection and unavailable target checks passed. These small
samples do not establish large-history performance. Windows, VoiceOver and
foreground interactions with the system folder picker remain unverified.
