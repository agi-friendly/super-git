# Desktop drafts and history

The prototype displays local Git history on macOS. Use the included disposable
repositories to try drafting while reading other logs. No system-wide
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

1. On **atlas**, use **Load More** (⌘L) and select row 101. The graph
   continues across the first page. Inspect the two parents of the merge
   at the top of the log.
2. In **Work Target**, check `draft.txt` and `guide.md`. The first has a
   staged version and further edits. Use Space on a file row to toggle a
   draft choice. Type a message in **Commit draft** (⌘D).
3. Click the **comet** tab. The left panel still belongs to **atlas**.
   Check **Include target log** to see both histories. Search (⌘F) for
   `city guide`, an author, a hash or a source. Clear the field to return.
4. Click **Show Log** (⌘T). Check the selected commit, draft and file
   choices. Quit with ⌘Q and run the same command again.
5. Choose **Atlas Review**, then **Set as Work Target** to start a separate
   draft in a linked checkout. Pin **atlas** again to recover its draft.
   **Switch Log** and the **History** menu (⌘1 through ⌘9) also reach
   recently viewed trees. Use ⌘O for another folder, including `empty`.
   Use ⌘R to refresh status and history after external changes.

The checkboxes never update the Git index. Conflicts and multiple status
records for one path are visible but unavailable for new selections.
Removed or changed choices remain marked for review until unchecked.
The app warns about a changed branch or HEAD. It cannot detect every content
change that leaves the same path and status codes.

The combined view covers the current and target checkouts. It orders loaded
rows by committer time and collapses shared commits only within the same
repository family. Search matches case-insensitive text and can scan up to
ten additional 100-row pages per log at a time, stopping after a page with
at least 100 total matches. Use **Load More** to continue. Search and combined
views are temporary. On restart the app restores the last single log, its
selected SHA and the pinned editor. Filters and temporary row choices expire.

## Open a trusted local folder

The app also starts independently. Build it once and pass a folder, or launch
the bundle and use ⌘O. Run without a path to resume.

```sh
desktop/build.sh
app="target/Super Git Drafts.app/Contents/MacOS/SuperGit"
"$app" "/path/to/worktree"
"$app" --tabs "/path/to/first" "/path/to/second"
"$app"
```

The optional `--tabs` list supplies up to four folder shortcuts. With a fresh
session the first folder opens. Subsequent launches keep the saved selection.
The normal session lives in `~/Library/Application Support/Super Git Drafts/session.json`.
Set `SUPER_GIT_DESKTOP_HOME` to an absolute directory outside the repositories
to isolate it. The file contains local paths, worktree identities, branch labels
and plain-text drafts. Keep it private. Desktop history does not use the CLI
registry. A nonblocking file lock prevents a second instance from overwriting
the same session. Use separate directories to run independent instances.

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
python3 -B desktop/tests/verify_drafts.py target/draft-check
cmp target/desktop-check/before.json target/desktop-check/after.json
cmp target/draft-check/before.json target/draft-check/after.json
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

The draft verifier drives the text editor, changed-file controls, tab strip,
combined scope and search field. It checks mixed staged and unstaged changes,
both drafts, session lock contention, independent undo history and restoration
after quitting with another log visible. Four more isolated repositories
exercise duplicate paths, conflicts, unavailable status and equal commit IDs
across repositories. The verifier writes window captures and row data under
`screens/` in the second output directory.

For the history run, see `run-3/*.png` for window captures, adjacent JSON
for row evidence and `timings.json` for samples. These are local build outputs. Do not publish
session files or captures from real repositories.

## Interpreting timings

First open and restore start immediately before spawning a fresh process.
Switches start before the menu action or folder request. Each timed sample
includes reading Git, rendering a bitmap and handling Down and Up with
selection checks and session saves. Compilation, fixture creation and PNG
encoding are excluded. The empty session and restored session both use the
machine's existing OS cache. This measures a usable offscreen table. It does
not measure Finder startup, display latency or a cold disk.

### Sample with the draft panel enabled

One arm64 run on macOS 27.3 with Git 2.98.0, Rust 1.100.1 and Swift 6.4.4
used the release reader and an optimized Swift probe.

| Action | Samples | Median | Range |
| --- | ---: | ---: | ---: |
| New session to first usable log | 3 | 331.9 ms | 319.0–683.7 ms |
| Switch between logs | 12 | 173.0 ms | 159.1–182.5 ms |
| Relaunch into row 101 of the review checkout | 3 | 397.2 ms | 392.8–407.0 ms |

All three runs returned to the same full commit ID on the review worktree.
The five before/after snapshots matched. Empty, missing folder, mismatched
family, missing selection and unavailable target checks passed. These small
samples do not establish large-history performance. Windows, VoiceOver and
foreground interactions with the system folder picker remain unverified.
