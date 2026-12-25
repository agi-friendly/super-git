# Desktop review and local commit

The macOS app can create a real local Git commit. Try it first with the
disposable repositories. Use a single message editor while reading other
histories, then check the exact staged patch before confirming. No system-wide
keyboard input or screen recording is needed for the automated tests.

## Try the demo

Use a macOS development machine with Swift and the macOS SDK, Cargo, Rust,
Python 3.9 or later and a Git build that supports `git --no-lazy-fetch --version`.
The build targets macOS 13 or later. From the checkout root, run

```sh
desktop/demo.command
```

This builds the app if missing, creates synthetic histories once under
`target/commit-demo/repos` and runs the app with its own session in
`target/commit-demo/state`. The generator creates commits and staged and
unstaged changes **only in the new fixture**. The demo launcher restricts the
commit sheet to its examples. The standalone bundle can change trusted
repositories after explicit confirmation.

Use `desktop/demo.command --fresh` for another disposable set without
resetting previous work. The regular command reopens the original set.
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

## Review and commit

1. In **Repo Space**, choose up to four shortcuts. **Add Folders** accepts
   multiple selected folders and discovers their linked worktrees. Apply the
   tab list without changing the pinned checkout, draft or log. The choices
   persist in this local session.
2. Pin **Atlas Review**. Enter a message and click **Select Staged**. This
   replaces only the draft choices with the staged paths. Opening **comet**
   and checking **Include target log** keeps the editor on **Atlas Review**.
3. Open **Review Changes**. Verify the worktree, branch, full parent,
   author, committer, message and all staged paths. **Staged** shows the
   proposed content. **Unstaged** shows subsequent edits excluded from the
   commit. For `draft.txt`, only the first line is staged. Untracked files
   are listed by name.
4. Cancelling preserves the draft. To commit, acknowledge the reviewed
   versions and click **Commit Locally**. The app checks the plan again,
   advances the one pinned branch, clears that draft and shows the new ID.
   Use **Show Log** to inspect the new tip. No push or automatic undo occurs.

The first version requires the full existing index and a matching selection.
Stage files independently before review. For an expired review, close the
sheet, reload (⌘R), inspect the changes and review again. If the outcome
is uncertain, stop and follow the [recovery guidance](safety-model.md#desktop-local-commit).

Commit is unavailable for unborn or detached checkouts, conflicts, active
Git operations, branches checked out in multiple trees, unsupported hooks or
signing, sparse or split indexes, changes to submodules and binary staged
patches. The review requires UTF-8 and limits each patch to 1 MiB (including
staged metadata). The message limit is 64 KiB.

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
app="target/Super Git Commit.app/Contents/MacOS/SuperGit"
"$app" "/path/to/worktree"
"$app" --tabs "/path/to/first" "/path/to/second"
"$app"
```

The optional `--tabs` list supplies up to four folder shortcuts. With a fresh
session the first folder opens. Subsequent launches keep the saved selection.
The normal session lives in `~/Library/Application Support/Super Git Commit/session.json`.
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
python3 -B desktop/tests/verify_commit.py target/commit-check
python3 -B desktop/tests/verify_commit_ui.py target/commit-ui-check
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

The commit verifier drives the bundled helper on fresh repositories, including
concurrent confirmations and a simulated failure to save a receipt after the
ref moves. The commit UI verifier drives the native controls in a hidden test
window, modifies one working file deliberately while a preview is open and
checks that confirmation expires. It then reviews and commits the staged
versions, verifies the resulting tree, parent and message, and checks every
other checkout. A branch ref is visible across its family. Only that one
ref is expected to change during the successful commit. See `screens/` and
`receipt.json` in the UI verification directory.

## Interpreting timings

First open and restore start immediately before spawning a fresh process.
Switches start before the menu action or folder request. Each timed sample
includes reading Git, rendering a bitmap and handling Down and Up with
selection checks and session saves. Compilation, fixture creation and PNG
encoding are excluded. The empty session and restored session both use the
machine's existing OS cache. This measures a usable offscreen table. It does
not measure Finder startup, display latency or a cold disk.

### Sample from the local commit prototype

One arm64 run on macOS 27.3 with Git 2.98.0, Rust 1.100.1 and Swift 6.4.4
used the release reader and an optimized Swift probe.

| Action | Samples | Median | Range |
| --- | ---: | ---: | ---: |
| New session to first usable log | 3 | 326.2 ms | 319.6–331.6 ms |
| Switch between logs | 12 | 173.6 ms | 158.0–212.5 ms |
| Relaunch into row 101 of the review checkout | 3 | 407.6 ms | 400.4–452.6 ms |

All three runs returned to the same full commit ID on the review worktree.
The five history-only before/after snapshots matched. Empty, missing folder, mismatched
family, missing selection and unavailable target checks passed. These small
samples do not establish large-history performance. Windows, VoiceOver and
foreground interactions with the system folder picker remain unverified.
