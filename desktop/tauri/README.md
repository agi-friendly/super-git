# Super Git Log

A read-only Tauri application for macOS and Windows. Practice uses real
local Git repositories. The [AppKit trial](../../docs/desktop.md) remains
available with its own profiles, Manager, Files, pinned drafts and commits.
The standard build has no Git write or network controls. On macOS
[Review Fetch](FETCH.md) can check Open Tabs offline. A separate
Fetch Practice app can transfer only its generated examples.
[Branch & Worktree Practice](branch-practice/README.md) is a separate
macOS inspector for a generated local family. It compares tip subjects,
dates, worktree status and reachability without opening an existing folder.

[Partial Family Practice](partial-practice/README.md) is a separate macOS
app for two generated checkouts. Choose one HEAD to review. Other linked
records are warnings only, including a locked offline example.

[Branch Manager Practice](MANAGER-BRANCHES.md) brings the table into the
existing Manager for a separate set of generated macOS examples. Pick a
local comparison base without moving a tab, checkout or Work Target.

[Primary Refs](PRIMARY-LOGS.md) demonstrates isolated macOS registration
and HEAD history with mixed loose and packed refs. Tags and tracking
tips are checked for integrity. Only the generated main is readable.
Linked destinations stay unverified. Ordinary family registration is unchanged.

[Changes Practice](changes-practice/README.md) is an isolated trial for
comparing one generated checkout's HEAD, index and working files.
The ordinary Windows capability remains unavailable.

[Work Changes Practice](WORK-CHANGES.md) places the same sealed reader
inside the normal Work and Manager interface for two generated checkouts.
This role has its own executable, profile and verification steps.

Build the standard package and each applicable trial separately. The
[hidden Manager timings](MANAGER-TIMING.md) require an explicit request on
the standard example check. Neither trial accepts that option. After all
three macOS builds (or the standard and Work Changes builds on Windows),
run `python3 -IB tests/verify_integration_roles.py` with a fresh external
test root to check cross-role denials and profile preservation. On Windows
use `py -3 -I -B`. This check does not replace the native launch tests.

[Stage Practice](WRITER-LAB.md#stage-practice-on-macos) uses the macOS
Writer Lab package with a dedicated generated profile pair. It permits
whole-file staging of two fixed Atlas modifications after native consent.
This exercise cannot commit or open a user-selected folder.

[Writer Lab](WRITER-LAB.md) is an optional macOS build with its own
disposable workspaces and a separate native confirmation step.
Its [Work History](WRITER-LAB.md#work-history) browser checks recorded
evidence without replaying an operation.
Build each app separately. Each lab requires its own launcher and
will reject imports, other workspaces and the other lab’s requests.

## Build

Start in `desktop/tauri` in a complete source checkout. Use current stable
Rust, Node.js 22 or newer with npm, Python 3.9+ and recent Git with
`--no-lazy-fetch` support. Only the TypeScript compiler is needed from npm.
There is no dev server. Load the locked caches once where permitted.
Later builds can use `npm ci --offline --ignore-scripts` and
`CARGO_NET_OFFLINE=true` with a populated Cargo cache for this host.

On macOS use the macOS SDK and system or Homebrew Git. The local package
uses an ad hoc signature. From this directory run

```sh
(cd web && npm ci --ignore-scripts --no-audit --no-fund && npm test)
./package-macos.sh
./Practice.command
```

The launcher runs `target/release/bundle/macos/Super Git Log.app` with a
specific grant. Opening the executable without a grant exits.

On Windows use a native MSVC toolchain, WebView2 runtime and Python launcher.
Keep the checkout and test root on short, fixed local NTFS paths. The
reader accepts Git for Windows in the standard Program Files Git cmd or bin
directory on the system drive C, with Windows under `C:\Windows`. Use a
Developer PowerShell and stop if any command fails.

```powershell
Push-Location web
npm.cmd ci --ignore-scripts --no-audit --no-fund
npm.cmd test
Pop-Location
cargo build --release --locked --target-dir target
.\Practice.cmd
```

The Windows launcher runs the release executable with embedded assets.
The configuration includes an NSIS bundle target. No installer is needed
for these checks. Installer behavior, signing and platform acceptance
require separate verification.

## Try the log

- Choose a tab. **Checkout** describes the actual local HEAD. Change
  **View** to a branch, tag, local remote-tracking ref or **All Commits**.
  Reload to refresh local labels. A local remote-tracking ref can be stale.
- Scroll through 100-row pages in both directions. Use arrow keys,
  Shift for a range and Command-click or Ctrl-click to toggle rows.
  Scrolling up after **Oldest** loads newer commits, even when the last
  page has only one row. If the same page is already loading, an arrow or
  Page Up/Down key moves once when it arrives. Repeats during that read
  coalesce. Changing selection, leaving the grid or cancelling the read
  drops the pending move.
  The details pane follows the active commit and shows its full SHA and
  ordered parents. Read the selection count beside the row range.
- **Oldest** and **Newest** jump within the current history. **Return**
  restores the saved snapshot, selection and scroll position. With the grid
  focused, use End/Home or Command/Ctrl with Down/Up. The position is
  temporary. Switching tabs opens HEAD again. **New Window** creates one
  independent log on the same launch grant.
- Command/Ctrl+F focuses Find. Text highlights matches in loaded rows.
  **Find Next** scans forward by at most 1,000 additional commits per
  request. It can resume. Try `한글 검색` from the top, then **Find Next**
  to reach row 238. Subject, author, committer, SHA and ref labels are
  searchable. Text matching normalizes to NFC and lower case. Original
  text, object IDs and ref names are retained.
- Cancel a pending read with **Cancel**. A changed boundary requires a
  reload. A changed checkout or configuration requires a new launch.
  The viewport retains up to 1,000 rows plus a jump bookmark. A selection
  evicted by scrolling is cleared with a notice. Graphs wider than eight lanes show a lane count in place of overlapping edges. The reader limits requests
  to 100 rows, offsets below 200,000, 4,096 refs, 256 graph lanes and a
  4 MiB serialized page. Core limits can reject smaller histories.

### Find Action

In a ready Work log, choose **Find Action…** beside the selection count
or press Command+Shift+A on macOS or Ctrl+Shift+A on Windows. The shortcut
leaves editors and other dialogs alone. Type part of a command name, a
shortcut or an alias in English or Korean. Use ↑/↓ to choose and Enter
or a click to run one result. Esc returns focus without running it.
Finishing an IME composition must not also activate a result.

- Select one commit and search for `파일 이력` or `blame`. Open **Files at
  Selected Commit**, choose a file, then use History or inspect a line.
  **HEAD Files** uses the viewed checkout's HEAD instead.
- Search for `변경 파일` for details and changed files, or `브랜치` to
  browse local branches, remote-tracking refs and tags.
- **Find in History** focuses the original search. **Find Next** uses
  that field's existing query. **Oldest**, **Newest** and **Return**
  keep their normal navigation and bookmark behavior.

Only available log controls appear. A multi-selection has no single-commit
details or selected-commit tree. The palette does not search repository
content, change the pinned target or offer write, network or trial actions.
A changed log context invalidates a pending choice.

## Commit bookmarks

In the primary window of the standard **Organizer** or **Manager Practice**,
select one loaded Work commit and click **Bookmark**. The initial period is
24 hours. Open **Bookmarks…** to see the default for new saves and each
record's checkout, scope, full commit ID and expiry.

To change one bookmark, load its commit in the original checkout and log
scope. Click **Change period…**, choose **24 hours**, **3 days**, **7 days**,
**30 days** or **Keep forever**, then **Apply**. The preview shows the
original save time and the resulting expiry in UTC. Each day is exactly
24 hours from the original save. For example, changing a two-day-old
bookmark to seven days leaves five days. A period that has already
elapsed is unavailable.

Check **Set as default for new bookmarks** before applying to use the same
period for future saves. You can keep the current period and change only
the default. Other bookmarks keep their own deadlines. Duplicate saves,
visits, reloads and restarts never extend them. **Remove** only removes
the local record. Expired records still count toward the limit of 128.

**Verify & Go** rechecks a loaded row before selecting it. Both navigation
and period changes require the original source and fresh page verification.
A different checkout with the same commit is a different source. Neither
action can fetch, change branches, open a sibling or scan other histories.

- A local branch viewed through HEAD can advance while the commit remains
  in the newly verified page on that branch. Detached HEAD, named refs
  and All Commits require the original snapshot.
- An expired or clock-blocked record cannot be renewed. **Keep forever**
  removes the deadline only. A detected UTC reversal also blocks these
  records. Offline checks cannot detect every clock change.
- Return, reading hints, pinned targets, drafts, links, checkpoints and
  F3 keep their existing behavior. Standalone and secondary logs, Combined
  and separate trial roles have no bookmark action.

The current build reads older profiles with or without 24-hour bookmarks.
The first explicit period or default change upgrades the bookmark section
to version 2. An older app may reject it even after the last removal.
For rollback, keep a separate closed copy from before the change.

## Pin to Draft

Use the primary window of the standard **Organizer** or **Manager Practice**.
Save a nonblank message in **Draft** for the pinned Work Target. You can
then switch to another tab or space, even one without the target.

1. Select one loaded commit in Work and click **Pin to Draft…**.
2. Check the source checkout, scope and full commit ID against the target
   folder, branch, HEAD and saved message excerpt. Close to cancel or
   click **Pin for 24 hours** to attach a local reference.
3. In the message editor, **Show pins** reads the active references for
   this saved draft. It leaves unsaved text and the selection alone. Edits
   or the first expiry hide the displayed snapshot. Read it again as needed.
4. **Draft Pins…** lists all local references. To use **Verify & Go**,
   return to the original target and load the exact source row in its
   original scope. **Remove** deletes just that reference.

Each reference lasts 24 hours from the first pin. Editing, reopening,
repeating a pin or changing the Bookmark default never moves the deadline.
This first version has a separate 64-reference limit including expired
and unavailable records. It has no period setting. A clock reversal can
block a pin just as it can a bookmark.

Saving new text in the same draft keeps the references. Discarding and
recreating the message, or explicitly restoring it on a changed branch or
HEAD, leaves the old pins unavailable. They remain removable. Pinning a
commit never inserts text, changes Work Target, adds a Linked Work entry
or grants access to another log. The standard build has no commit action.

**Compatibility.** Before a first pin keep a closed profile copy for
rollback. Pinning adds an identity to the saved draft. Older builds can
refuse the **entire profile**, even after the last pin is removed. Keep
the two profiles separate.

## Follow one commit

In the primary window of the standard **Workspace**, **Organizer** Work
log or standalone **Practice**, select one commit. The bottom **Changed
files** list follows that row. It waits briefly while you move through
the log and asks for paths and status only. The selected checkout may
differ from the pinned Work Target.

- **Tree** groups folders. **List** shows basenames and distinguishes
  duplicates. Double-click a path to open the matching Details section.
- **Table** requests the selected commit's patch on demand. Sort by
  **Lines added** or **Lines removed**. If you select another row while
  Table stays open, choose **Count patch lines** or Table again to count
  the new row. No patch is prefetched by the list.
- With the log focused, tap **Space** to pin the current commit in a
  separate floating viewer. Another tap or Escape closes it. Hold Space
  for 300 ms for a temporary preview and release to dismiss it. The
  context menu and **Open in separate viewer** also pin the snapshot.
  Continue through the same log to compare the live list with the pin.
  A new source or scope closes the old preview.
- **Patch lines** count verified text additions and removals in the
  displayed comparison. A merge uses parent 1. A root uses the empty
  tree. A move appears as deletion and addition. Unknown counts sort
  after numbers. An em dash covers binary data, submodules, symlinks,
  mode-only changes, unsupported names and unverified hunks. A real zero
  on one side is distinct from an unknown count.
- The path list requires a complete non-shallow comparison, up to 4,096
  UTF-8 paths and 1 MiB. Details has its own 1 MiB limit. An unavailable
  patch can leave the list without counts. Use **Retry file list** for
  a fresh path check after an error. The patch reader also caps numbered
  rendering at 8,000 rows and 16,384 characters per line.

Select two or more commits for the [union view](#compare-selected-commits).
Combined, Read Main Only and secondary windows do not grant these
inspections. No index or working version contributes to the list.

## Compare selected commits

In the standard primary Workspace, Organizer Work log or standalone
Practice, select 2–32 commits from one history. Use Shift for a range or
the platform's additive selection gesture for individual rows. **Changed
files** lists each path touched by any selected commit. If a later
selection undoes an edit, the path stays in the list. Tree, List and
Table share the selection. Only single-commit Table can show line counts.

Double-click a path or press Enter to compare it. **Back to files**
returns to the list. Choose **Selected Files…**, use **Open in separate
viewer** in the lower panel or the context menu, or press Space with
the log focused. A pinned snapshot stays on its original commits while
the lower list follows a new selection in this log. Hold Space for a
temporary preview. Changing checkout or scope dismisses the snapshot.

- **Accumulated Diff** requires the entire selection to form one
  consecutive chain with no merges. It compares the oldest selected
  commit's parent with the newest commit. A root starts at the empty
  tree. **No changes** means the endpoints match for a touched path.
- **By Commit** shows just the selected commits that touched this path.
  Gaps, forks and merges cannot pull an intervening commit into a range.
  A merge uses parent 1. Changes that may be moves are shown as separate
  additions and deletions. Reused paths and type changes use individual
  comparisons. The reader refuses ambiguous file and directory prefixes.
- A changed checkout or page, shallow history, unsupported path or
  exceeded limit can make a list or comparison unavailable. Back after a
  failed comparison requests a fresh list. A missing patch is never a
  verified empty difference. Unrepresentable Windows names, device names
  and short-name aliases cannot authorize a comparison.

Each list covers at most 16 verified pages, 4,096 distinct UTF-8 paths
and 8,192 touches. The path output per commit is bounded to 1 MiB and
the total raw path output to 4 MiB. The report is limited to 2 MiB.
A comparison has a shared 1 MiB patch budget across its edges. Rapid
changes coalesce for 180 ms before starting a list. Scrolling can cancel
a pending automatic request. No patch is requested just for scrolling.

## Selected Files in macOS Practice

The earlier opt-in build keeps its own primary Practice and Manager
Practice logs, exact-rename pairing, sample data and comparison rules.
Its separate command remains unavailable in the standard build and on
Windows. Use the standard comparison above for ordinary checkouts. Build just one trial at a time. Each
has a separate app identifier, release directory and launcher. With the
same locked dependencies as above, run

```sh
./package-macos.sh --selected-files-lab
./SelectedPractice.command
./SpaceManager.command
```

The launcher creates disposable local histories under the external test
root. It adds seven commits to Map 1k in its own temporary folder. The
ordinary Practice data and Organizer profile stay intact.
**SpaceManager.command** launches Manager Practice with that same opt-in
app and its own persistent example profile. The ordinary ManagerPractice
launcher still uses the default build. Neither launch enables a transfer
or Git write. Build the other trials independently as described in their
guides. Combining features is rejected. After packaging all four apps,
run `python3 -IB tests/verify_trial_roles.py` to check that the wrong
launcher is refused before any profile is opened.

### Follow the current selection

The bottom **Changed files** list refreshes when you select one to 32
rows in one log. Moving through rows briefly defers the read, so holding
an arrow key does not request a patch for every commit. The list never
edits your target or draft. Changing the selection replaces its comparison.

- Use **Tree**, **List** or **Table**. List shows basenames with a folder
  cue for duplicates and a full path on hover. Table shows paths and
  change types. Double-click a file or press Enter for its comparison.
  **Back to files** returns to the selected path.
- For a single commit, only **SpaceManager.command** can request line
  counts in this trial. Table reads counts on demand. Sort **Lines added**
  or **Lines removed** locally. Zero is a real count. A dash means no
  verified count. The standalone example shows paths and statuses without
  a count grant. Multiple selections never request or display line counts.
- A merge contributes changes against its first parent. Select **Count vs
  parent 1** to request those counts or open Details to compare a different
  parent. The live list shows both names of an exact move. Its line counts
  describe the same move on both rows. Do not sum them. Details Table
  combines that move in one row.

For an example with both comparisons and counts, use **SpaceManager.command**,
add **north/Garden**, open the main worktree and choose **viewer-tour** in View.
Choose the first two commits and double-click `src/guide.txt`. The reverted path
remains listed with **No changes**. Open the separate viewer, select just
the third commit in the log and choose **Table** below. The bottom list
shows the third commit while the viewer keeps the original two. Fresh
selection profiles include this branch. Use `./SpaceManager.command --fresh`
to leave an older practice profile intact.

In **SelectedPractice.command**, try the first two Map rows and double-click
`trails/coast.txt` for the same revert case. Rows 2 and 3 show an accumulated
patch. Rows 3 and 5 skip an unrelated edit and show **By Commit**.

### Space preview in the selection trial

Use **Open in separate viewer** below the log or in the row context menu.
With the log focused, tap Space to pin the same comparison. Tap again or
press Escape to close it. Hold Space for 300 ms to preview without moving
focus. Release to dismiss. Holding on an existing pin leaves it intact.

This modeless viewer floats inside the current app window. Move it left or
right and resize its height at the lower edge. The log and bottom list
remain usable. A ready viewer keeps its original commit IDs while the
bottom list follows new selections. The existing **Selected Files…**
button also opens the floating viewer for multiple rows. Its file labels
give the number of selected commits touching a path. Changing logs or
leaving Work closes the viewer. A selection change cancels an unfinished
preview. Focus loss cancels an undecided or held gesture. Editors and IME
composition keep their own Space events.

The momentary view is inert. The floating single-commit view omits copying
and patch export. Use ordinary Details for those separate actions. The
hidden check uses DOM events inside the packaged webview. Verify physical
key repeat, input methods and accessibility separately.

A net diff requires every commit on one first-parent chain. It compares
the oldest selected commit's first parent with the newest selected commit.
A gap, a fork or a rename of that path uses individual comparisons.
Unavailable text does not imply an unchanged file. Single-row Files and
the pinned work target are independent.

The live list supports 1–32 distinct rows on up to 16 verified pages of
one complete local history. The log holds up to ten visible pages. Limits
include 4,096 paths, 8,192 change records, 128 path components, 1 MiB
of patch data, 2 MiB per report and a 45-second worker deadline. Smaller
reads can also exceed transport, history or verification limits. No
partial file list is returned.

```sh
TAURI_CONFIG="$(cat selected-config.json)" cargo test --locked --features selected-files-lab
TAURI_CONFIG="$(cat selected-config.json)" cargo clippy --locked --all-targets --features selected-files-lab -- -D warnings
python3 -I -B tests/verify_organizer.py --selected-files
python3 -I -B tests/verify_selected.py
python3 -I -B tests/verify_follow.py
./SelectedPractice.command --check
```

The worker check compares real Git data, rejects stale grants and checks
the original files and Git metadata. The hidden webview check exercises
the release controls with local DOM events. Physical keyboard and mouse
input need separate testing.

## Organizer

After building, run `ManagerPractice.command` on macOS or
`ManagerPractice.cmd` on Windows. Use `Organizer.command` or
`Organizer.cmd` for a separate empty catalog. These launchers use a new
profile under the external root in `organizer/v1`. Use `--fresh` to start
a separate session or `--setup-only` to print the chosen profile directory.
The original Practice and Workspace launchers keep their existing scope.

1. Choose Add Folder and review the proposed main and linked checkouts.
   Only checked rows are registered. Open a row to read its Git history.
   On macOS a separate folder search can find checkouts below a root.
   Review each batch and use Rescan for an approved root. A family extending
   outside that root needs a separate direct choice.
   On Windows use **Add Folder…** for your own checkouts. Only Manager
   Practice offers [marker search](#find-a-windows-checkout-for-direct-review).
   Star the main worktree to see its whole registered family in Favorites.
   If only linked worktrees are listed, register the main worktree to
   change that family's star.
2. Open more tabs, move them and save them as a named space. Create a
   second space with a shared member and a different order. Editing a space
   does not apply it to open tabs. Updating from open tabs is explicit.
3. Pin the Work Target in Open Tabs, then read another history. Closing
   the target tab preserves the pin. Reopen the same profile to restore
   the tabs, spaces, pin, scope and selected commit. The saved offset is
   a bounded hint. A missing ID stays unselected. Saved labels can be
   stale. Use Refresh to verify them. A changed setup may need an explicit
   individual review in its original scope.
4. Forget removes an unused registration from this profile. It does not
   delete a checkout. Remove references from tabs, favorites, target and
   spaces first. The profile has one writer. A locked, changed or corrupt
   profile is never silently regenerated.

Use Python 3.9 or newer, with Tk on Windows for the folder picker.
On macOS the launcher uses a fixed native picker script. Run
`python3 -I -B tests/manager_fixture.py` and
`python3 -I -B tests/verify_organizer.py` from this directory.
On Windows substitute `py -3 -I -B`. The checks use a separate synthetic
profile with two linked families and one standalone checkout. The hidden
run bypasses the OS picker and uses the same proposal and registration
controls. Test the real picker, IME, accessibility and native dragging
separately. No AppKit data is required.

### Read Main Only on macOS

In the primary standard **Organizer** window, choose **Manager → Open
Main Once…** for a temporary look at the main checkout's HEAD history.
Choose the main folder itself, check the exact path and scope in the
separate macOS sheet, then explicitly choose **Open Main Once**. The
default is **Cancel**. The five-minute session ends when you close it or
quit. No registration is saved. A previously saved main can be different.

A family error may suggest this action. It cannot reuse the previous
folder choice, diagnose a particular sibling or start the read. A
successful search preview does not establish that a family-wide read is
safe.

For a separate, saved record choose **Read Main Only…** in Manager.
Both modes use the same HEAD reader, page controls and limits.

1. Choose **Choose Main Folder…** and select the main checkout itself.
   The chooser opens in the active Organizer window. Check the exact
   directory and scope in the separate macOS confirmation sheet. Return
   cancels by default. Each sheet has a five-minute deadline. If you close
   a pending review, wait for dismissal before retrying. The selection and
   directory handle must still agree when you choose **Read Main Only**.
2. Check the name, path, branch and full HEAD. Each linked admin name
   is marked **⚠ Unverified**. A lock marker can protect an offline
   checkout. No linked folder is opened or diagnosed.
3. Use **Register Main Only** to save one local record and inspect HEAD.
   Histories through 10,000 commits must fit a verified 4 MiB memory
   index. Longer histories require **Read 100 at a time**. Each page
   repeats the full private object check and can be slow. Use Left and
   Right, Home and End in the list. The last page can have fewer rows.
4. Close with Escape. To reopen, choose the same folder and confirm again.
   The five-minute read is never restored. If a checkout, HEAD, ref or
   linked record changed, review the folder again after using **Forget
   main-only entry**. This removes only that local record. It cannot
   delete files or repair worktrees.

The record is separate from the full catalog, Work tabs, saved spaces,
working status, Work Target and draft. There is no automatic opening on
restart. This route cannot authorize any other operation. Try a fresh
profile with `./Organizer.command --fresh`. Older versions may refuse
the optional profile field. Forget the entry in this build before
downgrading, or keep the original closed profile separate.

This first scope requires a local SHA-1 main with a symbolic branch,
1–99 supported linked admin records and the [bounded ref and object
layout](PRIMARY-LOGS.md#proof-boundary). Store limits include 128 MiB
on disk, 200,000 objects and 256 MiB expanded. The 64 KiB private request
limit may reject a large ref inventory sooner. A short history exceeding
the index budget, unsupported settings, a lock or a damaged shared store
will stop the read. Never interpret an unavailable record as a cleanup
recommendation. Windows, example builds and copied AppKit profiles do
not provide this action.

From this directory use a new private external test root and a locked
standard macOS package. The two checks script only the picker and decision.
They exercise the real hidden app, Git readers, cancellation and restart.
Test the visible macOS dialogs separately with a disposable checkout.

```sh
python3 -IB tests/verify_primary_picker.py
./Organizer.command --check-primary
./Organizer.command --check-primary --large
```

The [single-checkout transition check](SELECTED-CHECKOUT.md) exercises
the unsaved HEAD reader using a separate hidden test request. It cannot
approve a folder in an ordinary window.

### Compare registered worktree HEADs

In the primary standard Organizer or Manager Practice, go to Manager,
choose **All Repositories** or **Open Tabs**, then **Worktree HEADs…**.
Both entry points show all registered checkouts. No folder or history
is opened by the table.

- Use **Refresh** in Manager to check registered HEADs. A saved label
  or reading hint alone leaves a row **Not checked**. Failed verification
  can leave a row **Unavailable**. These are last local observations.
- For commit details, open a checkout in Work, then return to Manager.
  The title and **Committer date (UTC)** come from a loaded commit or
  an exact local branch tip in an open log of the same registered family.
  Each checkout must have its own HEAD evidence. Unknown time sorts last
  in either direction. Opening a remote ref does not move checkout HEAD.
- Sort by **Name**, **Local branch** or **Committer date**. Search names,
  aliases, paths, branches, subjects or full IDs. Select a row for the
  original path, full SHA and evidence source. Use Command/Ctrl+F, the
  arrow keys, Home, End and Escape. Each page holds up to 100 rows.
- A commit time does not show last use. Working state stays **Unknown**
  because this view does not inspect files. The table cannot delete,
  switch or approve a worktree. The separate family inspector still
  requires the opt-in macOS build.

Only the current window keeps observations. Closing a log may drop commit
details. Reopening the application requires new checks. The current Work
log can supply a fresh HEAD even when restoring an older selection.

### Copy a closed AppKit profile on this Mac

Use this optional Terminal command for a small, trusted workspace on the
same Mac. Keep AppKit installed. Close it and leave the original directory
and every checkout in place. Use a private external data root separate
from the source profile. From this directory run

```sh
./Organizer.command --copy-appkit "/absolute/path/to/closed-workspace"
```

1. Check the displayed paths, branches and family boundary. Type the
   displayed **VERIFY** phrase to permit offline verification, including
   linked metadata under the main checkout's parent. Until then the copy
   command reads only the chosen profile. Press Return to cancel.
2. Check the verified counts, Work Target, independent Viewing checkout
   and number of file choices staying behind. Type the displayed **COPY**
   phrase to recheck and save a new private Organizer profile. Only draft
   text transfers. Select files again before any later review.
3. Keep the printed ID. Run `./Organizer.command --copied ID` with the
   same external data root each time. Check the saved space order, live
   tabs, selected commits and pinned message. Normal Organizer startup
   continues to use its separate default profile. To roll back, close
   Organizer and reopen the original AppKit build and profile.

This version accepts only the two original private files `session.json`
(up to 512 KiB) and `session.lock`. It requires Manager version 1, one
complete directly registered family of up to eight available checkouts
under the main checkout's parent, main listed first, a pin and a viewed
tab. Up to 32 saved spaces retain their own orders. Each saved visit
requires an exact full SHA within the first 100 HEAD rows. At most one
active named ref and matching first-page bookmark per checkout can
transfer. A single pinned message must still match its own branch and
HEAD. File picks are counted, then left behind. Unknown fields, sidecars,
discovery grants, tracking, aliases, approvals, unsupported settings and
unresolved selections stop the whole copy.

Copies live under `organizer/v1/local-copy-ID/profile`. Keep each ID with
its original directory. Organizer checks the ID inside the saved state
on open, on save and on `--copied ID --setup-only`. A swapped directory,
a document from another copy or an earlier experimental copy without an
ID cannot be opened this way. Keep those files intact and make a new
copy from AppKit. Do not rename copies or edit IDs by hand.

A crash before
publication can leave a private `.pending-ID` directory. It is never
opened, removed or retried automatically. Keep the original and review
any saved ID before starting over. See the [closed-profile check](../../docs/desktop-parity.md#repeat-the-limited-copy-rehearsal-on-macos)
for a disposable test with real AppKit data.

### Find a Windows checkout for direct review

Run `ManagerPractice.cmd` on a local fixed NTFS drive. In Manager choose
**Find Repositories…** and **All six example worktrees**. The list
shows marker metadata without running Git. A Git file
may be a linked worktree or an invalid pointer. Its target has not been
checked. The scanner reports skipped paths and partial searches separately.
It checks up to 100 markers per step, five levels, 2,000 folders and
20,000 entries, subject to a time limit.

Choose **Review directly…** for one marker. Check the exact path in
the Windows prompt. **Yes** allows one fresh family review, including
linked folders within the example root. Paths outside that root remain
blocked. **No** is the default. Either answer closes the search. Only the
new family screen offers registration. Check the exact worktrees you
want and choose **Register**. The search root is never saved and no
family tracking starts. Search again if the five-minute review expires.

**Windows release check.** Run the locked native tests and
`py -3 -I -B tests/verify_organizer.py` on a disposable root. The hidden
window checks six markers, absence of registration controls, cancellation,
direct folder picks and restart. The physical Windows confirmation dialog
still needs a manual check. Run `ManagerPractice.cmd --fresh` visibly
in an isolated session.
Verify the default No, repeat the search, confirm a linked checkout,
check that all family boxes start empty, register one, and reopen the
profile. Confirm only that member appears and the Git fingerprint is
unchanged. Replacing a marker or closing the owner must not publish a
review. Confirm that a fresh ordinary `Organizer.cmd` profile offers
**Add Folder…** and has no **Find Repositories…** action.

## Return to work and recheck a family

In the primary Organizer, **Open Folder** or Command/Ctrl+O starts a
native selection. A successful choice opens the review in Manager with
no checked rows. Cancel to keep your previous log. Command/Ctrl+Shift+M
opens Manager.

From Work, use **+** or Command/Ctrl+T to search registered worktrees
by name, alias, branch or path. Click a match or use ↑/↓ and Enter.
An open tab is reused. Escape keeps the current log. Choosing a worktree
leaves the existing pin and saved space membership alone. Choose
**Repo Manager…** to register other folders or recheck unavailable ones.

**Show Target** returns to the pinned checkout even
when its tab is closed. It does not change the pin. A full tab strip
requires a free slot first.

In All Repositories select one or more unused registrations for Forget.
Review the list. If any member still has a reference or saved draft,
the whole request fails. Forgetting a registered family member also
removes the corresponding tracking rule. Git data remains on disk.

On macOS a directly registered main checkout offers **Track Family**.
Review the direct parent folders of its registered members and the
in-scope worktrees before confirming. **Tracked** lets you recheck
the saved scope or stop tracking, even after the main checkout goes
missing. A separate native request limit of 512 KiB applies to up to 100 family
records. Other worker inputs keep the 64 KiB limit. New, moved, locked and prunable worktrees require separate
attention. Excluded locations are counted without listing their paths.
An observation never registers a new checkout, reopens a forgotten
folder or changes tabs or spaces. Use **Add Folder** to review additions
or renew an existing grant explicitly. This is a manual recheck. There
is no filesystem watcher or background registration.

## Columns, copying and draft messages

Open **Columns** from Work to change column order, visibility and widths.
Use the header dividers or the keyboard-accessible controls. The primary
Organizer saves this presentation in its private profile. In a standalone
or secondary log the layout lasts for the current window. With the log
focused, Command/Ctrl+A selects loaded rows. Command/Ctrl+C copies visible
text columns in display order, omitting the graph. Use **Copy** or the
context menu for full IDs, subjects or the available checkout path with
full ID. For one selected commit, **Copy Full Message…** opens Details.
Review the message, then choose **Copy Full Message** there to copy the
subject and body with their line breaks. Opening or closing the preview
alone never copies text. This uses the same verified read as Details,
including the 1 MiB patch limit. Keep these private. Copy depends on a trusted browser event.
The app never reads clipboard contents. The automated checks use strings
in memory and cannot certify a host clipboard gesture.

**Copy Context…** is available from **Copy** or a selected row's context
menu in a standard Work log. Select 1–32 commits. Review the exact plain
text and choose **Copy to Clipboard**. Cancel, switching windows, starting
composition or changing the selection discards the review. Ordinary
Command/Ctrl+C still copies visible log rows.

- Each selected commit appears in log order with its full ID and the
  parents listed in the loaded snapshot. Gaps do not add intervening
  commits. A shallow log may omit earlier parents.
- Organizer uses profile-local repository family and checkout numbers.
  Standalone and secondary logs only know a window-local checkout number.
  These numbers cannot identify a repository on another machine.
- By default the text excludes subjects, names, paths, branch labels,
  contact details, messages and diffs. **Include commit subjects** starts
  unchecked each time. Subjects are quoted as JSON strings, not redacted.
  Inspect them for secrets or private information before copying.
- Context is limited to 64 KiB of UTF-8 without truncation. This is a
  snapshot of loaded rows, with no new Git read or check for a moved ref
  on disk. Super Git sends nothing to a service. OS clipboard history,
  sync and other applications can retain copied text.

### Copy selected changed paths

In a standard Work log, select one commit and open **Details & Changed
Files**. In Tree or List, check 1–32 files and choose **Copy Context**.
Right-clicking a checked row reviews that set. Right-clicking an unchecked
row selects just that file. Clicking a filename still navigates the patch.
Changing the view or filter clears the checks. Collapsing a folder removes
its hidden choices. The review stays local until **Copy to Clipboard**.

- Inspect the exact text. It uses the loaded commit, ordered parents,
  comparison base and selected repository-relative paths in Git order.
  The paths are quoted JSON strings with their A/M/D/T status. Search
  normalization and shortened display names never change copied spelling.
- Roots use the empty tree. Merges compare parent 1. A move appears as
  independent deletion and addition paths. No rename is inferred. Table
  can combine those rows or use another parent, so it offers no file copy.
  Ambiguous paths such as drive-qualified or backslash paths are unsupported.
- Display name and commit subject are separate opt-ins, reset at each
  review. A name resembling a path or address is unavailable. Selected
  paths and optional text may themselves contain sensitive information.
  No file contents, diff, remote or author field is added. The same 64 KiB
  limit applies. Closing or changing the source invalidates the review.
- This uses the existing single-commit Details read. It does not open
  files on disk, request a new Git read or send data to an agent. Combined,
  Changes, the floating viewer and Copy Full Message have no file selector.

### Draft messages

Use **Draft** in Organizer to open the message for the pinned checkout.
A target outside the active space keeps its own message. **Save Draft**
stores local plain text. It does not select files or run a Git operation.
A new checkout generation cannot inherit the message. A changed branch
or HEAD requires an explicit decision before keeping the text on the new
basis. Use the separate discard confirmation to remove it. A save failure
keeps the editor open. Save before quitting. An unsaved edit is not
recoverable after process termination. No file selection or previous
execution approval is restored.

## Find a branch or compare local tabs

With the log focused, use **Branches & Tags** or Command/Ctrl+Shift+B.
Search the loaded local ref catalog by full name, object ID, peeled tip or
subject, or enter part of a UTC timestamp. Click **Committed (UTC)**,
**Name**, **Subject** or **Vs base** to sort. Click again to reverse the
order. Sorting keeps the exact ref selected even when another name has
the same tip. The date belongs to the tip commit's committer. An
annotated tag shows the peeled commit's time. It cannot tell you when a
checkout was last used.

The initial base is the checkout HEAD at log load, even when viewing
another branch. Pick a ref and choose **Set as base** to compare with its
full tip ID. **Use HEAD** resets the comparison. Changing the base leaves
the log, Work Target and draft in place. Reopening the picker resets the
base and retains the sort in that window.

| Vs base | Evidence in this log |
|---|---|
| Same tip | Both labels point to the same commit. |
| Ancestor | Following one or more known parent edges from the base reaches this tip. |
| Outside | The complete parent walk from the base ended without this tip. |
| Unknown | Evidence is incomplete. The base can be absent from the loaded rows, an edge can leave the current window or the repository can be shallow. |
| No commit | The reference does not identify a commit. |

The picker uses the loaded snapshot only. It does not page in history,
probe other worktrees or check a server. Reachability alone cannot show
that a change survived a revert or that a branch is safe to delete.

Limit the list to refs at the selected row, inspect the symbolic target
or view a cached origin branch. Opening the exact ref reads its current
local history. The picker does not fetch or switch the checkout. The
primary Organizer remembers one reading hint in each of the last 32
scopes per checkout. An unavailable ref or missing SHA cannot authorize
a fallback. Reload explicitly when the local evidence changes.

**Overview** or Command/Ctrl+Shift+O compares the open tabs in the
macOS Organizer. It reads one at a time. Choose a tab, inspect up to
50 recent or incoming rows, filter that range, or use **Refresh Local**.
A local tracking ref can exist without an upstream. The server and
working file status remain unknown. The time of a local reflog update
is not a server check. Existing mailmaps and unverifiable metadata can
block the comparison. Windows reports this capability as unavailable.

## Investigate related work

- In the primary Organizer, open a checkout different from the pinned
  Work Target and choose **Combined HEADs** beside the repository tabs.
  This tab reads each checkout's local HEAD even if Work is browsing a
  branch or tag. The target can be outside Open Tabs. The pair is fixed
  by the two existing grants. Opening Combined never moves the target.
- **Both HEADs**, **Viewing only** and **Work Target only** filter the loaded
  rows locally. The same full ID gets a row per checkout, including linked
  worktrees. Each row has its own labels, full ID, parents and source path
  in the details area. Search by source, author, committer, subject, ID
  or ref. Each source keeps Git order. Times interleave the two frontiers
  but do not prove a global chronology or cross-repository graph.
- **Partial** means there are more local rows. Scroll down, use the arrow
  keys near the end or choose **Next pages** (Command/Ctrl+L in the list).
  Each request rechecks both histories and reads up to 100 more commits
  per checkout, even when filtering. An exhausted single-source view
  does not advance the other side automatically. Shallow history can end
  locally. Each source is limited to 10,000 loaded commits. The two reads
  are separate observations. If orders conflict, inspect each log separately.
- Click the current repository tab, use its number shortcut or choose
  **Back to Log**. Returning to Combined keeps the last loaded snapshot,
  filters, selected source and scroll position in that window. **Reload
  both** starts a fresh pair. Opening another log, changing the layout,
  entering Manager or interrupting a pending read discards the saved view.
  Stop or a failed check requires a fresh read. No Combined cursor is
  saved to the profile.
- **Linked Work** records an explicit local relationship. Mark one
  selected row, select another commit, then link the pair with a name.
  Browse from either side. **Open Commit** checks the stored scope and
  actual full ID, and preserves the work target. A missing registration
  or rewritten commit can prevent navigation. A matching subject, ticket
  or timestamp never proves a relationship. No network or remote metadata
  is involved. Older builds cannot open every newer profile field. Keep
  separate copies when testing rollback.
- **Cues** highlights independent authors, title fragments and missing
  issue keys. It keeps the full list and order. Cues last for this window.
  In the primary macOS Organizer, **Cues & Review** can also verify literal
  paths and compare the full local scope with an explicitly saved
  checkpoint. Review the roots before marking or replacing a checkpoint.
  A comparison alone never marks anything read. Jump controls apply to
  loaded rows. Windows keeps text cues while path and checkpoint proofs
  remain unavailable. A stale or unverifiable comparison is not a clean
  result.

## Inspect a committed revision

Choose a single row and use **Details & Changed Files** for the verified message, parents,
changed paths and patch. **Files** opens that committed tree. **HEAD Files**
uses the actual checkout tip even when viewing a cached remote ref. Browse
a folder or preview a blob. Open file or folder history and choose a parent
comparison. A partial history is labeled. A binary, unsupported or oversized
blob has no invented preview. Close the dialog to return to the original
log. Use the second log window for independent navigation.

### Read a unified diff

Open **Details & Changed Files** for one commit or choose a comparison
in **Files** history. In the standard primary window each supported patch
opens in **Unified**. Choose **Split** for a side-by-side view, or **Raw**
for the original patch text. Press **Raw** again to return to the previous
view. Mode changes use the current comparison and leave the log alone.

- **Unified** shows the old and new numbers beside the original Git rows.
- **Split** puts removals on the left and additions on the right. Context
  appears on both sides with the original numbers. Each change block aligns
  by position only. A gap has no text or number. A pair does not imply
  a replacement or a character-level match. Long lines wrap within their
  column and the two sides scroll together.
- File headers, mode changes and binary notices span both columns. A
  missing final newline is marked on the affected side without taking
  a line number. A trailing CR beside such a marker keeps the original
  patch in Raw. Metadata-only comparisons have no Split view.
- The optional trial viewers, secondary logs, working changes and message
  copy review keep their existing views. No hunk editing is offered.

Use the up and down buttons to step through hunks. With the patch focused,
Option+Up/Down on macOS or Alt+Up/Down on Windows uses the same local
actions. A held Space preview is noninteractive. The view does not read
another object, invoke Git, select files or change the work target.

- Counts are for text rows in the displayed patch. Binary notices,
  metadata-only renames and mode changes have no invented line numbers.
  CRLF counts describe patch lines only. They do not establish an
  encoding change or tell you which tool produced a large edit.
- A partial **history** can still contain a complete parent patch. Keep
  the history notice. An incomplete **patch**, unsupported header,
  combined hunk, inconsistent range, unsupported line separator or large
  input stays raw when text exists. The presentation budget is 8,000
  rows per comparison group, 16,384 UTF-16 units per line and 1,048,576
  per patch. Existing native byte and time limits still apply.
- Details uses the first parent for merges. A Files history row keeps its
  actual parent. Working comparisons retain the existing HEAD → index and
  index → working labels. Untracked working text stays raw.
- The separately authorized macOS Selected Files example keeps its own
  source, selected endpoints and parent rules. Consecutive selections
  can have an accumulated patch. A reverted change can have no net diff.
  Sparse selections and ambiguous renames retain separate comparisons.
  The new view never interprets missing text as an empty change.

For a merge example, create a fresh standard **Manager Practice** profile.
Add the northern Garden example and open its main checkout. Choose the
local **split-inspection** branch in the log, select its merge, then
**Files → 정원 산책로.txt → File History**. Choose either parent and click
**Split**. The two parents have different lines and lengths. No checkout
is required. Existing example directories are left untouched.

For a standalone example, run `tests/verify_unified_patch.py` with
the packaged binary as described below. Open the generated **Coastal
routes** folder in Workspace. The top commit has three hunks. In Files,
select the Korean text file and choose File History to compare the
earlier merge with each of its parents.

### Compare changed files in one commit

Double-click one log row. **Tree** groups the changed paths by folder.
**List** shows basenames with a directory cue for duplicates. Hover for
the full path. Selecting a file jumps to its section when the first-parent
patch can be matched. The view preference lasts for this window.

In the standard single-commit inspector, **Table** shows
[patch line counts](#follow-one-commit). The separate primary macOS
Manager Practice window also offers a Git statistics comparison.
The standalone selection trial can also view Table without counts. Select **Lines added** or **Lines
removed** to sort numerically, then select again to reverse. A zero is a
real count. An em dash means Git supplied no text count or the row is a
submodule. Large counts alone cannot establish an encoding or line-ending
change. A verified identical move appears as one R100 row, while the
patch, Tree and List retain the deletion and addition.

In Manager Practice, explicitly select the merge parent in Table. Only rows for
parent 1 can jump to the adjacent first-parent patch. The comparison is
empty tree to commit for a root. Details still requires a UTF-8 patch
within 1 MiB. The statistics worker limits the table to 4,096 rows, 8 MiB
per blob and a 2 MiB response. An unavailable comparison stays unavailable.

To try a fresh example, run `./ManagerPractice.command --fresh`, add
**north/Garden**, and use its local branch **file-statistics**. The
latest commit includes two guides, a large addition, an empty file, an
image and a moved note. The preceding merge shows a different file for
each parent. Previously created example checkouts remain unchanged.

### Save one committed patch on macOS

Run `ManagerPractice.command`. In the primary window open Map 1k and
select its oldest commit. Most later commits in this synthetic history
deliberately share the same tree. Open **Details & Changed Files**, then **Create Patch…**.

- **Raw Patch** compares the selected commit to its parent, or an empty
  tree for a root. For a merge, explicitly choose one numbered parent.
  **Email Patch** includes the author and commit message for a root or
  one-parent commit. Neither format sends mail or applies a patch.
- Review the full IDs, byte count and SHA-256. A text preview shows up
  to 128 KiB. The output contains the complete verified bytes up to 1 MiB.
  Empty comparisons, shallow boundaries, unavailable objects and larger
  or unsupported inputs can prevent export.
- Choose **Save As…** and confirm a new file ending in `.patch` within
  two minutes. Use a local folder you own with no extended ACL or shared
  write access, outside Git repositories and the current profile.
  Create a private subfolder first if the usual folder has an ACL.
  There is no overwrite. After cancellation or failure prepare a fresh
  preview. If a result is uncertain, check the destination before retrying.

The selected committed tree supplies the contents. Working files, staged
changes, drafts and the Work Target are independent. Both the export
preview and **Save As…** are limited to the macOS Manager Practice
examples. Ordinary Organizer, standalone Practice and Workspace logs,
secondary windows and Windows have no export controls.

### See who last changed each committed line

Choose **Files** on one selected commit, or **HEAD Files** for the actual
checkout tip. Preview a regular text file and choose **Blame**. To inspect
a range, click a line number and Shift-click its other end, or use
Shift+Up/Down on a line number. You can also type inclusive bounds. Choose
**Blame range** to read those lines. Moving the selection alone runs
no Git command. **Show all lines** expands a result.

Choose a revision in Blame to locate that commit in the selected file's
history. Use Up/Down between revisions. Matching rows say **Blame match**.
Select the parent comparison you want. Its patch covers the whole file.
A merge may have more than one matching row. A matching ID does not prove
that a particular parent introduced a line. Renames, merges and the
bounded walk can leave the origin outside the displayed history.

**Back to Blame** checks the file and original line range again and
returns to the chosen line. **Preview** restores the text and the marked
range. Changing files or closing the viewer clears the selection.
The original log, work target and draft remain independent.

Try it without a working folder in **Practice**. On **Map 1k**, choose
**Oldest** and select the root commit. Open **Files**, preview `map.txt`,
choose line 1 and **Blame range**, then choose the revision and its empty
tree comparison. At the newest commit the same line can be older than
the examined history.

The reader accepts up to 256 KiB and 2,000 lines. Linked checkouts,
shallow histories, binary files and symlinks can have no attribution.
Large object stores or uncertain boundaries stop the read. Attribution
uses local Git objects without checking out the revision or opening a
working file.
See the [native verification contract](BLAME-INTEGRATION.md).

### Find last edits for a selection

In the committed text preview, select line numbers or enter inclusive
bounds and choose **Last edits in history**. This asks Blame for the last
change to each selected line, then reads the same file’s history. If you
already have a Blame result, choose **Compare last edits** for the range
shown on that button. Editing the fields alone never starts a read.

The heading counts distinct origin commits and matching parent comparisons.
A label such as `2, 4` excludes line 3. For a merge, choose a specific
parent to see the whole file patch. The labels identify origin commits,
not which parent changed a line.

Earlier changes and reversions can be absent from the last edits. Check
**All file comparisons** to browse the rest of the returned file history.
Changing this filter clears the patch and keeps the native comparison
order. The walk can stop at 64 commits, 96 parent comparisons, a time or
output limit, a shallow boundary or an ambiguous earlier path. Unmatched
IDs are listed separately and cannot open a guessed comparison. **Back
to lines** reopens the committed preview with the range marked.

Ordinary folders have no full line trace. The range review uses the same
committed blob, Blame and file history grants as the existing individual
controls. It cannot read a working file, move the work target or create
an approval for an earlier revision.

### Trace selected lines in Practice

In **Manager Practice**, open **Map 1k** and jump to the oldest rows.
Select a commit within the first 99 commits. Open **Files**, select
`map.txt`, choose **Preview** and use **Trace changes** for lines 1 to 1.
The original line came from the root. Hover over its short ID to read
the full ID. The subject is shown when that commit is in the loaded log.
**Blame** still shows the last change for each line. **Trace changes**
also works from those line controls and lists Git's changes for the
inclusive range. Use **Preview** to return to the text.

When the trace has verified steps, **Compare traced changes** looks for
the exact commit and parent pairs in the same file history. Each row
requires an explicit choice. The trace can cover more commits than the
file history, so a step can remain unmatched.

The selected revision must have a complete linear history of at most
200 commits. At the tip of Map 1k, expect an explicit limit notice.
The trace stops at a missing path or a change of file type. It cannot
tell a rename from a new path. Repeated lines can make matches
ambiguous. A merge stops the trace without picking a parent.

Only main checkouts in Practice and Manager Practice offer this
[experimental read](RANGE-TRACE-PREWORK.md). Ordinary folders and linked
checkouts do not receive the control.

### Inspect a pinned checkout on macOS

Start **Organizer.command** and register an exact main or linked checkout.
Pin it in Open Tabs. In Work choose **Changes** or press Shift+Command+D
with focus on the log. The heading identifies the pin, its checked-out
branch and actual HEAD, even while a different log or ref is selected.
A linked checkout shows the family and the folder. Switch between the
tree and list or filter by path or version. A mixed file initially
shows HEAD → Index. Choose Index → Working tree to see later edits.
New files show raw text. Refresh after saving in another tool. Back to
Log preserves the previous selection and position. No file choices,
preview approvals or Git mutations result from inspecting these rows.

Ordinary working inspection currently requires Apple Git at /usr/bin/git.
The host can check this installation's fixed system paths without running
a Git command that might already follow an include. With another Git
installation the log stays available but Changes is disabled. To choose
Apple Git for this launch only, run the following from this directory.

    PATH=/usr/bin:/bin:/usr/sbin:/sbin ./Organizer.command

Only an explicit working inspection uses those system settings and the
standard HOME and optional XDG locations. Use the launcher without Git
environment overrides. Unknown means inspection failed.
A global conversion driver may be installed, but active filter rules,
external attributes, config includes, unsafe ignore paths, an index lock,
a shared index or a replaced checkout can prevent inspection. A custom
global ignore must be an exact private path below HOME or use `~/`.
The limits include 1 MiB per settings or ignore file, 8 MiB for the
index, 4,096 changed rows, 4 MiB per response and 1 MiB per patch.
The reader rejects shared base markers regardless of ASCII case, even
if a leftover marker accompanies a standalone index. It also checks the
actual index structure and verifies its SHA-1 or SHA-256 trailer before
comparing against a private timestamped copy. Missing or mismatched
checksums, including all-zero trailers from index.skipHash, leave status
unknown. The log remains independently available.
The observation does not lock out concurrent edits. The standalone
**Workspace** log, secondary windows and Windows have no working status.

#### Review a set of staged versions

In the ordinary macOS Organizer choose **Review Staged…** inside Changes.
Select up to eight staged paths using the folder or file checkboxes.
The list covers the entire pin even when the Changes pane is filtered.
Choose **Read Staged Diffs** to compare each selected index version
against HEAD and read the saved draft for that checkout. Other staged
paths, working edits and untracked files are listed separately. Later
working edits are excluded even on a mixed file. Closing clears the picks.

A changed checkout, stale index, conflicting or duplicate rows, unavailable
draft, oversized patch or failed comparison stops the entire request.
Refresh Changes and inspect Draft if the branch or HEAD has moved.
Each patch is limited to 1 MiB, with 2 MiB of patch text per selection.
This operation cannot determine commit eligibility, stage files or commit.
It never grants a plan or calls the example preview.

#### Review working versions before staging

In the standard macOS Organizer, open **Changes → Review for Staging…**
on a directly registered main checkout. Check the Work Target path,
branch and full HEAD. The current log may belong to another tab.
Choose one to eight tracked modifications and use **Read Working Diffs**.
The chooser lists eligible changes across the pin, independent of the
filter in Changes. Closing it clears the choices.

The review shows Index → Working tree for each selected file, its Git
mode and both blob IDs. For an MM file, inspect HEAD → Index as well.
Staging that entire file later would replace the existing staged version.
Keeping the current index version is a separate choice under **Review
Staged…**. Other staged and working paths appear by name only. This
comparison leaves the index, files and draft unchanged. It issues no
approval and cannot stage or commit.

The check observes working bytes when you request it. Read again after
an edit and refresh Changes if the pin, draft, status or index moved.
It requires regular UTF-8 text edits with unchanged Git mode. It rejects
unverified conversions, binary data, incomplete patches and working
versions that would remove an existing staged change. Conflicting,
renamed or ambiguous lists are unavailable. Additions, deletions,
untracked files and paths requiring Git quoting are outside this first
selection. Limits are 8 MiB of selected working input, 1 MiB per patch
and 2 MiB of patches combined. A failed file stops the whole review.

This action is absent in secondary windows, Practice, isolated trials,
Main Only and Windows. The packaged checks below use private disposable
repositories. Only the independent oracle stages into a separate copy.

```sh
./Organizer.command --check-changes
python3 -IB tests/verify_working_review.py
```

#### Check one staged modification

In the primary macOS Organizer, save a nonblank draft for the pinned
Work Target. Open **Changes → Review Staged…**, select one modified text
file and choose **Check Commit Contents**. The viewed log can belong to
another tab. The comparison shows the current parent, the staged blob ID
reported by Git, the saved draft and the HEAD → Index patch. A second
Index → Working tree patch on the same file shows excluded edits. Other
staged paths stay staged. Other working paths appear by name only.

The result is **Limited · Execution locked**. Author, committer, hooks
and commit eligibility remain unverified. No confirmation or write follows.
Use a directly registered main checkout on a branch with a commit. The
selected file must be a tracked regular text modification with unchanged
mode. Renames, conflicts and ambiguous lists block the check. Missing
proof, binary data or incomplete comparisons cannot yield a positive
result. After an edit to the draft or index, refresh Changes and reselect.
The check is unavailable in secondary windows, Practice profiles, special
builds and ordinary Windows sessions.

Expand **What remains unverified?** to see which extra reads would be
needed for a commit review. This opens an explanation only. It cannot
ask Git for a name, email, hook or configuration value. Only a
[disposable native test](WRITER-LAB.md#identity-and-policy-read-boundary)
can exercise the separate decision in this release.

#### Review the example

In the macOS Manager Practice profile, pin **Map 1k**, open another log
and choose **Changes**. Compare the staged version of `map.txt` with
its working version. The two patches use different starting points.
View the staged addition or the untracked Korean path and use **Refresh
Changes** for a new observation. The profile remains a read-only Git
example. There are no stage or commit actions.

With that same sample pinned, save a draft, open **Changes** and choose
**Review Files…**. Pick staged paths for a commit preview or working
paths for an index preview. The two choices are independent. Inspect
the proposed patch, files kept staged, possible replacements, working
edits left out, saved message and actual blockers. Existing examples
without a Git name or email remain blocked. A new sample has a synthetic
local author. Closing the review clears its temporary file choices.

The working preview uses a disposable index and object store. The
checkout remains unchanged. No execution token is returned. If the
launcher reports a changed example, close it and start a separate
`ManagerPractice.command --fresh`. Do not repair or reuse altered data.

Review Files is confined to that example. The general macOS Organizer
can display changes but cannot stage or commit them. Overview and
ordinary history reads never collect working status.

## Choose data

Practice uses a dedicated `demos/tauri-log-v1` directory. Select an external
root via `SUPER_GIT_DOGFOOD_ROOT` or one absolute path in the checkout's
ignored `target/dogfood-root.txt`. The default uses local application data.
Keep it outside projects, repositories, aliases and redirected folders.
Use `--setup-only` to prepare and print the Practice path without opening
a window. Use `--fresh` to create a separate run. Existing data is never
repaired or replaced automatically.

For one explicitly chosen checkout, use `Workspace.command` or
`Workspace.cmd` with Python Tk available for the native directory dialog.
You can also pass `--folder` and an exact absolute checkout root to the
launcher. A canceled picker opens nothing. The renderer cannot change the
grant. No existing workspace, saved session or command registry is imported.

For the original Workspace launcher only a standalone checkout with a real `.git` directory is eligible.
Do not choose a parent, subdirectory, linked family, alias, partial clone,
shared object store or unsupported configuration. The reader bounds
metadata traversal to depth 32 and 16,384 entries per objects or refs
tree, and rejects hard-linked files there. Many loose objects can exceed
these limits. In standalone mode working status is unavailable on both hosts. A launch reads
neither draft state nor status to infer a clean working tree.

## Diagnose a hidden Manager check

[Manager check timing](MANAGER-TIMING.md) records fixed operation names
and monotonic timings during an explicitly requested synthetic check.
An ordinary launch or an uninstrumented check creates no timing trace.

## Verify

On macOS the Organizer check always creates a new disposable catalog
and six real example checkouts. It drives the ordinary Organizer controls
in a hidden window. The test broker supplies folders and synthetic HOME
and XDG inputs. System settings are disabled for this test. Passing it
does not certify a specific machine's settings or physical keyboard.
The worker suite compares raw Git patches and records before/after
fingerprints, refusals and the tested executable digest. On a stock Mac
with empty system config and attribute locations, repeat the worker
suite with `--apple-empty-system` to exercise the native system lookup
under Apple Git with synthetic user settings.

Build the same release first. In the nested Cargo workspace run

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
```

For patch checks on macOS, use `cargo test --release --locked patch`,
`python3 -I -B tests/verify_patch.py` and
`python3 -I -B tests/verify_organizer.py`. The packaged worker check
applies both outputs to independent synthetic repositories and compares
the resulting Git trees. The hidden webview checks both
formats and an untrusted click. Its host always cancels a save request.
The same Organizer check also compares displayed Table counts with Git
on a separate example branch. It verifies zero statistics requests in Tree
and List, independent sort keys, explicit merge comparisons and rejection
of a stale Details ticket.
Rust tests substitute the native choice in a disposable directory and
exercise actual artifact generation, filesystem checks, replay denial,
head drift, Git apply and mail application. The macOS system Save panel
(`NSSavePanel`) still needs a manual check. In Manager Practice on Map 1k
try Cancel, then a new private file, then a preexisting name. Check that
its old contents survive.

For macOS choose an existing, private external test root. Use the same
root for all commands and write the report outside a checkout.

```sh
./Practice.command --check > "$SUPER_GIT_DOGFOOD_ROOT/check.json"
python3 -I -B tests/verify_ui.py --report "$SUPER_GIT_DOGFOOD_ROOT/check.json"
python3 -I -B tests/verify_ref_review.py
./Workspace.command --check
python3 -I -B tests/verify_reader.py
python3 -I -B tests/verify_blame.py
python3 -I -B tests/verify_file_investigation.py
python3 -I -B tests/verify_single_files.py
python3 -I -B tests/verify_log_union.py
python3 -I -B tests/verify_unified_patch.py --binary "target/release/bundle/macos/Super Git Log.app/Contents/MacOS/super-git-log"
python3 -I -B tests/verify_selection_origins.py
./ManagerPractice.command --check
./Organizer.command --check-changes
python3 -I -B tests/verify_commit_contents.py
python3 -I -B tests/verify_workspace_changes.py
python3 -I -B tests/verify_index_checksum.py
```

For Windows set the root in the environment first. Use direct byte
redirection to preserve UTF-8, including in older PowerShell versions.

```powershell
cmd /d /c '.\Practice.cmd --check > "%SUPER_GIT_DOGFOOD_ROOT%\check.json"'
py -3 -I -B tests/verify_ui.py --report "$env:SUPER_GIT_DOGFOOD_ROOT\check.json"
py -3 -I -B tests/verify_ref_review.py
.\Workspace.cmd --check
py -3 -I -B tests/verify_reader.py
py -3 -I -B tests/verify_blame.py
py -3 -I -B tests/verify_file_investigation.py
py -3 -I -B tests/verify_single_files.py
py -3 -I -B tests/verify_log_union.py
py -3 -I -B tests/verify_unified_patch.py --binary target/release/super-git-log.exe
py -3 -I -B tests/verify_selection_origins.py
.\ManagerPractice.cmd --check
```

Practice runs the real release webviews hidden, with the same catalog and
worker. The UI oracle independently regenerates the histories and compares
Git topology, parents, refs, boundary selection, short tails, jump and return,
two windows and Korean text. First-ready timing starts at webview navigation,
excluding fixture generation, process startup and the launch catalog.
Workspace check substitutes one fixed Practice folder for the dialog and
checks the native catalog and first page via a process probe. The probe reads
one bounded JSON request from stdin and has no IPC entry point.
The separate reader checks create fresh repositories and compare filesystem
and Git fingerprints. Review any explicitly reported skipped platform cases.

| Practice checkout | HEAD count | Expected HEAD |
|---|---:|---|
| Map 1k | 1,000 | `f47942f0d2e597549611eefa2accb3b69471cf6c` |
| Harbor 10k | 10,000 | `ec0203ca615240d9f4dbce20fa481b35f68e027c` |
| Routes 100k | 100,000 | `b69435efe9927b535cd0f20eb30a73faa81ead39` |

All Commits has one extra tip per repository. Practice's on-disk integrity
stamp includes local file identity and differs across machines.

**Manual release checks** on each OS include the picker and its cancel
path, keyboard focus, accessibility, mixed Latin and Korean typing, real
IME composition/confirmation, Backspace, Escape and arrow keys in both
windows. A composition confirmation must leave the search control usable.
A separate deliberate Enter moves to history. Ordinary Enter should work
once. The automated composition events do not establish physical input
behavior. See [ADR 0028](../../docs/adr/0028-tauri-log.md).
