# Desktop log, Repo Manager and local commits

This guide covers the AppKit application. The separate
[Tauri log](../desktop/tauri/README.md) has its own launchers, checkouts
and read-only boundary.

The macOS app can update the Git index and create a real local commit. Try it first with the
disposable repositories. Use a single message editor while reading other
histories, then check the exact staged patch before confirming. No system-wide
keyboard input or screen recording is needed for the automated tests.

## Start the trial

On a macOS 13 or newer development machine, use Swift and the macOS SDK,
Cargo, Rust, Python 3.9 or later and Git with `--no-lazy-fetch` support.
Example setup uses `/usr/bin/python3` and the system Git. From the checkout
root run

```sh
desktop/trial.command
```

It builds **Super Git Organizer** if missing. After source changes rebuild with
`desktop/build.sh`. You can also open **Super Git Organizer.app** in `target`
directly from Finder. The build signs this local bundle ad hoc and verifies
its nested helpers. No developer account or installation is required. This
trial is not a notarized release.

- **Open Example Space** (⌘1) prepares local repositories once. The first
  run can take a few seconds. Later runs reopen the same data. Try **Next
  New**, press Return for the patch and use **Open Related** on the top
  merge to follow the link to **comet**. The editor stays pinned to
  **atlas** on **develop**. **All Commits** shows the later cached main
  branch. **Overview** offers two local bare origins for an explicit Fetch.
  The empty checkout has no upstream. No fetch runs when you open the app.
- **Open My Workspace** (⌘2) starts empty on first use. Choose a trusted
  checkout with **Open Folder** (⌘O), or use **Manager** to register
  existing worktrees or [search a project folder](#find-repositories-under-a-folder).
  No space name is required. Loading a history never checks out a
  branch, stages changes or starts a fetch.

The window shows **EXAMPLE SPACE** or **MY WORKSPACE**. Quit and reopen to
switch profiles. To skip the chooser use `desktop/trial.command --example`
or `desktop/trial.command --workspace [folder]`. A plain folder argument
also opens the workspace. Both profiles support real Git writes after
separate reviews. Only the example's own repositories are accessible in
Example Space. Unsaved approvals never carry over. Work History starts
without fabricated activity. Use the history walkthrough below for prepared
success and failure records.

## Practice with large logs

Run these two launchers from a development checkout. Each reopens its own
profile under the external data root. The regular app chooser and older
walkthroughs keep their own profiles.

| Launcher | First use | How to add folders |
|---|---|---|
| `desktop/practice.command` | Creates Map 1k, Harbor 10k and Routes 100k using local Git. | **Demo folders only**. Outside folders and folder discovery are unavailable. |
| `desktop/workspace.command` | Opens an empty **My Workspace**. | Choose **Open Folder** in Work or **Add Folders** in Manager. |

Practice checks all three identities with both the catalog and log readers
before saving the initial tabs. It reads the first log only. Try **Manager**
first. All three folders should show `main`, with **Checked · 3 worktrees**
after verification. In Work, switch tabs, scroll past row 100 and use ⌘↓
and ⌘↑ with table focus. The work target stays pinned unless you change it.
Opening a blank new space and returning to Browse keeps no pending edit.
Entering a name or selecting a worktree keeps the edit available to resume.

In a new practice profile, open **Changes** and select
\`routes/산책 길.md\`. Staged shows A0 changing to A1. Unstaged shows A1
changing to A2 and B0 to B1. Return to the log. With the first commit
selected, choose **Files → At Selected Commit** and open the same path.
The committed file still contains A0 and B0. Its history shows the rename
from \`routes/walk.md\`. Older profiles are kept intact and may lack this
sample. Use a fresh profile to try it.

The practice data lives under `demos/practice-history-v1`. If a previous
demo is incomplete, keep it and run `desktop/practice.command --fresh` to
create a separate session. A fresh run does not redirect the default
launcher. To keep using an alternate root, set `SUPER_GIT_DOGFOOD_ROOT`
to the same new external directory on each launch. The separate workspace
launcher uses `workspaces/manual-v1/state`. It keeps local paths and drafts
in that private folder and uses the existing Git preferences for checkouts
you choose. Loading either profile does not run a fetch or change a branch.

## Open and reorder tabs in Work

Click **+** beside the Work tabs or press ⌘T to search registered and
recently visited worktrees by folder, alias, branch or path. Check the full path when names match.
Use ↑ or ↓ to choose a row and Return to open it. **Switch to Tab**
selects an existing tab without adding a duplicate. **Open Tab** adds a
verified checkout. Escape cancels. At 32 tabs, close a tab before adding
another one. You can still switch between open tabs.

If the folder is missing, unverified or absent from the list, choose
**Repo Manager…**. Use **Add Folders…** there to register a checkout
or [search a parent folder](#find-repositories-under-a-folder). The
chooser uses local history and the catalog. It never searches the disk
for additional repositories.

Drag a tab to change its position. Dragging the viewed tab or moving a
different tab across it keeps the same log, search, current selection,
work target and draft. The temporary order survives a restart with the
last single commit selected. A **•** marks changes to an active saved
layout. Use **Update Space…** in Manager to replace that layout explicitly.
Switching spaces without updating discards the temporary order.

| Action in Work | macOS control |
|---|---|
| Switch logs | Control-Tab goes forward and Control-Shift-Tab goes back in tab order, wrapping at the ends. ⇧⌘[ and ⇧⌘] also work. |
| Jump to an open tab | ⌘1 through ⌘9 choose positions 1 through 9 from the left. |
| Close a particular tab | Use its ×, middle-click it or right-click and choose **Close Tab**. |
| Close the viewed tab | ⌘W or **Close Tab** |
| Reopen the most recently closed tab | ⇧⌘T or **Reopen Closed Tab** in the tab menu |
| Visit the pinned worktree's HEAD | **Show Log** or ⌥⌘T |

In Work, numbered shortcuts follow the current tab order after a drag,
close or reopen. ⌘9 always means the ninth tab. If a position is empty,
the shortcut does nothing. It never opens a new tab. Pressing the number
of the selected tab keeps the current search and selection. A later
valid tab choice supersedes an earlier log request.

Control-Tab and the number shortcuts leave text editors, active input
composition and sheets alone. On the welcome screen ⌘1 and ⌘2 still
choose the example space and personal workspace.

Closing an inactive tab leaves the current search and selected commits
alone. Closing the viewed tab selects the next tab, falling back to the
previous tab at the end. After closing the last tab you can still edit
the pinned draft. **OUTSIDE TABS** identifies a target whose tab was
closed. Up to 32 closed positions are available during this run.
Switching spaces clears that list. Reopening a missing or replaced
checkout leaves the current log intact.

### Give a repository a short name

Right-click a verified tab or a repository row in Manager and choose
**Set Repository Alias…**. A single selection in Manager also has an
alias button. Enter up to 64 characters and click **Save Alias**.
Choose **Clear** and then save to remove the name. Cancel discards edits.

Linked worktrees share their repository's alias. Two repositories can
have the same alias. A unique alias appears on its own. When it
collides, look for a branch or folder hint. Check the full path in the tab
tooltip. You can still find the original folder or branch in Manager
and the tab chooser. Changing an alias never renames a Git repository,
moves a path, updates a remote or changes a saved work target.

In Manager, a single row's context menu can open its log. In All
Repositories, **Forget** opens the existing confirmation. Keyboard
deletion in a text field never unregisters a folder.

### Read the labels on a commit

The log shows one representative name and a count of additional labels.
Select a row and use the refs menu beside **Details…** to see the full
names and follow one in this checkout. An annotated tag labels its target
commit. A symbolic remote alias shows an arrow to its target.

The viewed ref comes first, followed by actual HEAD, local branches,
remote-tracking branches, tags and symbolic aliases. Names in the same
group use UTF-8 order. When **HEAD → main** represents both HEAD and
the local branch, the additional count skips that branch. Detached HEAD
is labeled explicitly. Viewing a remote-tracking ref only reads the local
cache. Check **Checked out** and **Work Target** before reviewing a write.

### Choose log columns

Use **Columns** or right-click the header. Drag a header to reorder it
and a divider to resize it. **Restore Default Columns** resets the layout.
Order, widths and visibility belong to this profile. At least one
information column stays visible. Source always appears once in filtered
and combined views. Cues and Review appear with their respective features.

**Commit Date** is the original short committer date. **Author Date &
Time** and **Commit Date & Time** show the recorded times and offsets.
Enable **Committer** to compare the person recording the commit with its
author. Hiding a column removes it from row copy. The dedicated full SHA,
subject and path actions still use the original Git data.

## Scroll and jump through history

The first page shows up to 100 commits. Scroll toward the bottom of the
log to read the next page. Press ↓ on the last loaded row to move to the
next commit. The app keeps the top visible commit and its position when
it adds rows. In a combined history, newer rows from the other checkout
can appear above that commit.

Use **Jump** below the log for a single unfiltered history. Keyboard
shortcuts for the ends apply when the log table has focus.

| Action | Result |
|---|---|
| **Oldest Local Commit** (⌘↓ or End) | Show the last local page and select its final row in Git's topological order. A shallow checkout can end before the original root. |
| **Previous 100 Commits** | Move toward the beginning from a jump window. Scroll down again for older rows. |
| **First Commit** (⌘↑ or Home) | Return to the first row of the loaded history. |
| **Back to Reading Position** | Restore the selection and viewport saved before the last jump to an end, within this open log. |
| **Stop Reading** | Stop a pending continuation or jump. The last verified rows remain available. |

The oldest local row can have a later date than another row. With multiple
roots the action follows the same traversal as the displayed graph.
Use Reload (⌘R) after a checkout, shallow boundary or selected ref changes.
For a temporary failure, retry the page with ⌘L or repeat the jump. No
failed read silently advances the cursor.

A jump or distant bookmark scans commit IDs and parents on demand, then
reads details for up to 100 rows. The scan stops at 200,000 commits, 256
pending graph lanes, 32 MiB of graph records or 32 KiB for one record.
If a jump exceeds the limit, choose a narrower history. Sequential
reading uses a separate cursor. After 10,000 loaded commits per source,
choose **Jump → Next History Window** (⌘L) to continue one unfiltered
history. Filtered and combined views stop at that limit. Their searches
start at the beginning of the loaded history. Clear the search to return
to the single-history reading position. A restart restores one saved full
commit ID. It does not persist temporary return positions or ranges.

## Select and copy log rows

Choose **Open Example Space** and focus the log in **Work**. Drag a column
header to move it. The order survives reopening this profile. Try moving **Author** before **Subject**.

1. Click one commit, then ⌘-click another to add or remove an individual
   row. Shift-click to select a range. Check the selection count and
   the number of selected commits from each source checkout.
2. Use ↑ and ↓ to move through rows. Hold Shift to extend a selection.
   ⌘A selects all loaded rows in the displayed list.
3. Press ⌘C with the table focused, use the **Copy** menu, or right-click
   a selected row. Right-clicking an unselected row selects it alone.
   When a text field has focus, ⌘C and ⌘A apply to the text being edited.
4. If the checkout, branch or local history boundary changes while
   paging, reload before continuing. A stale page cannot extend the
   existing graph. A local parent override prevents verified history
   reads. The app does not change the repository to repair it.
5. Scrolling keeps the selected commits as older rows arrive.
   If a selected source or commit disappears, the app clears the batch.
   Changing the search, toggling the combined log, switching references
   or opening a different checkout also resets it. On restart the app
   restores the last saved single selection.

| Action | Result |
|---|---|
| **Copy Row** or **Copy 2 Rows** for a pair (⌘C) | Tab-separated values (TSV) in table order, one line per selected row. Columns follow the current header order. |
| **Copy Full SHA** or **Copy Full SHAs** | Complete commit IDs, one per line. |
| **Copy Subject** or **Copy Subjects** | Commit subjects without reference and link labels. |
| **Copy Full Message** | One verified commit message, preserving line breaks and the body. |
| **Copy Worktree Path & Full SHA** or **Copy Worktree Paths & Full SHAs** | Each source checkout's private absolute path and full commit ID separated by a tab. |
| **Details…** in the context menu | The selected commit, files and patch for a single row. |

Row copy uses the 10-character SHA and decorated subject shown in the log.
It includes **Source**, **Review** and **Cues** when displayed. The drawn
graph has no text to copy. Embedded tabs, carriage returns and line breaks
become spaces in tab-separated cells. Use the full ID action for exact
references. When two repositories contain the same commit, the path action
keeps the sources distinct. It refuses paths containing tabs or line breaks.
Check the destination before sharing paths, author names or private messages.

Select exactly one row to inspect details, mark a commit for linking or copy
a full message. Full-message copy uses the existing Git detail reader. The
same UTF-8 and 1 MiB limits apply to the commit object, metadata and combined
path and patch output. An oversized patch can prevent copying even a short
message. If you change the selection or copy something else during the read,
the earlier message is discarded. All log copy actions require nonempty
output up to 8 MiB. See [ADR 0019](adr/0019-log-selection.md).

## Review Fetch from Work

Choose **Review Fetch…** in **Work** or **History → Review Fetch for Open
Tabs…**. Overview reads local state, then opens the review for the
configured upstreams of **Open Tabs**. The selected commits, search filter
and displayed reference do not determine which tracking refs to fetch.
A pinned checkout outside the current tabs has no separate entry here.

1. All groups start unchecked. No remote connection or login starts on
   opening the review. Select a blocked row to see why. A detached HEAD,
   an unborn branch or a branch without a remote upstream cannot supply
   a fetch target.
2. Review the destination and tracking refs for each group. Linked
   worktrees can share a group. Check only the groups you want, up to four
   worktrees in total. **Fetch Selected** starts the transfers. If a group
   exceeds the limit, reduce its open tabs before reviewing.
3. For a read-only trial, leave the groups unchecked and choose **Back to
   Overview**, then **Close** to return to **Work**. The pinned draft
   stays with its original checkout. To practice actual transfers, use the
   [local bare walkthrough](#fetch-from-local-bare-repositories) or the
   [loopback HTTPS walkthrough](#try-https-fetch).

## Organize worktrees with Repo Manager

Use the controls at the top of the same window. **Work** shows the log
and pinned editor. **Manager** lets you find a checkout or arrange a group.
**Open Tabs** is the current list of folders. A **Repo Space** is a named,
ordered list you can reopen. Both survive a restart. Each profile has
its own catalog and spaces.

### Use the catalog while it checks

Manager shows the saved catalog immediately. **Cached** means its
branches and availability may be stale. You can search, change the sort
order, arrange spaces or return to Work while checks run. **Stop** leaves
the cached list in place. **Refresh** checks known locations again.
Use **Rescan** for an explicit folder search. Tracked families can
add newly verified siblings during Manager entry or **Refresh**. Neither command fetches.
If a checkout is missing, reconnect it and refresh. Opening a new log
still verifies the checkout independently.

### Start with one log

1. Choose **Open My Workspace**, then **Manager**. Use **Add Folders…**
   to select one or more trusted main or linked worktrees. The app checks
   each checkout immediately. Git can report other worktrees in that
   family. Check the proposed paths and click **Register Folders** to
   register this snapshot. Selecting a second sibling may show **Already
   registered**. For ongoing updates, see [family tracking](#track-a-worktree-family).
2. Review the result for each selection. **Details** shows paths and
   reasons. Successful registrations remain available even when another
   selection fails. Use **Choose Again…** to select a corrected folder.
   If you chose a parent folder, follow the search steps below.
3. In **All Repositories**, expand a main row to see its linked worktrees.
   Search by folder, repository, branch or path to find a collapsed child.
   Check the path when names match. Hover to read a clipped name, branch
   or path in full.
4. Click **Open** on the intended row, double-click the row or press Return
   while browsing. **Work** opens that log. The first checkout becomes
   both **Viewing** and **Work Target**. Later choices change the log.
   Use **Set as Work Target** to move the editor explicitly.

### Open a project folder from Work

In **My Workspace**, use **Open Folder…**. A checkout opens its log.
A subfolder inside a checkout can open its enclosing log. For an ordinary
folder outside a repository, choose **Find Repositories…** to search
inside it, **Choose Another Folder…** to try again or **Cancel** to keep
reading. The app never starts that search on its own. The search results
need a separate selection and registration.

A failed folder choice keeps the existing log, search, selection and
pinned draft. **Show Technical Details** provides a short diagnostic
without displaying arbitrary Git error output. Missing folders, blocked
metadata and broken checkouts do not offer a search in their place.

### Find repositories under a folder

A **search root** is a local project folder that may contain several Git
checkouts. You can remember it without opening any of them. Use **My
Workspace** for discovery. **Example Space** only opens bundled checkouts.

1. In **Manager**, choose **Add Folders…** and select one or more ordinary
   parent folders. A mixed selection can also include actual checkouts.
   The app handles those directly and offers a separate search for the
   parent folders. Selecting a parent alone leaves its children untouched.
2. Click **Find Repositories…** in the folder results. Review each
   candidate's path, role and branch. **New** checkouts start unchecked.
   **Registered** rows already belong to your catalog. Check the reason
   on a skipped, unavailable or changed row before trying again.
3. If **Continue (N)** is available, click it to check the next batch
   of up to N Git markers. Results accumulate. Earlier choices stay
   attached to their exact paths even when the table changes order.
   New candidates start unchecked.
4. Leave every candidate unchecked and use **Remember Roots** to save
   only the search locations. Check a row to register one checkout.
   Highlight a row and choose **Select Family** for its verified siblings
   in these results. **Select Verified** selects eligible rows. A forgotten
   checkout requires its own **Restore** checkbox.
5. For more than 100 eligible worktrees, choose **Select First Batch**
   or **Select All**. Check the **Next** and **Later** rows. **Register
   Next** verifies and saves at most 100 together. A family crossing the
   cutoff can move to the next batch. **Register Selected** saves the last
   batch. There is no automatic continuation or retry.
6. If a path or branch changes, that batch stays unsaved. Uncheck the
   affected rows and retry the remaining choices without rescanning.
   Use **Restart Search** to review changed candidates from scratch.
   Earlier batches stay registered. **Back** abandons pending choices only.

The app accepts up to 32 search roots at a time and remembers up to
32 roots per profile. It never watches or scans them at startup. A
rescan leaves existing registrations in place. **Back** closes the
search without saving its pending choices. Direct registrations from
Add Folders remain available.

#### Continue or restart a search

The summary counts verified worktrees, skipped results and pending Git
checks. For example, 40 registered worktrees and 60 rejected markers
can use the first 100 checks with zero new rows. If eight markers are
pending, **Continue (8)** checks those eight. The count describes how
many markers the next step can check. Some may already be registered or
may fail verification.

- **Continue** rechecks the recorded folders and markers, then processes
  the next part of the original queue. New folders require a fresh walk.
- **Restart Search** discards the queue and pending choices and starts a
  fresh walk of the same roots. Use it if a folder or Git marker changed
  between batches. Stale results cannot be continued or saved.
- **Stop** or Escape cancels the current operation. A cancelled search
  cannot be saved. Restart it or go **Back**. Closing the review or the
  app also discards the pending queue.
- On a timeout, review any verified results or try a narrower search.
  A timed-out search cannot continue. The app rechecks every selected
  checkout before saving. If a check fails, none of the batch is saved.

#### Try it with local examples

From the checkout root, generate a fresh tree and launch an empty
practice profile. Replace the state path with a private absolute path
outside the sample tree and all repositories.

```sh
python3 -B desktop/tests/discovery_fixture.py
SUPER_GIT_DESKTOP_HOME="/path/to/empty/discovery-state" desktop/trial.command --workspace
```

Choose the generated `workshop` folder in **Add Folders…**. Search it and
compare the paths of the two checkouts named `atlas`. The sample also
contains linked worktrees, a bare repository, nested checkouts, symbolic
links and deliberately invalid markers. Remember the root without checking
a row. Quit and rerun only the second command. Choose the remembered root,
click **Rescan** and register a single checkout. Verify that only the
chosen checkout appears in **All Repositories**.

To exercise continuation, run `python3 -B desktop/tests/large_catalog_fixture.py`
and open a fresh practice profile. In **Add Folders…**, select the 40
worktree folders inside `catalog/01-registered` directly. Next, choose
the parent `catalog` and click **Find Repositories…**. Check that
**Continue (8)** reaches the remaining candidates. Try checking one,
then choosing **Restart Search** to clear that pending choice.

#### Direct registration and discovery

Choose a trusted checkout directly when you want to register its Git
family. The normal reader can check linked worktrees that Git lists in
other directories. Discovery has a stricter boundary. It checks a single
candidate within one search root and adds only the rows you approve.
Both routes verify the same selected folder's identity and settings.
An unapproved linked checkout with metadata outside the selected
root stays skipped. Select a common parent or explicitly review the
family from an already verified checkout. Direct registration can read
other folders listed by Git before you confirm the proposed additions.

A worktree registered through discovery retains that root constraint.
Selecting it again in **Add Folders…** rechecks its identity within the
same root. This keeps an unchecked sibling out of the catalog. To add
the sibling, use **Rescan** and select it explicitly or track the family.

### Track a worktree family

1. In **All Repositories**, highlight one checkout and choose **Track
   Family…**. You can also highlight a verified row in **Find Repositories**
   without checking any boxes and start the same review there.
2. Check the direct parent folders. If the linked worktrees are in
   another directory, choose **Add Linked Folder…** and select the
   directory containing them. The app does not walk its subfolders.
3. Choose **Preview Family**. The default requires every member to be
   inside the listed folders. If other locations must remain outside,
   enable **Exclude worktrees outside these folders** and preview again.
   The catalog shows only the excluded count and verifies the included
   checkouts individually. This choice does not change how Git reads a
   checkout you explicitly open in Work.
4. Review the main checkout, linked paths, branches and status. Confirm
   **Track Family** to save the rule. Up to 32 parent folders and 100
   worktrees including the main and any exclusions are supported per
   family. For larger groups, use one-time registration in batches.
5. Reopen Manager or click **Refresh**. New verified siblings appear in
   the catalog only. A search in an approved linked-only parent can now
   recognize those tracked members. Other families still require their
   own approval. **Family Settings…** lets you change the scope or
   **Pause Updates**. To resume, review and confirm again.

A lock and a detached HEAD are independent of availability. **Prunable**
reports Git's observation on a complete family. A limited check cannot
infer it for a missing checkout. **Changed** means the saved identity no
longer matches. **Unverified** can mean the whole family needs review.
Check the status and tooltip, restore the original checkout or review the
scope. The app does not prune, repair or delete folders.

Keep your previous profile closed and intact when trying a copy. Return to
that original for rollback. An older build cannot enforce new tracking
rules or preserve them when saving.

#### Review a single checkout

A row marked **Needs Review** has additional descriptive settings that
can be checked separately. No Git command has run for that candidate.
Select the row and choose **Review This Checkout…**. Check the full
path and continue only if you trust the folder and its source.

1. **Cancel** returns to the same results. **Verify This Checkout**
   checks one working folder within the selected root. It cannot add
   its siblings or open a log.
2. If verification succeeds, check **Register** and choose **Register
   Selected** to save the new row. You can still go **Back** without
   adding anything.
3. If a reviewed checkout's settings or branch have changed, use
   **Rescan** on its original root. A successful verification of the
   same identity can offer **Reconfirm**. Check it and save to renew
   the registration in place. **Other Root** indicates that you need
   the previously saved root.
4. If a row is **Skipped**, select it for the full reason. Missing
   linked metadata needs inspection of the original working folder
   and its administrative files. Unsafe or invalid settings cannot
   be approved through the review action. The app performs no repair.

The app checks every selected path again before saving. If a branch,
local configuration or checkout changes, restart the search and review
the new results. No part of a stale batch is registered.

#### Understand partial results

| Limit | Scope |
|---|---|
| 5 levels below the selected folder | Each root, with the root at level 0 |
| 2,000 directories including the root | Each root |
| 20,000 directory entries, including files | Each root |
| 100 Git marker checks, including registered and rejected entries | Each search step across all roots |
| 15 seconds | Each initial search, continuation or save verification |
| 100 selected worktrees | Each separate registration approval within a review |
| 64 KiB | Each Git metadata text file read by discovery, including configuration and pointer files |

**Partial** means a permission failure, interrupted read or search limit
may have left part of the tree unexamined. Review the verified results,
choose a narrower folder or select a trusted checkout directly. The
summary counts all issues and the list shows up to 100 issue rows.
A slow filesystem can delay a stop request. The app never interprets
a missing result as a deletion.

- The walk stops at the first checkout marker on each path, even if the
  marker is invalid. It skips hidden folders, common build and dependency
  folders, bare repositories, Git administrative directories, symbolic
  links and other volumes. Select a specific folder on a local volume.
  Broad locations such as a home directory or volume root are blocked.
- Discovery skips submodules and cannot verify a linked worktree whose
  Git administration lies outside the same search root. A nonstandard Git
  layout or local configuration can also prevent verification. For a
  standard linked checkout, search from a parent that also contains
  the non-bare main worktree. Manager does not register bare primaries.
- A changed root, checkout identity or branch can invalidate pending
  choices. Reconnect the original location and search again. A linked
  worktree's administrative return path must point back to the checkout's
  exact `.git` path, including its spelling.
- Discovery accepts a limited set of ordinary local Git settings. Examples
  include literal monitor and untracked cache booleans, branch descriptions, VS Code
  merge-base labels and supported pull and prune values. With
  `extensions.worktreeConfig=true`, a per-worktree configuration can
  contain only `user.name` and `user.email`. Includes, command helpers,
  filters and unsupported settings can prevent registration.
  Supported preferences include common whitespace rules, push auto-setup,
  the notes rewrite flags and mode, and repeated notes refs and active
  submodule patterns. Branch merge refs such as `"refs/heads/harbor-#42"`
  and `"refs/heads/ferry;v2"` can retain Git's quotes. These preferences
  never authorize Git operations.
  See [checkout verification](adr/0022-checkout-verification.md) for the
  exact settings and review limits.

#### Working folders with Git performance settings

Manager can open a repository with `core.fsmonitor=true` or
`core.untrackedCache=true`. Use a modern Git with `--no-lazy-fetch`
support. The app suppresses both performance features for its own
commands. It leaves your preferences in place. An ordinary status read or
preview preserves the index. After **Stage Selected Files**, Git's new
index can omit the optional untracked cache. A later Git operation
outside the app may rebuild it.

Monitor commands, ambiguous declarations and unsupported values still
block registration. A supported local checkout can still be ineligible
for **Review Fetch**. See the [monitor and cache limits](adr/0022-checkout-verification.md#built-in-monitor-and-cache-preferences).

### Browse registered folders

| Browse view | What it shows |
|---|---|
| **All Repositories** | Main worktrees and their verified linked checkouts. |
| **Favorites** | Star a main worktree to include its family. Expand it to see children. |
| **Recent** | Verified visits, newest first. Registering a family alone adds no visits. |
| **Open Tabs** | Only open checkouts, in tab order. |

The orange **Spaces** column names the saved lists containing that exact
worktree. On a collapsed main row with no membership of its own,
**↳ 2 linked** means two children belong to saved spaces. Expand the row
to see which ones. The **+** count near the disclosure arrow counts all
linked worktrees. A star changes only the current profile's favorites.

In **All Repositories**, choose **Manual** and clear the search. Select
one main row and drag it or use the arrows to move its whole family.
**Path** orders families by full folder path. Choose **Manual** again
to recover your arrangement. The choice survives a restart and leaves
Open Tabs, the order of spaces and their membership unchanged.

### Forget unused registrations

Highlight a row in **All Repositories**. Use ⌘-click to add or remove
individual rows and Shift-click for a range. **Forget…** uses these
highlighted rows. Checkboxes edit membership separately.

1. Choose **Forget…** and review the exact paths and any reasons shown.
2. A path in **Open Tabs**, **Viewing**, **Work Target**, a draft,
   **Favorites** or any saved space blocks the entire request. No other
   selected row is removed. Cancel and select only unused rows.
3. Choose **Forget from Catalog** to confirm an eligible request. The
   working directories, Git data and saved search roots stay in place.
   Forgetting a linked checkout leaves its main worktree intact.

The private profile remembers forgotten locations so refreshing a
family or reopening the app cannot add them back automatically. This
hides those checkouts from the catalog, Recent and the Work tab chooser.
Local history remains on this Mac. To restore an entry, select the exact
checkout again with **Add Folders…** or review and register it in a
search. Opening that checkout explicitly also makes it available again.

### Save two combinations

For a disposable practice set, quit the app and run these commands from
the checkout. Replace the example state path with a new, private, absolute
directory outside any repository. The first command prints the location
of five generated Git families. The second starts an isolated **My
Workspace** where **Add Folders** is available. **Example Space** hides
that button and only opens its bundled repositories.

```sh
python3 -B desktop/tests/polish_fixture.py
SUPER_GIT_DESKTOP_HOME="/path/to/empty/practice-state" desktop/trial.command --workspace
```

1. In **Manager**, add and open `north/atlas` from the generated folder.
   Return to **Manager**. Add `south/atlas` and one of the main checkouts
   with a Korean folder name. Check additional worktrees to reach five
   open tabs. Use the checkboxes to edit the open list. Drag the members
   or use the up and down arrows to arrange them, then choose **Apply Tabs**.
   You can also drag tabs directly in Work.
2. Open **Manager** again. Choose **Save Tabs as Repo Space**,
   enter `Coast` and click **Create & Open**. A space needs at least one
   folder and a unique name of up to 64 characters.
3. Reopen **Manager**. Click **+** beside **Repo Spaces** to start
   with an empty selection. Name it `Tide`. Search for `hotfix/tide`,
   check that linked checkout, then search for and check a folder shared
   with `Coast`. Leave `north/atlas` out of `Tide`. The member list keeps
   your choices across searches. **Cancel** discards pending edits without
   creating a space. Registered folders remain available. **Create & Open**
   saves and opens the new list. **Create Only** saves it while keeping
   the current tabs and log.
4. In **Work**, use the space pop-up to return to `Coast`. Write a draft
   on the pinned `north/atlas` and read a different tab. Switch to `Tide`.
   **Viewing** shows the requested checkout while the log loads. If you
   change your mind, choose another space. A late reply cannot replace
   the newer selection. Check the target and branch before any write.
   **OUTSIDE SPACE** means the target is absent from the saved space.
   **OUTSIDE TABS** warns when the pinned tab is absent from the open
   list. Stage and commit reviews also flag an outside target.
5. Return to `Coast` to restore its saved layout and last viewed member.
   Quit and rerun only the second command with the same state directory.
   Check the draft, selected commit and both space orders.

### Change only the intended list

- **Open Tabs** in **Manager** edits the live layout. **Apply Tabs** keeps
  the current log if it is still included. **Close Tab** on the main window
  closes the viewed tab. A **•** beside the active space and the Manager
  label **Temporary changes** indicate a different layout. Choosing the saved
  space again restores its saved list. Switching away replaces the
  temporary list, so save a combination you want to keep.
- Choosing **Open Tabs** in the main pop-up keeps the current tabs and
  clears the connection to the active space. To replace a saved combination,
  keep that space active while making the temporary changes.
- Choose **Update Space…** in Manager to review replacing the active
  space with the current tabs. Confirm with **Update Space**. To keep
  both combinations, use **Save Tabs as Repo Space** with a new name.
- Drag a saved space in the sidebar or use **↑** and **↓** to save the
  order of spaces immediately.
- Select a saved space on the left. Its members appear in the center
  with a compact catalog on the right. Edit the name field to rename the
  space. Drag members or use **↑** and **↓** to change their order.
  In **Add worktrees**, choose All Repositories, Favorites, Recent or
  Open Tabs to narrow the candidates. Changing this source keeps the
  search and checked members. Choose **Remove from Space** to drop a
  member. **Save Changes** updates only the saved combination, even for
  the active space. Pressing Return in a changed, valid name field also
  confirms the edit. Use **Open Space** to load the saved list into Work.
- The left **Browse** buttons always return to a full catalog view. If
  you have pending edits, **Resume Editing** restores the name, members,
  source and search. **Discard Edits** abandons them. Resolve this
  temporary edit before leaving Manager. **Cancel** in the editor also
  discards it. Pending edits are kept in memory for this window only.
- Finish or cancel any pending edits first. Select the saved space, click
  **Delete Space…**, review its name and paths, then confirm with
  **Delete Space** to remove that grouping. Other spaces and registered
  checkouts stay available. Deleting the active space keeps the current
  layout as **Open Tabs**, including its order, viewing position, work
  target and draft.
- A closed tab or removed member leaves other spaces and disk folders
  untouched. **Unavailable** preserves a missing or changed path. Reconnect
  the original checkout. The app never substitutes a same-named folder.

The current macOS build accepts up to 32 tabs per list. **Overview** reads
up to four at a time. A Fetch approval covers at most four worktrees
across all checked groups. If one group exceeds four, reduce its open
tabs before review. **Work Commit** still accepts two to four distinct
repositories. Registration and switching never check out a branch, fetch,
stage, commit or rebase.

## External example data

The bundle, walkthroughs and QA use one resolver. Run
`python3 -B desktop/tests/dogfood.py` to print the selected data root.
The first configured choice wins.

1. Set `SUPER_GIT_DOGFOOD_ROOT` to an absolute directory for this process.
2. For Finder launches from this checkout, put one absolute path in the
   ignored UTF-8 file `target/dogfood-root.txt`. Recreate it after cleaning
   build output. A standalone copy of the app does not use this preference.
3. The default is `~/Library/Application Support/Super Git Organizer/Dogfood`
   on macOS. Portable Python scripts otherwise use
   `~/.local/share/super-git-organizer/dogfood`.

Use a private directory on a trusted local volume. Avoid symbolic links,
Git checkouts, bare repositories and IDE project directories. An invalid
setting fails without falling back to another root. For example, choose an
external directory in the shell before launching

```sh
export SUPER_GIT_DOGFOOD_ROOT="$HOME/Super Git Organizer Examples"
desktop/trial.command --example
```

The root contains `trial/example/repos` and `trial/example/state` for the
integrated example, `demos/` for specialized walkthroughs and `qa/` for
verification. Existing checkout-local fixtures and previous app sessions
are left in place. Never move linked checkouts or copy their state as a
way to switch profiles. If setup is interrupted or identity checks fail,
preserve the original directory and choose a new external root. No reset
or cleanup runs automatically. See [ADR 0015](adr/0015-unified-trial.md).

## Specialized walkthroughs

The original commands still open focused examples in the same app.
`desktop/demo.command` opens `demos/history-demo`, including staged and
working versions for the same file. Use `desktop/demo.command --fresh`
for a new disposable set. Repeating the regular command resumes the
original set. Where supported, `--fresh` leaves the fixed profile intact.

## Review changes since a checkpoint

Run the disposable walkthrough from the checkout root.

```sh
desktop/checkpoints.command
```

This example starts in **All Commits** with an explicitly labeled example
checkpoint. During fixture creation a synthetic tracking branch advances
by four commits. Two have the same subject and timestamp. One repeats a
previous title. Three have older dates than the previous branch tip.
The app finds all four from the Git graph. A normal session starts
without a checkpoint.

1. In the **Review** column, **New** means newly reachable, **Prior tip**
   marks a saved root and **Prior** identifies other commits in the
   previous history. All rows and graph lanes stay visible.
2. Use **Next New** (⌥⌘N) and **Previous New** (⌥⌘P). **Cued only**
   restricts those jumps to new rows with interest cues. It leaves
   the history, total count and saved filters unchanged. Press Return
   to inspect the patch. In the example, two new rows touch `shared/`.
3. The count covers the complete scope. Search can show a smaller count.
   Clear search to resume navigation across pages. **Next New** can load
   another page. If no matching row appears on that page, continue to
   the next one. The two-worktree combined log has no shared checkpoint.
4. Choose **Set Checkpoint** or **Checkpoint**. Review the worktree, scope,
   old and current tips and any changed aliases. Confirm only if you want
   to record the entire reachable history, including hidden rows and
   earlier pages. Choose **Save Checkpoint** or **Update Checkpoint**.
   **Cancel** leaves the record unchanged. **Forget Checkpoint** removes
   only this scope's record and requires acknowledgment.
5. After an external Git change, use ⌘R to reload the local snapshot.
   A rewind, retag, deletion or missing evidence can produce **Unverified**.
   Inspect the reason. If the current history can be verified, you can
   explicitly replace the old record. Viewing or reloading never does so.

HEAD, individual named references and All Commits are separate for each
checkout and active branch. Linked worktrees can share path interests
while keeping independent checkpoints. A different branch has its own
review state. The last saved time is shown for context only.

The sibling `review-checkpoints.json` file in the desktop session
contains private paths, identities and full ref and object IDs. It is
independent of draft autosaves and link or fetch records. Comparisons
are bounded to 50,000 new commits. Missing objects, partial clones and
unsupported histories can prevent a complete comparison. For the other
limits see [ADR 0014](adr/0014-review-checkpoints.md).

## Browse files at a commit

Select one log row and choose **Files → At Selected Commit** beside
**Details**. Alternatively, choose **At Viewed Checkout HEAD** for the
actual HEAD of the viewed checkout. This can differ from both a remote
branch you are reading and the pinned work target.

The separate window shows its source and full ID. Switch Work tabs
without changing the open tree. Open Files again to use a new source.
Press Return on a folder to enter it or on a file to preview committed
content. Filter the current folder, use **Up** or choose a breadcrumb
to navigate. Symlinks show their stored target. Submodules stop at the
recorded Git object. Binary or large content gets a notice.

Use **File History** or **Folder History** on a selected path. With
nothing selected, request the current folder's history. Choose a
comparison and press Return or **Show Diff**. A merge can appear several
times. Check the parent ID for each comparison. Only unambiguous,
unchanged-content file renames are followed. Folders use their exact path.
If the source moved or changed, reload the log and reopen Files.

This first viewer accepts rows with page offsets below 200,000. A
directory shows up to 2,000 entries within a 2 MiB tree listing. Text
previews are UTF-8 up to 256 KiB. History examines up to 64 reachable
commits and 96 parent comparisons, subject to time and size limits.
A shallow or limited walk cannot prove that no earlier change exists.
The path comparison budget is 8 MiB of raw data and patches are limited
to 1 MiB. History can be partial or a request can be refused. No content
is written into the checkout.

## Browse branches and tags

Try this disposable example from the checkout root.

```sh
desktop/refs.command
```

The initial checkout is `develop`. Its latest commit is from June. The
local `main` branch and the cached `origin/main` have distinct December
commits. The latter is a merge. No server is needed for this example.

1. Choose **All Commits** to see the union of HEAD, local branches,
   remote-tracking refs and tags pointing to commits. The example shows
   129 commits after scrolling, including a tag-only commit. Stash,
   other private refs and reflog-only commits are excluded as roots.
2. Choose **View origin/main** to read the cached remote history. When
   available, the shortcut uses the local symbolic `origin/HEAD` target
   or the cached `origin/main`. Its date belongs to the tip commit.
   The checked-out branch still reads `develop` and the work target stays
   pinned. Press Return on the merge to see its first-parent patch.
3. Open **Branches & Tags** with ⇧⌘B. Filter by type or search by name,
   subject or ID. Try `release`. A local branch and an annotated tag use
   this name. The full names and object IDs distinguish them. Choose
   **Open Log** or double-click a commit-bearing ref. The `assets` tag
   points to a blob and cannot be opened as a commit history.
4. Search the displayed history, enable path cues for `shared` or load
   another page. Clear search to return to the saved commit. A Linked
   Work destination remembers its original scope and verifies it again
   before navigation. **Use This Log** can explicitly update the saved
   destination for the same repository and commit.
5. Choose **HEAD** to return to the original selection. Each worktree
   remembers its most recent scope and separate full-ID bookmarks.
   A missing ref or an unreachable selection is shown without silently
   switching histories. Use ⌘R to reload after external ref changes.
   The two-worktree comparison and reassignment of the work target are
   available from the single-checkout HEAD view.

Pass `--fresh` to create another example or `--all` to start in All Commits.
For a trusted folder, use the [standalone entrypoint](#open-a-trusted-local-folder).
The first default is HEAD. The viewer shows local data only. If no
remote-tracking refs are cached, the Remote filter explains that state.
Fetching remains a separate reviewed action. See [ADR 0013](adr/0013-reference-history.md).

## Check a Repo Space

From the same checkout, run the following command for a separate disposable
space. The example creates local tracking refs from Git objects without
configuring a remote URL.

```sh
desktop/overview.command
```

The first run builds the app if missing and creates the example in
`demos/overview-demo`. Repeat to reopen that session or pass `--fresh` to
create a new one. In any normal window, choose **Overview** or press ⇧⌘O.
Use **Manager** to change **Open Tabs**. Overview includes all
open tabs, even when they differ from the saved space.

1. Compare the worktrees. In the example, `atlas` has one commit only on
   its own side and three only on its locally recorded upstream. The tab
   `comet` is two behind, `beacon` is two ahead, and `Atlas Review` has a
   missing tracking ref. A file with further edits can count as both staged
   and unstaged. **Viewing** and **Target** identify independent roles.
2. Select a worktree, then **Selected** to narrow the list. **All tabs**
   shows one row per worktree and commit. **Upstream only** lists locally
   known commits outside that checkout's HEAD. **Recent HEAD** lists the
   local history. Each range loads up to 50 commits per tab in topological
   order, then sorts the combined rows by commit time. Counts above the
   list apply to the loaded range. Ahead and behind use the full comparison.
3. Search for `station`. Two commits share a subject, author and time.
   Double-click each row to see the two different patches. The tab number
   and SHA beside **Inspect Change** identify the selected change.
   Use **Open Log** for the worktree selected in the upper table. It returns
   to the saved HEAD log selection without switching branches or moving the
   work target. **Close** leaves the existing log and draft in place.
4. Try `Mira` in the authors field and `café` in the search field.
   Comma-separated author fragments match any name. The search also
   matches subject, author, SHA or source. **No issue key** filters out
   subjects with patterns such as `ABC-123` and `#123`. All active filters
   must match. **Save Watch** keeps one set of filters locally across
   launches. **Clear Filters** clears the live search. Save again to forget
   the watch.

**Refresh Local** reads each checkout again. The time at the top records
when the scan finished. **Ref moved locally** comes from the upstream
reflog, which can be absent. A manual update can change this time. An
unchanged fetch can leave it untouched. The server has not been checked.
There is no automatic polling, network refresh, pull or push.

A dash means no reliable value. A missing ref, detached HEAD, unborn branch,
unconfigured upstream, shallow comparison and unavailable checkout have
distinct explanations. Status can be unavailable independently of the
history, including with active Git filters, submodules, shared index
files, warnings or oversized output. Select the row to see why. If a tip or
checkout changes during inspection, refresh and select the change again.
Refresh keeps the selected checkout and commit if available. A selection
that disappeared leaves the change list unselected.

### Working status and Git LFS

Installing Git LFS globally need not block every repository. For each
checkout the app asks Git about the paths in HEAD, the index and the
working tree, including untracked files. For example, a rule for
`*.bin` can coexist with a text-only repository if no inspected path
matches it. When a rule applies, the app cannot safely compare an asset
to its pointer without running a driver. It leaves status unknown and
keeps stage and commit review disabled. The log, draft and independently
verified tabs remain available. Select the affected row in **Overview**
for the reason.

Repository-defined filters, a custom attribute source, a system or user
attributes file, sparse or unchecked entries and unverified metadata can
also block status. The checks require Git support for scoped config,
`git var GIT_ATTR_GLOBAL`, `GIT_ATTR_SYSTEM`, and `git check-attr --source`.
Oversized outputs, warnings or a change during verification require a
fresh read. Use a trusted Git tool for filtered content. Leave the filter
settings in place. See [ADR 0021](adr/0021-desktop-filter-safety.md).

## Spot interesting changes

Run the local walkthrough from the checkout. Use `--fresh` for another
set of disposable examples. There is no server or login in this walkthrough.

```sh
desktop/cues.command
```

The example starts with six upstream commits and four independent cue
settings. Five rows have cues. All six stay visible in their original order.

1. Compare both `MAP-214` subjects. Each matches the configured author.
   They describe separate changes and have separate full IDs.
2. Select the Atlas row titled **Compatibility across map versions**.
   The strip above the list explains the title fragment, missing issue
   key and changed file `shared/format.md`. Press Return to read the patch.
   The complete file list remains available.
3. Check the Comet row with the same subject, author, time and file name.
   Its repository has no shared-path rule. The path cue belongs to Atlas
   and its linked checkouts only. The test-only commit has a **No key**
   cue without a match on author, title fragment or shared path.
4. Choose **Path**, **Author**, **Title**, **No key**, **Unverified** or
   **Any cue** beside **Previous** and **Next**. Use ⌘[ and ⌘] to move
   through matching loaded rows, wrapping at the ends. This choice changes
   navigation only. Press Return on a row or double-click to open details.
5. Open **Cues On** to edit or disable the settings. A normal session
   starts with cues off. Choose **Cues** in the main log or Overview
   to enable them. Apply with ⌘Return or cancel with Escape.

Author and subject fields accept up to 16 comma-separated fragments each.
Any fragment in a field can match, ignoring case. **No issue key** checks
for the absence of an issue-like pattern such as `ABC-123` or `#123`.
It makes no judgment about a commit. The existing **Save Watch** combines
the active search, author and issue filters by intersection. Clearing or
saving that filter does not change cue settings.

Set paths separately for each repository. Use up to 16 literal root-relative
files or directories, one per line and up to 256 UTF-8 bytes each. Slashes
separate components. A trailing slash is optional. No wildcards, parent
paths or regular expressions are accepted. Path matches preserve case and
byte spelling. A merge compares to its first parent. A deletion or either
side of a move can match.

An ellipsis means paths are loading. **Path ?** means the evidence could
not be verified. Hover over a cue for details and up to four matching paths.
An unverified path never removes a matching author or title cue. Refresh
the current log or choose **Refresh Local** after external changes.
Only loaded pages are examined. For the exact limits see
[ADR 0012](adr/0012-interest-cues.md).

## Compare incremental transfers

Run this walkthrough from the checkout. It uses the same prerequisites
and loopback trust as the [HTTPS example](#try-https-fetch). Each launch
creates a new external folder under `demos/`. Keep the app running for
all three reviews. The example server advances its own Atlas branch once
after serving the first pack.

```sh
desktop/incremental.command
```

1. Open **Review Fetch**, select `atlas` and choose **Use Credential Once**
   followed by **Use Demo Account Once**. Check just that group and choose
   **Fetch Selected**. Its two tabs receive the selected histories,
   including a synthetic 2 MiB map. No prior commit IDs are offered.
2. Choose **Review Fetch Again**. Reattach the demo login and approve
   only `atlas` again. The review now shows **Incremental**. The server
   has added one notice. Compare the pack size and object count with the
   previous result, then use **Inspect Change** to read the new patch.
3. Repeat the approval. **Refs only** means the server advertised exactly
   the current local tracking tips and the local objects were checked.
   The GET still has a response body. No POST or pack is needed.

Transfer sizes count HTTP response bodies and Git pack bytes separately.
The pack is part of the POST body. Do not add the two figures together.
Neither includes TLS overhead. A smaller transfer does not guarantee a
faster operation. The helper reconstructs and verifies the selected base
histories in temporary local storage on every eligible comparison.

The private profile stores a random salt in `fetch-profile` and opaque
match records in `fetch-bases`. The app uses these only for the exact
origin, local repository instance and tracking refs. Missing evidence
requires a fresh comparison with no prior IDs sent. A changed selection,
lost proof during transfer or an incomplete local baseline can require
another review. The local baseline has a 512 MiB pack and index limit.
A behind checkout with no proof can still need a complete pack beyond
the 64 MiB response limit.

The optional large fixture uses a 65 MiB file and additional disk space
for isolated clones and packs. It tests refusal of an oversized response,
then simulates an up-to-date clone using only local file transport and
checks a small subsequent update. See [ADR 0011](adr/0011-incremental-fetch.md).

## Try HTTPS fetch

From the checkout, run the following command. This example also needs
OpenSSL, Python with TLS, a macOS curl with explicit CA bundle support
and permission to listen on the loopback interface.

```sh
desktop/https.command
```

A server runs only on `127.0.0.1` for the lifetime of this example. Every
launch generates a private test CA, a server certificate and a new demo
account. The launcher uses its own clones under `demos/https-demo`.
It updates their disposable origin ports on relaunch. Use `--fresh` for
a separate example. The system trust store stays unchanged.

1. Choose **Review Fetch**. The initial list uses local Git only. Select
   the `atlas` group and check its HTTPS URL. Its two worktrees share
   one approval. Without a credential this example returns HTTP 401.
2. Choose **Use Credential Once**, then **Use Demo Account Once**.
   The example has no editable login fields. A credential is attached to
   this group only. **Remove Credential**, unchecking a selected group or
   closing the review discards the attachment.
3. Check all three groups. Confirm the destination of each, then choose
   **Fetch Selected**. The first origin requires login, `comet` remains
   anonymous on the same host and `beacon` returns a redirect to another
   port. The app refuses that redirect. No credentials follow it.
4. Choose **Inspect Change** on a successful row. Compare its new commits
   to the previous tracking tip. Return to Overview to compare against HEAD.
   A new review starts with no credentials and no selections.

### Ordinary HTTPS checkout

Use **Open Folder** or **Manager** for a trusted clone. Only a standard
`origin` URL with a lowercase public DNS host, implicit port 443, plain
ASCII path segments and a `.git` suffix is eligible. Use no embedded
credentials, escapes, query or fragment. Normal mode requires a public
IPv4 address, an explicit system CA bundle and a server that accepts
Smart HTTP v0 with a complete SHA-1 pack. The existing clone restrictions
also apply. Compatibility with individual hosting services is unverified.

The ordinary credential sheet takes an HTTPS username and a read-only
token for one fetch. Use only a trusted destination. Usernames allow ASCII
letters, digits and `-_.@` up to 128 characters. Tokens allow ASCII letters,
digits and `-_./=+~` up to 1,024 characters. Use an account with minimal
read permissions. No login is saved. Authentication failure, redirect or
an unknown result requires inspection before a new explicit review.

An initial comparison can establish matching tips without a pack. If any
tip differs and a prior base is missing, the helper requests full selected
histories without disclosing local tips. Limits include a 4 MiB advertisement,
a 64 MiB response and one million pack objects. A full receive can exceed
these limits even if only one commit is new. There is no SSH, private-host access, custom
production CA, proxy, OAuth, background refresh or push. See
[ADR 0010](adr/0010-reviewed-https-fetch.md) for the exact boundaries.

## Fetch from local bare repositories

Run the prepared walkthrough from this checkout. It uses three disposable
local bare origins, three clones and one linked worktree. Reopening this
example keeps previous results. Pass `--fresh` for a clean example.

```sh
desktop/fetch.command
```

1. **Overview** initially shows one upstream-only commit for `atlas`.
   **Refresh Local** only rereads local state. Choose **Review Fetch**.
   No group is checked. Hover over a repository to see its local source
   path. The `atlas` and `Atlas Review` tabs share one origin and one review.
2. Check all three groups, then choose **Fetch Selected**. Each repository
   has its own outcome. **Stop After Current** finishes the active group
   and skips the remaining queue. Closing an unapproved review receives
   no objects.
3. The first group advances `origin/main` by two commits and
   `origin/review` by one. The second advances `origin/main` by one.
   The third reports a missing remote branch and keeps the old tracking
   ref. Neither unrelated branches nor tags follow the fetch.
4. Select a successful group and choose **Inspect Change** to read a new
   commit and its first-parent patch. Results show the change since the
   old tracking tip. A first observation includes all reachable commits.
   Up to 50 rows are shown per ref. Overview compares the local branch
   with the tracking tip, so its list can contain older arrivals too.
5. **Back to Overview** refreshes the local comparison. The original
   draft, selected files and log stay in place. **Review Fetch Again**
   recomputes the entire review with no selections. Choose only the
   groups to retry. The automated walkthrough restores the missing branch
   in its own disposable origin and retries just that group.

The latest attempt for each local instance and upstream lives in
`fetch.json` beside the session. Times use the local clock. A successful
time marks completion of the verified local operation. A failed attempt
cannot establish upstream freshness. An interrupted intent can retain its
start time with **Unconfirmed**. Check the actual refs before another
review. The app never starts a retry automatically.

The local transport accepts a standard `origin` with an absolute, canonical local
path to a full SHA-1 bare store. It restricts branch names and settings.
It refuses URLs including file URLs, SSH, HTTPS, credentials, rewinds,
alternate storage, custom refspecs, links, hooks and unsupported layouts.
Use trusted local volumes only. Sender inspection copies up to 512 MiB
of object data into private temporary storage and limits each inspected
directory tree to 100,000 entries. A verified pack can remain after a late
refusal. No repository is pruned. See [ADR 0009](adr/0009-reviewed-space-fetch.md).

## Find past work

For a ready-to-explore example, run the following command from the checkout.

```sh
desktop/history.command
```

The first launch builds the test driver if needed and uses it to prepare
two real Work Commit scenarios in new disposable repositories under
`demos/history-walkthrough`. This can take a minute. The script refuses to
overwrite an existing unfinished fixture. Later launches open the same
session. In a normal window click **Work History** or press ⌘Y. The normal
demo and the walkthrough use different local state.

1. Select **Harbor guide** to see the archived task. **Activity** shows
   the first result, a refused commit, fresh review, retry and saved link.
   Search by work name, repository, branch, path, message, SHA or command.
   **Had issues** includes resolved problems. Date ranges match any recorded
   event and **Last week** uses the local calendar's previous week.
2. Use **Git commands** and filter for `update-ref`. **Selected repository**
   narrows the event list to one target. A command exit code describes
   one process. For instance, a configuration lookup may return 1 for an
   unset option. Durations may overlap. No raw arguments or output appear.
3. Choose the first target and click **Verify & Inspect**. Compare the
   full message, SHA, parent and tree. Filter changed paths or select a
   file to jump to its patch section. **Open in Log** opens the exact
   verified commit. **Open Linked Work** goes to its local group.
4. Select **Night service**. One target has already succeeded. The other
   was changed after approval in this fixture. Only **Continue in Work
   Commit** can return to the active review flow. It does not run Git
   writes. The remaining target needs a new review, approval and explicit
   execution. Completed targets never run again.

**Recorded success** describes the local journal. **Receipt verified**
requires current Git evidence. A later branch tip is allowed only if the
recorded commit is still reachable. A missing or mismatched proof blocks
the verified view. This does not weaken the exact-tip check for recovering
an interrupted commit. Uncertain targets stay uncertain in the history
browser. Archived runs have no continuation route.

For a normal history row, double-click it or choose **Details**. This
shows **Git object only**. A merge is compared with its first parent and a
root with the empty tree. Renames use separate delete and add rows. Binary
changes have a Git summary. The reader requires UTF-8 and rejects oversized
results. The commit object, metadata and combined path/patch output each
have a 1 MiB limit. Details and patches are read on demand, not cached
in the journal.

Only Work Commit preview, execution and receipt checks supply command
summaries. This is not a global terminal history. Missing process responses
have no invented exit status. The app does not infer events or dates for
old records. Keep the entire local state directory private.

## Commit one task across repositories

Each repository receives its own local commit. The sequence stops on the
first problem. Earlier commits remain in Git. There is no automatic rollback
or push.

1. Start a fresh demo. In **atlas**, check `draft.txt` and leave its version
   on **Staged**. Write a message. The later edit stays in the working file.
2. Open **comet** and click **Set as Work Target**. Check `route notes.md`
   and write its message. Repeat with **beacon** to try a third repository.
   Browsing a tab alone never changes the pinned editor.
3. Click **Work Commit** and give the work a unique name. Choose two to
   four drafts in the current tabs, one checkout per repository. Working
   versions must go through **Review Stage** first. A shared message is
   optional. Leave it blank for individual messages. Unused original text
   remains in the draft after a shared-message commit.
4. Choose **Prepare Reviews**. On each target, open **Review Selected**,
   inspect the checkout, branch, parent, message, included and excluded
   versions, then acknowledge and click **Approve This Repository**.
   Preparing and approving reviews make no Git changes.
5. Once all remaining targets are approved, click **Commit Locally**.
   Results show each full ID on row selection. **Open Linked Work** goes
   directly to the group when two or more commits have been verified.

The work button reopens the current run after closing or restarting.
If the exact saved draft is still present but its tab was closed, choose
**Open Original Tab**. Opening the verified checkout neither moves the
work target nor runs the review. Reopen Work Commit and review that
target again. Changed, missing or unverified drafts stay blocked.
Checking a receipt alone leaves the current tabs and log selection intact.
The run freezes the initial drafts and checkout identities. Closing clears
approvals. After a failure, review each unfinished target again and click
**Commit Remaining**. If a draft, parent or branch no longer matches,
end the run and prepare a new one with only the unfinished work.

If the outcome is uncertain, use **Check Receipt**. It checks Git and local
proof without executing a commit. A failed check leaves the target uncertain.
Inspect HEAD, reflog and the receipt files before considering a manual
archive. Never assume a missing response means a commit failed. For a link
error, **Retry Link Save** affects only local metadata. See the
[recovery guide](safety-model.md#work-commit-and-interrupted-operations).

**New Work** archives the completed result. **End Work** requires separate
confirmation for unfinished work. The app keeps `work-run.json` beside the
session and archives ended records as `work-<UUID>.json`. The files contain
local paths, work names, draft messages, selected path metadata and results.
Keep them private. No background queue or automatic pruning
is provided.

## Link work across repositories

1. On **atlas**, choose a commit and click **Mark for Link** (⌘K).
   To try an older row, scroll down and choose row 101. A mark alone creates
   no relationship. **Clear** drops it. It survives a restart.
2. Switch to **comet**, select a commit, click **Link to Mark** (⌘K),
   inspect the two worktrees and full IDs, then give the work a name.
   **Create Link** saves this group locally.
3. A linked row shows ↗. **Open Related** jumps to a single partner.
   **Back** returns to the source commit in its own log. **Related** opens
   the group. Select a member, check the complete SHA and click **Open Commit**.
   The work target and draft remain pinned. Temporary filters and combined
   scopes close when opening a specific checkout.
4. Select a third commit and use **Linked Work** (⇧⌘K) to find a group by
   name. **Add Current** adds the selected commit. You can rename a group
   or remove a member. Removing one end of a pair requires confirmation
   to unlink the group. The commits remain in Git.
5. After a reviewed local commit you can use **Mark** or **Link** beside its
   result in the left panel. This selects the new commit even when the log
   shows another checkout. Each commit requires its own independent review.

The app checks the selected group on demand, then verifies the destination
again before opening it. **Outside history** means the commit still exists
locally but is unreachable from the saved scope. HEAD links use the current
checkout history. A named link checks the full branch or tag name. A branch
change or rewrite can cause this. **Missing commit** means the object
is absent. A missing folder or changed repository identity also blocks
navigation. These checks never fetch or check out another branch.

For a missing linked checkout, select the exact same full commit in a
sibling log from the same repository. Open the group and choose **Use This
Checkout** to update only its saved destination. A different clone, a move
of the repository family or a rewritten commit requires an explicit new
association. No cross-device sync or automatic matching is provided.

## Inspect Changes

Choose **Changes** beside **Work Target** or press ⇧⌘D. The tab strip
still names the log you were reading. The comparison header names the
pinned target, its checkout path and HEAD. Choose **Back to Log** to
return to the same row and selection. Opening another tab returns to the log.

1. Use **All**, **Staged** or **Unstaged** to narrow the left-hand list.
   Search, switch between **Tree** and **Flat**, and select a file row.
   Unstaged includes new files. A mixed file appears in either filter.
2. Use the buttons over the patch to inspect **HEAD → Index** or
   **Index → Working tree**. Only available comparisons are enabled.
   The draft caption shows which version would enter review.
3. To include a file, check it or press Space on its row. A mixed file
   defaults to **Staged** even if you are looking at unstaged changes.
   Choosing **Working** explicitly includes the entire working version.
   **Select Matches** changes only the eligible rows in the current filter.
   **Select Staged** replaces draft choices with staged paths across filters.
4. Use **Refresh Changes** (⌘R) after an external edit. Inspect the fresh
   versions in **Review Stage** or **Review Commit** before approving.
   Existing overwrite confirmations and drift checks still apply.

A single-file preview can succeed when an operation is blocked, for
example when a rename prevents selective staging. New files show raw
working text. Binary changes may show a notice. The reader caps inputs
at 8 MiB and patches at 1 MiB. Conflicts, ambiguous names, unsupported
working links, non-UTF-8 text and unsafe filter settings can prevent
inspection. No hunk staging or unstaging is offered.

## Browse and resume a draft

1. On **atlas**, scroll down and select row 101. The graph
   continues across the first page. Inspect the two parents of the merge
   at the top of the log.
2. In **Work Target**, check `draft.txt` and `guide.md`. The first has a
   staged version and further edits. Use Space on a file row to toggle a
   draft choice. Type a message in **Commit draft** (⌘D).
3. Click the **comet** tab. The left panel still belongs to **atlas**.
   Check **Include target log** to see both histories. Search (⌘F) for
   `city guide`, an author, a hash or a source. Clear the field to return.
4. Click **Show Log** (⌥⌘T). Check the selected commit, draft and file
   choices. Quit with ⌘Q and run the same command again.
5. Choose **Atlas Review**, then **Set as Work Target** to start a separate
   draft in a linked checkout. Pin **atlas** again to recover its draft.
   **Switch Log** and the **History** menu can still open recently
   visited folders and linked checkouts. Their order does not assign
   tab numbers. In **My Workspace**, use ⌘O for another folder.
   Use ⌘R to refresh status and history after external changes.

## Keep a draft after an external change

Choose Reload (⌘R) to recheck the work target. With no open tabs this
refreshes only the pinned editor. When another log is open, the draft
still belongs to the pinned checkout.

If the branch or HEAD changed, choose **Keep Message & Review New HEAD…**.
Read the original and current branch, full commit IDs and exact path.
Cancel to keep the previous choices. Confirm to keep the message and
clear all file and version choices for this draft. Select the intended
versions again. This step changes no Git files or approvals. An older
draft without a checkout generation also requires this review. A known
replacement cannot take over the original draft.

## When a session save fails

A warning above the log stays visible independently of commit or stage
status. **Retry Save** retries local session storage only. If a commit
succeeded, do not run the commit again. Before closing with unsaved
changes, retry, stay to copy the message or explicitly quit without
saving. Quitting cannot undo a successful Git operation.

After restart the app can verify the last reviewed commit against a
completed local receipt. It consumes picks only for the same checkout
and unchanged draft. If proof is missing or a message or file version
differs, the draft stays. Inspect the actual HEAD and receipt before
deciding what to do next. Work Commit also stops its queue when a
confirmed result cannot be saved to the session.

## Select versions and complete a local commit

1. Run `desktop/demo.command --fresh`. In **Manager**, use **Open
   Tabs** to check that **Atlas Review** and **comet** are included.
   **Apply Tabs** keeps your pinned checkout and its draft.
2. Pin **Atlas Review**. In **Flat**, check `draft.txt` and `guide.md`.
   Leave `draft.txt` on **Staged** so the later bus note stays on disk.
   Leave `route notes.md` unchecked. It is staged for a different task.
3. Switch to **Tree** and check the `routes/coast` folder. This includes its
   two files. Enter a message, browse **comet** and turn on **Include target
   log**. The work target stays on **Atlas Review**.
4. Click **Review Stage**. Check the current-index to proposed-index patch
   for the three working files. Confirm **Stage Selected Files**. Only this
   approval updates the real index. The draft stays open.
5. Click **Review Commit**. Verify the checkout, parent, identities, message
   and the four paths to commit. **Keep staged** should contain just
   `route notes.md`. Inspect the **Unstaged** tab for later edits. Confirm
   **Commit Locally**. The app verifies the candidate, advances one branch,
   clears its draft and reports the new commit ID. Click **Show Log** to
   find it. The bus note and unrelated staged work remain.

**Select All** covers eligible files, including children inside collapsed
folders. During filtering it becomes **Select Matches** and leaves other
choices alone. Folder controls follow the same rule. File checkboxes and
**Select Staged** change only the local draft. The latter replaces the draft
choices with all staged paths. The layout and version choices survive restart.

For an already staged file with more edits, choose **Working** only when
the whole working file should replace the existing staged version. The
review lists replacements separately and requires another acknowledgement.
The app does not select individual hunks. If every choice already uses a
staged version, skip staging. Cancelling a commit keeps any completed stage.

Review the two operations separately. If either review expires, close the
sheet, reload (⌘R), inspect the changes and review again. If the result is
uncertain, stop and use the [recovery guidance](safety-model.md#desktop-selective-staging).

Selective staging supports up to 128 ordinary paths per request and 8 MiB
of working text. New files, edits and deletions are supported. Custom clean
filters, symlinks, renames, duplicate states and implicit unstaging are
excluded. Committing a subset requires ordinary staged files. Renames and
file/directory exchanges require separate handling.

Commit is unavailable for unborn or detached checkouts, conflicts, active
Git operations, branches checked out in multiple trees, unsupported hooks or
signing, sparse or split indexes, changes to submodules and binary staged
patches. The review requires UTF-8 and limits each patch to 1 MiB (including
staged metadata). The message limit is 64 KiB.

The checkboxes never update the Git index. Conflicts and multiple status
records for one path are visible but unavailable for new selections.
Removed or changed choices remain marked for review until unchecked.
Draft checkboxes alone cannot detect every content change. The review
checks the selected versions again before installing them.

The combined view covers the current and target checkouts. It orders loaded
rows by committer time and collapses shared commits only within the same
repository family. Search matches case-insensitive text and can scan up to
ten additional 100-row pages per log at a time, stopping after a page with
at least 100 total matches. Use **Continue Search** (⌘L) even if the
first scan produces no rows. Search and combined
views are temporary. On restart the app restores the last single log, its
selected SHA and the pinned editor. Filters and temporary row choices expire.

## Open a trusted local folder

The app also starts independently. Build it once and pass a folder, or launch
the bundle, choose My Workspace and use ⌘O. Use `--workspace` to resume.

```sh
desktop/build.sh
app="target/Super Git Organizer.app/Contents/MacOS/SuperGit"
"$app" "/path/to/worktree"
"$app" --all "/path/to/worktree"
"$app" --tabs "/path/to/first" "/path/to/second"
"$app" --overview
"$app" --workspace
```

The optional `--tabs` list supplies up to 32 initial folder shortcuts.
The first folder opens in a fresh session. Existing saved tabs take precedence.
The normal session lives in
`~/Library/Application Support/Super Git Organizer/Workspace/session.json`.
Set `SUPER_GIT_DESKTOP_HOME` to an absolute directory outside the repositories
to isolate it. The file contains local paths, worktree identities, branch
labels, search roots, named spaces, favorites, catalog order, forgotten
locations, plain-text drafts, watch filters and interest settings.
Keep it private. Organizer uses its own default directories and never
imports a previous profile automatically.
Desktop history does not use the CLI registry. The sibling
`linked-work.json` file holds local marks and groups.
It stores plain-text group names, repository paths, checkout labels and
commit IDs. Keep the whole directory private. Desktop sessions created before
local instance verification may require explicitly reopening a folder.
A nonblocking file lock prevents a second instance from overwriting
the same session. Use separate directories to run independent instances.

Opening a missing or mismatched saved checkout reports an error. Reconnect
the checkout or explicitly open a folder. An unavailable SHA leaves the table
unselected until the user chooses a commit. A commit outside the current
scope may still exist on another branch. The viewer expects
UTF-8 paths. Bare repositories need a working checkout.

## Try a copy of a previous workspace

**Super Git Organizer** (trial 19) has a separate workspace and performs
no automatic migration. A private copy of a closed **Super Git Log**
(trial 18) workspace retains its registered worktrees, search roots,
spaces, favorites, tabs, pinned draft and last single reading position.
The catalog starts in **Manual** order. The [upgrade checks](#verify)
use disposable data.

To try a copy of an existing trusted workspace on the same Mac, follow
these steps.

1. Quit both builds. Locate the old workspace. The default for trial 18
   is `~/Library/Application Support/Super Git Log/Workspace`.
   For 17 use `~/Library/Application Support/Super Git Discovery/Workspace`.
   For 16.1 use `~/Library/Application Support/Super Git Spaces/Workspace`.
   For 16.0 use `~/Library/Application Support/Super Git Manager/Workspace`.
   For 15 use `~/Library/Application Support/Super Git Trial/Workspace`.
   If you set `SUPER_GIT_DESKTOP_HOME`, use the directory you specified.
2. Create a new, empty, private directory outside any repository and
   outside both builds' example roots. Copy only the closed workspace's
   state files there, including `session.json` and any sibling records.
   Leave `session.lock` behind. Keep the original profile and every Git
   checkout in place. Never move, copy or delete a repository for this test.
3. Point only this launch at the copy. Substitute the new absolute path.

   ```sh
   SUPER_GIT_DESKTOP_HOME="/path/to/private/state-copy" desktop/trial.command --workspace
   ```

4. Check search roots, registered worktrees, spaces and their order,
   favorites, tabs, pinned checkout, draft versions and reading position.
   In **All Repositories**, choose **Path** and reopen the copy with
   the same override. Check that the sort persisted while the order of
   tabs and spaces stayed intact. The copy still references the original
   repositories. Use disposable repositories for write tests.
5. To roll back, quit **Super Git Organizer** and reopen the earlier app with
   its original profile and settings. Keep the copy separate. Never replace
   the original with the new copy or open newer state in an older build.
   That build can drop fields it does not recognize. Rolling back a profile
   cannot undo Git operations.

Choose a fresh `SUPER_GIT_DOGFOOD_ROOT` if you override the bundled example
location. Do not reuse a previous build's example or QA directory. See
[ADR 0020](adr/0020-manager-usability.md) for ordering, discovery and compatibility.

## Verify

Run the Rust checks in [the contributor guide](../AGENTS.md), then use a new
output directory for each verification run. With no output argument each
runner selects a unique external directory. A relative argument, including
a legacy `target/name`, maps to `qa/name` below the data root. An explicit
absolute output must also be new and external. Set `TMPDIR` to a writable
external directory when running Rust tests to choose the temporary volume.

```sh
bash scripts/ci/test.sh
desktop/build.sh --tests
desktop/trial.command --check
python3 -B desktop/tests/verify_filter_safety.py
python3 -B desktop/tests/verify_filter_ui.py
python3 -B desktop/tests/verify_trial_paths.py
python3 -B desktop/tests/verify_practice_launch.py
python3 -B desktop/tests/verify_practice_safety.py
python3 -B desktop/tests/verify_trial_ui.py
python3 -B desktop/tests/verify_manager_catalog.py
python3 -B desktop/tests/verify_manager_upgrade.py
python3 -B desktop/tests/verify_manager_ui.py
python3 -B desktop/tests/verify_polish_ui.py
python3 -B desktop/tests/verify_polish_switch.py
python3 -B desktop/tests/verify_polish_upgrade.py
python3 -B desktop/tests/discovery_fixture.py
python3 -B desktop/tests/verify_discovery_ui.py
python3 -B desktop/tests/verify_discovery_scope.py
python3 -B desktop/tests/verify_discovery_limits.py
python3 -B desktop/tests/verify_discovery_upgrade.py
python3 -B desktop/tests/selection_fixture.py
python3 -B desktop/tests/verify_selection_ui.py
python3 -B desktop/tests/verify_work_tabs.py
python3 -B desktop/tests/verify_numbered_tabs.py
python3 -B desktop/tests/verify_work_log.py
python3 -B desktop/tests/measure_work_navigation.py
python3 -B desktop/tests/verify_manager_editing.py
python3 -B desktop/tests/verify_open_folder.py
python3 -B desktop/tests/measure_manager.py
python3 -B desktop/tests/verify_discovery_batches.py
python3 -B desktop/tests/verify_family_safety.py
python3 -B desktop/tests/verify_family_ui.py
python3 -B desktop/tests/verify_family_scope.py
python3 -B desktop/tests/measure_family.py
cargo test --locked -p super-git-core --example desktop-refs
python3 -B desktop/tests/verify_selection_upgrade.py
python3 -B desktop/tests/verify_selection_fetch.py
python3 -B desktop/tests/large_catalog_fixture.py
python3 -B desktop/tests/verify_large_catalog.py
python3 -B desktop/tests/verify_discovery_settings.py
python3 -B desktop/tests/verify_discovery_parity.py
python3 -B desktop/tests/verify_discovery_parity_ui.py
python3 -B desktop/tests/verify_quoted_ref.py
python3 -B desktop/tests/verify_quoted_ref_ui.py
python3 -B desktop/tests/verify_monitor_settings.py
python3 -B desktop/tests/verify_monitor_operations.py
python3 -B desktop/tests/verify_monitor_ui.py
python3 -B desktop/tests/verify_discovery_capacity.py
python3 -B desktop/tests/verify_manager_usability.py
python3 -B desktop/tests/verify_tab_chooser.py
python3 -B desktop/tests/verify_usability_upgrade.py
python3 -B desktop/tests/verify.py
python3 -B desktop/tests/verify_drafts.py
python3 -B desktop/tests/verify_changes.py
python3 -B desktop/tests/verify_changes_ui.py
python3 -B desktop/tests/verify_commit.py
python3 -B desktop/tests/verify_commit_ui.py
cargo build --offline --locked --workspace --all-targets
python3 -B desktop/tests/verify_safety_gates.py
python3 -B desktop/tests/verify_stage_identity.py
python3 -B desktop/tests/verify_generation_ui.py
python3 -B desktop/tests/verify_history_boundary.py
python3 -B desktop/tests/verify_history_boundary_ui.py
python3 -B desktop/tests/verify_continuation_scope.py
python3 -B desktop/tests/verify_continuous_log.py
python3 -B desktop/tests/verify_window_recovery.py
python3 -B desktop/tests/verify_session_failure.py
python3 -B desktop/tests/verify_draft_reset.py
python3 -B desktop/tests/verify_work_resume.py
python3 -B desktop/tests/verify_selective.py
python3 -B desktop/tests/verify_selective_ui.py
python3 -B desktop/tests/verify_locate.py
python3 -B desktop/tests/verify_links.py
python3 -B desktop/tests/verify_receipt.py
python3 -B desktop/tests/verify_work.py
cargo test --locked -p super-git-core --example desktop-commit
python3 -B desktop/tests/verify_history_reader.py
python3 -B desktop/tests/verify_history_ui.py
desktop/history.command --check
python3 -B desktop/tests/verify_overview.py
python3 -B desktop/tests/verify_overview_ui.py
desktop/overview.command --check
python3 -B desktop/tests/verify_fetch.py
python3 -B desktop/tests/verify_fetch_ui.py
desktop/fetch.command --check
python3 -B desktop/tests/verify_https.py
python3 -B desktop/tests/verify_https_ui.py
desktop/https.command --check
python3 -B desktop/tests/verify_incremental.py
python3 -B desktop/tests/verify_incremental_ui.py
python3 -B desktop/tests/verify_large_increment.py
desktop/incremental.command --check
python3 -B desktop/tests/verify_cues.py
python3 -B desktop/tests/verify_cues_ui.py
python3 -B desktop/tests/measure_cues.py
desktop/cues.command --check
python3 -B desktop/tests/verify_refs.py
python3 -B desktop/tests/verify_refs_ui.py
python3 -B desktop/tests/verify_files.py
python3 -B desktop/tests/verify_files_ui.py
desktop/refs.command --check
desktop/refs.command --fresh --all --check
python3 -B desktop/tests/verify_checkpoints.py
python3 -B desktop/tests/verify_checkpoints_ui.py
desktop/checkpoints.command --check
desktop/demo.command --check
```

The CI wrapper runs the entire Rust suite with isolated Git configuration.
The desktop filter checks exercise the packaged helpers with synthetic
system, global and included settings, an indexed LFS pointer, staged and
working rules, a linked checkout, warnings and changes during inspection.
They verify that the sentinel driver never runs. The native check stages
and commits selected files on a disposable checkout with an unused driver.
It then activates a rule in one tab and checks the restored draft, unknown
counts and disabled review controls. No test needs a Git LFS installation.

The Organizer checks exercise a first batch with 40 existing registrations
and 60 rejected markers, followed by eight new candidates. They cover
continuation, cancellation, changing roots, overlapping locations and
explicit approval. Manager checks cover sorting, protected removal,
re-registration and space edits. Tab checks exercise search and dragging
while preserving the pinned draft and selected commits.

The settings check requires a Git build with `git worktree add` support
for `--relative-paths` and `--no-relative-paths`. It compares direct and
root-scoped catalog reads for main and linked worktrees, both pointer
styles and selected local settings. It checks refused configurations,
reciprocal paths and unchanged file fingerprints. If
`SUPER_GIT_LOG_PROBE` points to a trusted trial 18 probe, this check
also runs its neighboring `desktop-catalog` helper on the same synthetic
layouts. See `prior_catalog` in `results.json`.

The checkout verification tests compare direct and scoped entries on
real Git-generated main and linked worktrees. Set `SUPER_GIT_PARITY_BASE`
to the absolute path of a trusted earlier `desktop-catalog` executable
to reproduce older refusals on the same fixtures. The native checks use
independent profiles, compare all working and Git files and cover
overlapping roots, renewed approval, cancellation, a stale restored tab
and changed settings. The capacity checks exercise 100 and 101 markers,
32 saved roots and 32 tabs separately.

The quoted-ref checks use Git's own config writer and compare both
checkout types. Run `verify_quoted_ref.py` with `SUPER_GIT_PARITY_BASE`
pointing to the catalog helper immediately before quoted-ref support
to confirm the former rejection on the same inputs. Omit this variable
for a standalone check.

The monitor tests create private worktrees and enable preferences only
after fixture setup. The command guard checks PATH-based Git calls before
executing them. The fixed-path discovery and Fetch processes keep their
separate boundaries. The checks cover an existing untracked cache, review
drift, approved stage and commit, receipt verification and explicit
continuation at 100 of 127 markers. To compare against the earlier refusal,
set `SUPER_GIT_MONITOR_BASE` to a trusted pre-change `desktop-catalog`
executable. Never point a test at a personal checkout or a live monitor.

The trial 19 upgrade check uses a private copy of synthetic Log state.
It verifies that **Path** persists after restart without reordering tabs
or spaces. It also checks the cursor, working version, favorites, saved
roots and unregistered checkouts. For a cross-build run, set
`SUPER_GIT_LOG_PROBE` to the absolute path of a trusted, separately built
trial 18 `target/ui-tests/Probe` beside its helpers. Run
`python3 -B desktop/tests/verify_usability_upgrade.py` again. The older
probe creates the previous profile and reopens a separate copy for rollback.
Without it, the verifier seeds the older schema with local identities.
Check `previous_probe` and `rollback_reopened` in `upgrade.json`.

The log selection fixture prints the external location of two `atlas`
checkouts with matching histories, a linked worktree, an empty checkout
and local bare senders. For manual practice use a separate empty state
directory. Open `north/atlas`, then `south/atlas` and enable **Include
target log**. Compare the Source labels for matching SHAs. The top
commit has a tab in its subject and a multiline message. Use disposable
data for clipboard tests.

The selection UI checks use a private test pasteboard. Compare column
order, selection across pages and copied text. The separate Fetch checks
use disposable bare origins and a loopback HTTPS server. They verify that
opening and cancelling a review makes no server requests. An approved
local transfer can update a different repository from the one supplying
the selected commits. Check the returned log, draft and Git fingerprints.

The trial 18 upgrade check opens a copy of a closed synthetic Discovery
profile. It checks saved roots, selected registrations, both spaces, a
pinned working version and restoration of the last single cursor. To use
the previous build, set `SUPER_GIT_DISCOVERY_PROBE` to the absolute path
of a trusted, separately built trial 17 `target/ui-tests/Probe` beside its
helpers. Rerun `python3 -B desktop/tests/verify_selection_upgrade.py`.
The older probe creates the source profile and tests rollback on another
copy. Without it, the verifier constructs the previous schema. Check
`previous_probe` and `rollback_reopened` in `upgrade.json`.

The catalog checks compare main and linked roles, branches, admin paths and
local identity against actual Git worktrees. The manager UI test uses
synthetic families, duplicate names, spaces and Korean characters in paths,
more than four tabs, a disconnected folder and two saved layouts. Inspect
the generated evidence in each runner's output directory.

The discovery fixture generates a new tree for manual practice. The
discovery checks use separate synthetic trees. Compare the UI results
with the actual checkouts and inspect skipped paths, search boundaries
and the saved roots after a restart. Check that unselected checkouts
stay unregistered and the Git and working-file fingerprints match.

The Discovery upgrade check opens a private copy of a 16.1 profile and
remembers two roots without adding a new checkout. It verifies favorites,
a shared worktree, two saved spaces, selected commits and a pinned draft
with a working version. To exercise the older app as well, set
`SUPER_GIT_SPACES_PROBE` to the absolute path of a trusted, separately
built 16.1 `target/ui-tests/Probe` next to its Git helpers. Rerun
`python3 -B desktop/tests/verify_discovery_upgrade.py`. That probe creates
the prior profile and reopens another copy of it for rollback. Without
the variable, the test builds the prior schema from local Git identities.
See `previous_probe` and `rollback_reopened` in `upgrade.json`.

The navigation tests use disposable local families with long English and
Korean folder and branch names. The switch test checks the displayed log
and work target during navigation. The 16.1 upgrade test opens a copy of a
synthetic 16.0 workspace. It checks two spaces, a shared checkout, selected
commits, a pinned working version and a favorite across restarts. The old
state and the Git files must remain unchanged.

For a cross-build test, optionally set `SUPER_GIT_MANAGER_PROBE` to the
absolute path of a trusted trial 16.0 `target/ui-tests/Probe`. Run
`python3 -B desktop/tests/verify_polish_upgrade.py` again. The verifier
uses that executable to prepare the previous state and reopen an untouched
copy for rollback. Without the variable it generates the prior schema
directly. Check `previous_probe` and `rollback_reopened` in `upgrade.json`.

The earlier upgrade test builds synthetic trial 15 state with two drafts.
Optionally set `SUPER_GIT_OLD_PROBE` to the absolute path of a trusted,
separately built trial 15 `target/ui-tests/Probe` and run
`python3 -B desktop/tests/verify_manager_upgrade.py` again. This also
drives the prior app's test controls and reopens an untouched state copy
with the old build. Check `upgrade.json` for which path ran.

The trial checks open the chooser, resume an example and a separate
synthetic workspace, and compare full Git and working-file fingerprints.
Another isolated example exercises approved local fetches and a selective
commit, including the partial index and remaining working version. Neither
test needs a personal repository or an external account.

The Swift probe adds a test driver to the same window and entrypoint. It
renders the window content offscreen and delivers arrow-key events directly
to the table. The Python runner also launches the regular app binary in
`--check` mode, which loads the window without activation, prints its selection
and exits. Both modes save the session. They need a macOS graphical session.

The overview checks compare counts to porcelain v2, commit rows to Git walks
and patches to Git diffs. They also compare worktree files and Git metadata
before and after reads, including raw indexes, refs, reflogs and object files.
A separate drift test moves a synthetic tracking ref while a row is selected.
The old comparison must fail even when the selected commit remains reachable.
The UI test saves synthetic screen images in the output’s `screens/` directory.

The ordinary log fixture has 119 commits on `atlas`, 120 on each linked worktree, four on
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

The staging checks cover mixed file versions, collapsed folders, filtered
bulk selection, real staging, cancellation and drift. They compare Git blob
IDs and modes against the entire expected tree, check the old index backup,
verify the unselected staged files after commit and exercise concurrent
approvals. See `results.json` in each selection directory and `screens/` in
the UI run. All tests use new disposable repositories.

The locator test checks identity, object loss, revision syntax and identical
hashes in independent repositories. The link UI suite covers two independently
confirmed local commits, a bidirectional jump across a page boundary, pending
marks, restart, search, group edits, checkout repair, identity changes and
stale endpoints. The test verifies repository contents and metadata before and
after link-only operations. Check `receipts/screens/`, `history/screens/` and
`stale/screens/` under its output directory.

The work tests add `beacon` for a third independent repository. They
exercise separate approvals, an index edit after review, partial results,
fresh retry, process loss after publication and a failed link save.
The offscreen driver exits deliberately at one boundary. The verifier
requires the exact exit code and starts a new process to check recovery.
Compare the initial and final Git objects, reflogs, raw indexes, working
files and other checkouts. See each scenario's `screens/` and the top-level
`results.json`. The receipt verifier separately checks read-only recovery,
copied evidence, stale identities and integrity failures.

The history reader suite compares commit contents and patch bytes with Git,
including a root, a merge and a later branch tip. The history UI verifier
exercises date and issue filters, corrupt and legacy archives, read-only
inspection, explicit continuation, and receipt recovery after process loss.
A simulated prior-week timestamp is used only in a separate test copy. The
walkthrough keeps the actual event times.

## Interpreting timings

The family benchmark registers five individual main checkouts, tracks
25 linked folders per family and times the resulting 130-entry catalog.
A separate audit counts one family result per group and one individual
verification per scoped main. It checks that the live tabs and Git
fingerprints stay unchanged. Run timing checks separately from other QA.

The Manager benchmark includes independent repositories, a missing
checkout and five families with 25 linked worktrees each. It times the
first switch and a return from Work. It measures initial layout, an
actual search and the end of verification separately. A second process
forces an offscreen bitmap draw so image readback cannot delay the search.
A separate audit counts replies from the unmodified catalog helper.
For these scoped, verified checkouts each success requires one isolated
Git path query. The missing path is refused before that call.

The delayed case pauses a real reply while editing, changing spaces or
forgetting a folder. It also checks cancellation, a failed local save
and refusal to open an available-looking row whose identity changed.
The tests do not measure presentation on a physical display.

The Work navigation measurement separates the synchronous tab action
from the point when the verified history and editor are ready and from
the later point when local labels have settled. It samples three private
profiles and 15 repeat switches in an optimized offscreen build. A separate
instrumented run checks that opening a tab does not preload other logs,
patches or line histories. These measurements exclude display hardware,
real keyboard latency and the cost of creating fixtures.

The original history measurement below uses a different timing boundary.

First open and restore start immediately before spawning a fresh process.
Switches start before the menu action or folder request. Each timed sample
includes reading Git, rendering a bitmap and handling Down and Up with
selection checks and session saves. Compilation, fixture creation and PNG
encoding are excluded. The empty session and restored session both use the
machine's existing OS cache. This measures a usable offscreen table. It does
not measure Finder startup, display latency or a cold disk.

### Sample with the Work History controls

One arm64 run on macOS 27.3 with Git 2.98.0, Rust 1.100.1 and Swift 6.4.4
used the release reader and an optimized Swift probe.

| Action | Samples | Median | Range |
| --- | ---: | ---: | ---: |
| New session to first usable log | 3 | 370.1 ms | 366.8–372.5 ms |
| Switch between logs | 12 | 192.0 ms | 175.7–205.6 ms |
| Relaunch into row 101 of the review checkout | 3 | 451.4 ms | 421.5–454.6 ms |

All three runs returned to the same full commit ID on the review worktree.
The five history-only before/after snapshots matched. Empty, missing folder, mismatched
family, missing selection and unavailable target checks passed. These small
samples do not establish large-history performance. Windows, VoiceOver and
foreground interactions with the system folder picker remain unverified.
