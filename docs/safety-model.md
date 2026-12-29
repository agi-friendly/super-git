# Safety Model

`super-git` treats Git as a powerful state machine that should be inspected and
validated before writes happen.

The full lifecycle for undoable actions is:

```text
inspect -> preview -> execute -> undo
```

## Tauri log

The [read-only application](adr/0028-tauri-log.md) admits only exact
standalone checkouts in its original folder mode. Each request verifies the approved directory
generation, config and Git layout in a new offline reader. Its IPC cannot
supply a Git command, filesystem location, revision expression or cursor.
Each window uses a separate session. Changing a viewing scope grants no
authority to pin a target or mutate Git. Status is unavailable. A cached
remote-tracking ref says nothing about current server state.

The standard [worktree HEAD table](../desktop/tauri/README.md#compare-registered-worktree-heads)
projects local results from existing checks and authorized log pages.
A registered folder requires its own checked branch and tip. Never derive
a checkout's HEAD from a reading hint, another member, a tracking ref or
a selected commit. A failed read has no replacement evidence. Recheck a
registered slot through the existing controls. The table grants no family
traversal, working status, reachability, transfer, navigation or cleanup.
Dates describe commits only. Unchecked working files remain unknown.

The separate [branch inspector](../desktop/tauri/branch-practice/README.md)
uses a generated family and a private home. It compares the sealed example
before and after inspection and rejects stale or outside family metadata.
A missing checkout or failed status is never treated as clean. Neither
tip age nor reachability confers permission to modify or remove anything.

The optional [Branch Manager build](../desktop/tauri/MANAGER-BRANCHES.md)
restricts inspection to complete registered families inside its sealed
examples. Resolve each comparison from the issued row ticket. Reject
changed layout, scope, membership or tips. Never turn an unverified
status or reachability result into permission to modify a worktree.

[Changes Practice](../desktop/tauri/changes-practice/README.md) accepts
only a fixed private example, with no arbitrary paths or Git arguments
in IPC. A comparison requires the issued proof, exact row and side.
Refuse uncertain status or changed membership. The trial adds no working
status, checkout or write authority to a Windows workspace.

[Work Changes Practice](../desktop/tauri/WORK-CHANGES.md) binds the two
fixed sample identities before opening a separate profile. Each list
belongs to one window, layout and target. A diff requires its original row
and side. Repinning, replacing the list or closing the pane invalidates
the ticket. Only practice session state can change. No live working-tree
privilege or Git action is granted.

The [Primary Refs prototype](../desktop/tauri/PRIMARY-LOGS.md)
reads only its generated main checkout. Never enumerate the parent or
follow a linked destination. Retain fixed ancestor and boundary metadata
checks. Bind slot names and marker metadata without reading pointer
bytes or lock reasons. A lock marker is not a freshness signal. An
unverified record cannot authorize any family or Work operation, even
after a folder reappears. Only the exact selected local branch supplies
the walk. Verify every loose and packed record including shadowed tips,
local tags and remote-tracking refs. Peel only validated IDs in the private
store. A remote HEAD cannot resolve outside its tracking namespace.
A full private copy and strict fsck precede a bounded, native-only index. Delete the private store before returning
the index. A row is never proof of access. On each page, independently
recheck the approved checkout, loose and packed refs and full object
manifest before and after reading rows. Never reuse a prior observation
as either check. Bind the index to one owner, profile and grant, discard
it on failure or cancellation, and expire it after five minutes even when
idle. For the separate 10,100-row example only, check the actual count
and require a new explicit choice to read 100 rows at a time. Each page
repeats full isolated verification and matches the source observed at
the offer. No automatic retry on failed verification, persisted history
index or automatic grant upgrade.

The standard macOS [Read Main Only](../desktop/tauri/README.md#read-main-only-on-macos)
action is independent of both the prototype and family review. Only the
primary local Organizer can request it. The trusted launcher owns the
native picker. Open a non-following local directory handle for the
selected root, retain it across a separate default-cancel confirmation
and compare the device, inode and literal kernel path. macOS may return
a decomposed URL. The broker permits a different spelling for display
only after case-sensitive Unicode canonical equivalence. Always confirm
and use the kernel path. No normalized string authorizes another lookup.

Only after confirmation, verify the actual checkout, isolated object
store and HEAD count. Bind the review to its owner, revision, profile
generation, original grant, source manifest and fixed lifetime. The
private worker requires the same executable as its parent, owned pipes,
an isolated process group and private local scratch. This assumes the
launcher and installed binary are trusted. It is not code-signature
authentication. The ordinary worker rejects these messages.

Before registration or each page recheck the source. Only a verified
count greater than 10,000 may offer slower full-copy pages. Never infer
permission from an error, the selected folder's parent, a linked pointer
or a stored path. Save one inert profile-bound receipt only after explicit
registration. Reopening requires fresh native selection and confirmation.
Expiry can withdraw rows while a completed profile save remains effective.
The hidden check admits only its exact generated root and an empty profile
or the original matching receipt. No working or network permission follows.

The [Organizer](adr/0029-tauri-workspace.md) adds explicit local checkout
and family review. The launcher handles native choices. The application
revalidates scoped grants, their directory generations and selected
records before publication. The separate local work target designates
a checkout. It grants no Git operation. Workspace files never import
the AppKit registry or approvals. Reject stale, locked and malformed
state without replacing it.

Only the separate macOS [profile copy command](../desktop/tauri/README.md#copy-a-closed-appkit-profile-on-this-mac)
can read a chosen closed AppKit session. Require a private local directory
and an exclusive lock on the existing AppKit lock file. Fail on additional
sidecars, unknown fields, missing identities and stale selections.
Review the exact paths before offline family reads. Recreate only direct
grants after comparing the authoritative checkout, admin directory,
member generation, family, instance and branch. Leave picks, operations
and approvals in AppKit. The only publication is a fresh sibling under
the Organizer data root, with no overwrite or automatic retry.
Match the host-issued copy ID inside the saved state against its directory
before showing a workspace or saving an edit. Never adopt an unbound
profile as a copy. This detects mixed-up copies but does not authenticate
files edited by another process with the same access.
These checks detect changes at their boundaries. They cannot freeze a
checkout or protect against a malicious process with the same user rights.

For Tauri revision inspection the host resolves a window-local page ticket
and row, then verifies the exact source and scope. The native viewer retains
path tokens and parent choices. Manager Practice limits direct selection,
family approval and subsequent linked metadata to its example root before
following a pointer. Only the fixed Map checkout in that example profile
supports working comparisons and disposable review.

The standard [multi-commit list](../desktop/tauri/README.md#compare-selected-commits)
requires 2–32 distinct native rows in a single checkout and history.
Recheck the exact raw locations, member generation, page membership,
snapshot and complete parent vectors. Keep a digest over ordered commits,
their edges and touched paths. Recompute and match the digest before
and after each explicit comparison. No renderer-provided SHA, revision
expression or path is accepted. A raw row must match the same literal
path in the unfiltered and path-limited comparison.

Only one unbroken non-merge chain can supply an accumulated diff.
Otherwise show verified individual first-parent comparisons or refuse.
Never follow an inferred rename, silently drop a selected commit, sum
line counts across commits or interpret an incomplete read as no changes.
A selected root compares with the empty tree. A pin has its own ticket
and cancellation generation. Validate the layout and row grants again
before publishing. The separate example statistics and export routes
remain closed to these requests.

The optional [Selected Files check](../desktop/tauri/README.md#selected-files-in-macos-practice)
accepts only page tickets and row numbers from a primary macOS Practice
log. A bounded worker rechecks the checkout, scoped snapshot and selected
commits. A new private ticket binds the positions and digest of the complete
file union. A comparison rederives the exact raw path for the requested
row only after the digest matches. A cancelled, stale, shallow or partial
read cannot publish. This ticket grants no target, export or Git action.

[Line attribution](../desktop/tauri/BLAME-INTEGRATION.md) requires a
current regular text blob in Files. The webview can supply only the
viewer ticket and optional bounds. The host holds the original path
token and validates the anchor, scope, range and committed text again
before rotating the ticket. A displayed origin ID never grants permission
to browse a different object or change a checkout.

The standard primary log can [follow one commit](../desktop/tauri/README.md#follow-one-commit)
through the existing revision inspection command. Resolve the ticket
and row in that window. Reject shallow, stale, replaced, partial and
foreign results. The list checks the same checkout, commit object, full
parents and row membership as Details, and uses only the raw path/status
comparison. It cannot supply a blob or export ticket. Table can request
the existing first-parent patch for that exact row. Compare the digest
of the ordered file list and parents before returning the patch.
Treat a mismatched or unsupported patch section as unavailable. Only
ordinary verified text hunks can supply the displayed numbers. A merge
uses parent 1 and a move remains two endpoints. Never use this list to
authorize another scope, path, target or action.

Only the primary macOS Manager Practice window can request Git numstat counts.
Use a live Details ticket with an explicit merge parent or a single-row
live-list ticket bound to the current first-parent report. In the latter
case a merge requires an explicit choice of parent 1. Neither tickets for
multiple commits nor standalone Practice can authorize that statistics worker. Verify the exact example
grant, original page and ordered parents before enumerating object stores.
Recheck the example, layout, session and row before publication. The
worker uses the committed tree, isolated Git metadata and the same process
deadline and cancellation as patch inspection. Never match decoded labels
to assign counts or grant save permission from a statistics request.

Only the primary macOS Manager Practice window can prepare an export
preview or save a patch from an example checkout. **Create Patch** requires a
live Details ticket. The host retains the page, exact checkout, commit and
source grant. The launcher checks the complete example stamp before and
after each patch read. Only the parent ordinal and raw or email format are choices.
A merge requires an explicit parent and supports raw comparison only.
The isolated worker formats committed objects with a private Git admin
directory and empty working tree. It grants no index or ref access for
mutation. Never derive output bytes from the rendered preview.

One preview grants a two-minute opportunity to request a native Save
panel. A request spends the ticket, including on cancellation. The
renderer cannot supply a destination or a confirmation. The native host
checks the approved parent directory, live workspace, selected page and
fresh worker bytes before publishing a new private file. Reject redirects,
shared-writable or ACL-bearing destinations, existing names, known
checkout and admin paths, current profile and detected repository roots.
Use descriptor-relative creation and atomic no-overwrite publication.
Report uncertainty after a failed post-publication check. Never remove
or replace a user's destination to simulate rollback. Directory identities
are observed at checks, not frozen against other processes between checks.

The separate [line trace](../desktop/tauri/RANGE-TRACE-PREWORK.md)
requires a bounded example grant and a ticket for committed text in a
main checkout. The revision worker rechecks that grant. It rejects a
merge or history beyond 200 commits and stops at a path or type boundary.
The host compares the full text digest and line count with the preview.
Unknown history never becomes an empty successful comparison. Ordinary
folders remain excluded pending stronger object isolation and resource
limits.

For ordinary macOS Organizer Changes the launcher supplies the account
home and optional XDG directory only to a dedicated local worker.
Check the local volume of the selected checkout and its admin directory
and the recorded member generation before reading its index or starting
Git. Use the fixed system locations for Apple Git at /usr/bin/git.
Require the exact Darwin /etc alias. Reject unsupported installations,
shell overrides and missing settings context. The config parser reads
bounded bytes from stdin with global and system files disabled and
includes off. Reject include declarations, redirected or oversized inputs
and global attribute sources before running Git with standard settings.
This assumes a trusted Git installation and account. A concurrent change
restored between observations need not be observable. Bind the
settings and ignore files before and after inspection. Keep their bytes
and digests private. Only the core's private Git directory may convert
working content. Recheck the member, scope, branch, HEAD, file side,
status records and index independently of Viewing. An index digest binds
the selected row even when a new staged version has the same status.

Desktop working-index checks refuse possible shared bases before Git
opens an index. Case-insensitive markers and the DIRC link extension
are independent denial reasons. Validate v2–v4 entry and extension
boundaries including optional threaded offsets and the checkout object
width. Before using the captured bytes, verify the index trailer against
the exact body. Require exactly one compatible layout and SHA-1 or SHA-256
digest, then check the width against the repository object format. A
missing, mismatched or zero trailer (including index.skipHash) leaves
status unknown. Integrity checking detects accidental corruption. It
cannot authenticate metadata deliberately rewritten with a valid digest
or establish the content of every file on disk. Status, attribute
enumeration and the two comparison sides use a private copy with the
original index modification time. Revalidate before returning. A staged
preview retains its Git binary classification and forbids external diff
and text conversion. A split index cannot authorize a plan.

Working content is observed when the diff is read. Neither the observation
nor the draft grants a preview or execution. Only a verified empty result
means clean. Keep the standalone log and Windows working status unavailable.

Organizer messages remain private plain text. A native request takes the
current pin and rechecks its approved member, branch, full tip and draft
version. An unavailable member permits reading the original message.
Keeping text after a tip change and discarding a saved draft are explicit
local actions. Prevent Forget while a message still references the row.
Neither the display order nor a saved message is a file selection or a
write approval. A failed save must preserve the original profile.

Review Staged in the ordinary macOS Organizer takes one snapshot token
and up to eight distinct row numbers. It verifies each staged side, then
rechecks the entire status list, head and index. The host binds the result
to an unchanged window generation, registered pin and saved draft revision.
Only the host may append text. A failed check returns no partial review.
This observation never makes a commit plan or prepares a new index.

**Review for Staging** uses the ordinary macOS Changes grant for
one to eight explicitly selected tracked text modifications. Require
a direct main, branch, HEAD and the original displayed list. Bind
publication to the same window, pinned member, profile, layout and draft
revision. No draft bytes or Git policy lookup belong to this comparison.
Use one private index matching the listed digest. Check each literal
working file against an open descriptor, its mode, bytes and the
destination ID reported by Git. For mixed changes also match the staged
patch to the beginning of the working patch. Reject a return to the
HEAD blob, an observed competing lock, an incomplete set or any changed
evidence. Results describe the last observation. They neither exclude a
concurrent writer nor establish eligibility for an index replacement.
No execution plan, confirmation, journal or receipt is created.

**Check Commit Contents** is restricted to one displayed staged modification
in the primary standard macOS Organizer. Bind the list to that window,
profile generation, layout revision, checkout, index and saved draft
revision. Require those proofs again before publishing. Read both patches
from one verified private index copy. Its digest must match the listing.
For a mixed file, match the staged destination blob to the working patch
base and recheck the selected working bytes. Report Git's object ID as
metadata only. This check does not rehash the object store or guarantee
that a future commit would use these bytes.

Attach only a current saved draft in the host. The reader accepts no
message, author, path, plan ID or consent from the webview. A cancellation
or lost binding invalidates the result. Keep the existing settings and
filter checks. The full local commit review can inspect hooks and unrelated
working files, so it stays outside this route. Do not infer an identity,
policy decision, clean state or permission to write from this comparison.

The scope disclosure is static. Reading an identity is a separate
purpose even if the status reader already checked the same settings
file for a filter. A successful Git identity lookup does not establish
provenance. Require an explicit, attributable name and email for both
roles. The [test-only native read](../desktop/tauri/WRITER-LAB.md#identity-and-policy-read-boundary)
rejects wider sources before identity lookup. Neither consent nor
identity values may enter the renderer or confer permission to execute.

Whole-file reviews in macOS Manager Practice require the fixed Map tip,
the main branch, an ordinary private index, an unchanged launcher
fingerprint and matching native metadata. Verify tracked file evidence
before and after review. An index preview may create temporary shadow
objects. Keep them separate from the checkout. The commit preview
always specifies a selected subset. Never transfer its plan ID as
execution authority or infer a clean tree from a missing comparison.

Tauri family tracking is an additional read-only permission on macOS.
Only direct registrations can contribute parent folders. Enforce the
verified parent boundary before any endpoint inspection. Stop on a
changed approval or missing registration and keep outside locations
private. Tracking cannot authorize registration or mutation.

### Space preview

The selection trial keeps the live list and floating viewer separate.
Each uses its own cancellation generation and native tickets under the
same window budget. The existing selection command accepts 1–32 positions
for the live list. The pinned union still requires 2–32 positions and
a single pinned revision uses Details. Neither can borrow a live-list ticket. Only log focus
can start a press. A release, lost focus, session or scope switch and
a cancelled generation cannot authorize a late held result. A published
pin retains its original snapshot. The momentary view is inert and
cannot request copy or export. Neither presentation changes the checkout,
working target, draft or saved membership.

### Workspace writer experiment

The [Writer Lab](../desktop/tauri/WRITER-LAB.md) has separate packaging,
a separate private catalog and a primary-window-only command. A fresh
checkout grant, the native worktree generation, a verified profile lock,
a bounded preview and an independent system confirmation are all
required. Only its generated local examples are eligible. The standard
product has no execution handler for this operation.

The internal preflight checks an ordinary Organizer model in isolated
tests. It rejects a different profile even with identical tabs, target,
draft and layout revision. Hold the checkout directories, compare the
loose branch tip and index, and verify the object store before and after
the comparison. Check the exact source index used by the temporary
stage calculation. Re-read the full list and tracked changes, including
exclusions. Bind the saved draft again before returning a result.
These checks cannot detect every transient replacement. An observation
does not authorize a write or stand in for the locked plan rebuild.

A stage plan identifies content. Use the attempt-specific macOS API
for installation and recovery. Require a one-use ID, a receipt bound to
the target, the previous index backup and the actual installed index.
The commit attempt requires a matching UUID, current branch and tip,
and the current worktree-generation binding. Only a conclusive outcome
may finish a recorded intent. An interrupted profile write grants no
new attempt. Verification is independent of Git execution. Close and
retry controls may cancel reads but must never terminate a live Git
write or issue it a second time.

The [paired profiles](../desktop/tauri/WRITER-LAB.md#staging-across-profiles)
are fixed synthetic Writer Lab checkouts. The original paired fixture
remains cancellation-only in release checks. The separate
[Stage Practice](../desktop/tauri/WRITER-LAB.md#stage-practice-on-macos)
grant requires the expected role, mode, enrollment, exact generated
commits, private working files and supported index entries. Only the
two named Atlas modifications qualify. Reject commit, arbitrary paths
and folder selection. Both prompts bind the same primary window, plan,
versions and deadline. Revalidate before asking to replace a staged
version and before dispatch. All hidden checks decline every decision.
Before opening a peer profile, hold the shared slot across initial
verification and enrollment. For a running writer take the local
journal before the shared ledger and then the model. Never hold
a shared lock across a sheet. A changed shared seal invalidates an older
review. Persist the reservation before local Begin. Only a proven live
non-dispatch or an exact owner completion can close it. An interrupted
release, unknown outcome or missing evidence must block the next writer.
Reading another profile's state grants no right to recover its result.

The separate [Writer Lab history reader](../desktop/tauri/WRITER-LAB.md#work-history)
accepts a page offset or an expiring page ticket and ordinal. It checks
the profile generation, journal seals, registered member and receipt.
A stage also needs the original index backup and exact live installation.
A commit requires a v2 receipt for the exact work UUID and plan, matching
parent, tree and full SHA, current reachability, matching changed paths
and successful checks of the entire restricted Git object store. An
unresolved intent cannot become a success by reading it. The browser
has no path to confirmation, journal completion or automatic recovery.
The journal is local evidence, not an authenticated audit service.

## Principles

### JSON First

Automation should not scrape prose when structured data is available.

- JSON is the default.
- `--human` is opt-in.
- Success and failure both use predictable envelopes.

### Inspect Is Read-only

`inspect` answers:

- Where am I?
- Which worktree family am I in?
- What is HEAD?
- Is the repo ahead or behind upstream?
- Are there staged, unstaged, untracked, or conflicted paths?
- Is a Git operation in progress?
- What actions look safe enough to preview next?

`inspect` never grants execution permission.

### Desktop History Is Read-only

The [desktop reader](desktop.md) resolves worktrees and walks local commit
history through the core's read commands. It disables lazy fetching, forbids
transport in the app's reader process and requests log metadata without
patches, signatures or notes. It has no write action or raw Git command input.
As with other reads, use trusted local repositories.

Draft checkboxes store path choices in a private local session. They never
call stage, preview or execute. A working file can differ from its staged
version. The viewer displays both states. A saved choice contains no content
snapshot and cannot determine which bytes to commit. Conflicts and ambiguous
paths cannot be newly selected. Keep the session and its lock outside the
repositories. Paths and draft text are stored locally in plain text.

A missing or mismatched worktree, or a commit outside the selected local
history, must remain visible as unresolved until the user acts. A missing
target makes the draft read-only. A failed status read disables path changes
while keeping a verified worktree's message editable.

### Work log selection and clipboard

[Selecting commits](adr/0019-log-selection.md) grants no Git approval.
Preserve the pinned checkout and draft. Never derive a link endpoint,
commit action or fetch target from a batch of selected rows. Before
publishing a full message, check the single selected source and history
scope. Reject stale or incomplete results.

Copy only on explicit request. Ordinary row copy follows visible text
columns and omits the graph drawing. Treat subjects, author labels, ref
names and messages as potentially sensitive. Include absolute checkout
paths only in the dedicated path action. Clipboard contents leave the
private app session. Keep normal text editing shortcuts in the focused
editor and use an isolated test destination for synthetic copy checks.

[Work navigation](adr/0023-work-navigation.md) stores aliases only for
display. Never resolve a checkout, commit, reference or write approval
by alias. Closing the target tab keeps the pinned editor and saved
membership. Reopening follows the ordinary identity and scope checks.
Preserve exact paths for dedicated path copying. Keep keyboard commands
out of an active input composition. The Manager's **Forget** command
requires its own confirmation and never deletes a folder.

### Reading a side-by-side comparison

Split reuses the current verified commit patch or chosen file history
edge. It accepts no path, command or revision from a visual row. Changing
views cannot start an object read, export, select a working file or
authorize staging. Keep existing parser budgets, native byte limits and
partial-result notices. Inputs with unsupported framing, uncertain line
endings or incomplete hunk counts stay raw. Never assign line numbers to
gaps, file metadata, binary notices or missing newline markers.

### Commit bookmarks

Only the primary standard Organizer can persist a [commit bookmark](../desktop/tauri/README.md#commit-bookmarks).
Use native session and page grants for the exact viewed checkout, scope,
branch and commit. Reject a missing registration, a replacement member,
a moved checkout, a different row, stale layout, stale bookmark revision
or a canceled review. Bind the original family, instance, member, root,
admin directory and approved discovery boundary. Preserve exact snapshot
evidence for named and aggregate histories and detached HEAD. A bookmark
cannot start a lookup beyond the user's loaded selection or confer write
permission. A list entry is not a successful live verification.

Require the same fresh row proof for a period edit as for a visit. Accept
only one, three, seven or thirty elapsed days of 86,400,000 ms each, or
explicit indefinite retention. Keep the original native UTC save time.
Reject elapsed choices and settle the old deadline before applying an edit.
The decision time is the native recheck after row verification. An accepted
edit may finish syncing after the old deadline. Only an explicit request
can also set the default for future saves in the same replacement.

Use UTC and monotonic elapsed time. Before dispatching a cancellable row
check, persist the observed UTC floor and terminal transitions for existing
marks. A failed or canceled worker may never publish. Recheck after storage.
A newly observed expiry or clock reversal then requires another save of
terminal states and cancels dispatch or navigation. A list can advance the
floor. A higher post-save UTC observation alone remains in memory until
the next save. Restart can miss a reversal within that gap.

Fail closed on malformed data, unverified storage, unsafe time or a lost
write. The checksum detects accidental damage. A malicious local writer,
an older profile copy or arbitrary clock changes while offline are outside
this guarantee. Expiry blocks use while the entry remains until removal.
Keep older profile copies separate for rollback.

### Pin to Draft

Only a saved, editable, nonblank draft on the actual pinned checkout can
receive a commit reference. Use the primary Organizer bookmark gate and
the same source proof as a visit. Resolve the destination from the native
Work Target, including one outside the current tabs. Verify the layout,
source ticket, target generation, branch, HEAD, draft token and pin revision.
Reject a changed grant, stale request, canceled worker or a different saved
draft, even when the displayed text and commit ID match. The two Git reads
are independent observations. They do not lock external editors or refs.

The host owns the ID, clock and 24-hour deadline. Pin records share the
bookmark time floor, cancellation checks and offline clock limits.
Keep them separate from commit lines, reading hints, marked links,
stage decisions and receipts. Nothing about a commit result renews
a pin. Repeating a pin cannot extend or revive it. Removal uses the
record ID and pin revision without opening Git. A reference may remain
visible as expired, detached or unavailable. Only the exact loaded row
may become a navigation target.

The profile contains local plaintext metadata. The first attachment
adds a field to the draft and a versioned reference list. Old versions
may reject the whole profile. Use separate pre-pin copies for rollback.
A corrupt reference list blocks its use without preventing recovery of
the saved message. No automatic migration of existing profiles takes place.

### Browsing references

Changing the displayed history cannot select a write target. Resolve full
names from the exact checkout's local heads, remotes and tags only. A tag
must peel to a commit. Read detached HEAD explicitly and exclude stash,
other private namespaces and reflog-only objects from the root set.
The union can still contain commits reachable from multiple namespaces.

Bind each scope to the checkout identity, branch, HEAD, shallow boundary
and applicable references. Check membership before using a detail, path
cue or linked destination. A missing ref or changed page requires explicit
recovery. An abbreviated name, another checkout or an equal subject never
substitutes for the requested scope. Ref browsing cannot fetch or switch
a branch. The separate pinned editor keeps its own verification contract.

A jump cannot change the approved root set. Read only full IDs obtained
from the verified traversal. Reject an incomplete walk, a changed
checkout, unknown page boundary, graph limit or mismatched parent.
An end marker refers to local history only. Keep a shallow boundary
visible and invalidate its cursor if the repository deepens. A cancelled
request cannot publish a page into another tab or scope.

[Revision files](adr/0027-revision-files.md) are read from verified
commit objects. Do not resolve path tokens against a working directory.
Require the selected commit to remain in its source page. A matching SHA
in another checkout is insufficient. Recheck parent comparisons and their
paths before showing a diff. A viewer can be closed without affecting
the Work tab or its draft.

### Desktop trial profiles

Keep [example and workspace state](adr/0015-unified-trial.md) separate.
Opening the chooser selects no repository. Only open trusted local checkouts
selected by the user or saved in that workspace. Reject unexpected launch
options before restoring a session. In example mode restrict repository
requests to the example directory, including saved log locations and links.
Do not carry Git selectors or test credentials across profiles.

Create synthetic repositories in external directories. Reject checkout,
bare Git, IDE and symlink ancestors. Never migrate existing fixtures or
replace an incomplete example. Treat example directories and QA evidence
as private. These controls assume trusted local tools and storage. Concurrent
malicious replacement of the profile or executable is outside this model.

[Large-log practice](desktop.md#practice-with-large-logs) keeps demo folder
restrictions and repository validation enabled. A missing session or
replaced practice checkout requires a separate profile. The dedicated
workspace launcher never reads or imports practice state. It preserves
the normal approval checks for real worktrees the user selects.

### Repo Manager and saved spaces

[Cached entries](adr/0024-responsive-manager.md) are navigation hints.
Opening a checkout still verifies its identity. A late background check
cannot restore a forgotten entry or replace newer layout edits. Keep
the current log on a failed interactive folder choice. An offer to
search an ordinary parent folder never starts discovery automatically.

[Repo Manager](adr/0016-repo-manager.md) registers existing local worktrees.
A branch label, folder name or matching commit cannot identify a checkout.
Use the actual path, repository family, local instance and per-worktree Git
directory. Keep unavailable paths visible. Never adopt a replacement at the
same path automatically. Reject conflicting saved identities before showing
that checkout's status or offering it for Fetch.

Registration, tab edits and space changes can save private application state.
They grant no Git approval. Never infer the editor target from the first
tab of a new space when a target is already pinned. Keep its draft with
that checkout and flag a target outside Open Tabs before any write.
Closing a tab or removing a member must leave other spaces, checkout files
and Git metadata alone.

[Manager navigation](adr/0017-manager-navigation.md) uses private local
favorites and verified visits. A star or space label grants no authority
over a related checkout. Treat each folder request independently. Report
invalid choices without adopting an enclosing repository for an existing
missing checkout. Use a short failure reason in place of raw Git diagnostics.

Keep highlighted catalog rows independent of membership checkboxes.
For **Forget…**, block the entire selection if any checkout supplies the
current log, is open, is pinned, has a draft, is a favorite or belongs to
a saved space. Require confirmation for an eligible batch. Retain private
identities to prevent automatic re-registration. Forget preserves local
history and must never delete repository data.

Confirm deletion of a saved space separately. Keep member checkouts,
other spaces, open tabs, reading position, work target and drafts. A
tab drag must never update saved membership or a Git approval.

Super Git Organizer uses separate workspace and example defaults. Test
older state on a private copy of a closed profile and retain the original
for rollback. Older encoders can discard catalog ordering, forgotten
identities, search roots, favorites or spaces. A profile copy still
points to the same repositories and cannot isolate Git writes.

### Repository discovery

Selecting an ordinary parent in Add Folders offers a search. Require a
separate action to search or rescan. A saved root never authorizes a
watcher, background traversal or network request. Keep root paths and
directory identities private.

Direct registration of a new checkout can verify its wider Git family.
During discovery stay inside each reviewed root. A previously discovered
checkout keeps its saved root when rechecked. Skip symbolic links, other
volumes, bare and administrative directories, and unexpected Git layouts. Stop
at the first checkout marker in each branch of the walk. Verify a linked
checkout only when its reciprocal administrative pointers remain inside
the same root for ordinary discovery. An already tracked member
can be recognized under its own verified parent using the previously
approved family. Never follow an unapproved outside pointer during
discovery.

[Family tracking](adr/0025-family-catalog.md) needs an explicit preview
and confirmation. Check scope and local generation on each refresh,
including after restoring a profile. Never infer a family from a name,
branch, remote or SHA. Refuse out-of-scope worktrees by default. With
explicit exclusion, check included members individually and return
only an outside count. Never treat missing or blocked records as
permission to repair, replace or delete. Keep paused and forgotten
members out of automatic additions. Recheck the tracked generation
before a write review and again before invoking the existing executor.

Check up to 100 Git markers per explicit step, including registered
and rejected markers. Revalidate the original walk before continuing.
Keep selections tied to exact paths across reordered results. Refuse
a stale continuation or cancelled search. A restart discards all choices.
Report partial coverage and retain unavailable registrations.

Manager checks the selected folder's local settings before starting Git.
Reject includes, executable configuration, unsupported per-worktree
fields, unsafe metadata and broken links. Never show raw settings or
command diagnostics. A valid preference for whitespace, push, notes,
submodule selection or pruning grants no permission to use it.
Only a literal full branch merge ref containing a comment delimiter
can use the [quoted form](adr/0022-checkout-verification.md#classify-all-settings-before-running-git).
Do not decode escapes or expand the permission to other settings.

[Built-in monitor and cache settings](adr/0022-checkout-verification.md#built-in-monitor-and-cache-preferences)
are accepted only as single literal booleans. Override both to false
in desktop Git children. Suppress optional index refreshes and never
fall back to an older Git that lacks the offline flag. Recheck the
original settings for a write. Preserve the existing Fetch exclusions.

For narrowly supported custom metadata, stop before Git and offer
**Needs Review**. Require a separate user decision for exactly that
checkout. Use only its original root and compare the configuration
snapshot again during registration. Verification leaves a new row
unchecked. An old decision cannot cover another sibling, a changed
checkout or a forgotten registration. See
[ADR 0022](adr/0022-checkout-verification.md). The separate Fetch,
staging, filter and commit guards still apply.

Only verified new candidates start with selectable, unchecked rows.
Recheck each selected root, folder, Git identity, role and branch before
publishing up to 100 registrations together. Retry only remaining rows.
Keep earlier confirmed batches on cancellation. An absent result cannot
prove deletion. A search grants no tab, space, pin or Git write permission.
See [ADR 0018](adr/0018-repository-discovery.md) and
[ADR 0020](adr/0020-manager-usability.md).

### Local review checkpoints

A checkpoint grants no Git write, link, authentication or fetch permission.
It records the scope's complete tips and ancestors after explicit review,
including history outside the displayed page. Keep the record private
and separate from draft, cursor, activity and credential state. Check
the exact checkout, administrative directory, instance, checked-out
branch and selected history. Refuse to save if the reviewed snapshot
or the local record file has changed.

A removed ref, rewrite or unverifiable baseline cannot produce a verified
zero count. Report uncertainty separately. Do not automatically replace
an earlier checkpoint. The displayed result belongs to a local snapshot.
It cannot attest server state or the integrity of every blob. See the
[review decision](adr/0014-review-checkpoints.md).

### Local Commit Links

A link authorizes no Git write. The locator verifies the canonical root,
per-worktree Git directory, common-directory identity, local filesystem
instance, object type and full commit ID before allowing navigation. A
missing or rewritten endpoint keeps its saved identity. The user can
change a shortcut from the same commit in a verified sibling worktree.
Names, timestamps and subjects never create or repair links.

Keep `linked-work.json` private along with `session.json`. The separate link
file contains local paths, labels, identities, group names and full IDs.
It contains no patches or commit messages. An unreadable or unsupported
link store disables link editing without replacing the file. Concurrent
instances use the same session lock.

### Checkout generation and approvals

A repository instance distinguishes a different common Git directory at
the same path. A checkout generation additionally identifies the working
folder and its own Git directory. The same local branch and commit can
reappear at an old path after a linked worktree has been recreated.

- Require both the repository instance and the generation for new
  desktop stage, commit and Fetch approvals. Recheck them on the actual
  operation. Preserve the narrower checks of tracked and discovered
  folders. A catalog entry is never a write approval.
- Bind direct visits, individual registrations and scoped checkouts to
  the same generation used by family tracking. Revalidate later reads
  including Overview, history details and reference navigation. For HEAD
  paging, search and restoration, verify each registered source before
  reading and again after the batch. A matching Git cursor alone cannot
  reauthorize a discovery root or reviewed configuration. If an
  older draft lacks the generation, retain its message but require a new
  review of the files and target. Existing receipt verification does not
  authorize a new write.
- The local identity uses exact path bytes, filesystem device and inode
  and, when available, creation time. It cannot follow a move, prove
  ownership on another machine or lock out arbitrary external changes.

[Changes](adr/0026-changes.md) verifies one exact path against the
pinned checkout, its status and the requested comparison. Inspection
does not refresh a write plan. A later read can show a new version with
the same status codes. Require the existing independent review even if
the user just inspected the same file.

### Session storage and observed Git results

A failed session write cannot change the result of a Git operation.
Show the storage error until a successful save. Retry only storage and
guard exit while changes are pending. A recorded review is never approval.
Only a verified completed receipt and a matching original draft can
reconcile consumed choices. Preserve a newer message or selection.

After HEAD or branch drift, keep the original draft until an explicit
review. Recheck the same checkout generation and the proposed new HEAD
before writing a replacement draft. This clears file choices locally.
It does not stage, commit or move a reference.

### Desktop Selective Staging

Selecting draft paths, changing their version or opening a folder never
updates the index. **Review Stage** previews only paths set to Working.
[ADR 0004](adr/0004-selective-staging.md) describes the operation.

- Bind the private Stage request to the pinned repository instance. The
  common directory can be recreated at the same path with identical Git
  content. Reject missing or different instances, including during the
  locked plan rebuild. A previous Stage plan needs a fresh review.
- Inspect the exact pinned checkout, HEAD, branch, Git directory, working
  bytes and modes, current index and operation markers. Require distinct
  literal paths from Git status and a supported checkout.
- Compare two index trees in a private object directory. Reject any extra
  or missing path. Require a separate acknowledgement to replace a staged
  version. Refuse implicit unstaging.
- Rebuild the plan under the index lock. Hold a verification-only ref
  transaction while installing the reviewed index. Check the chosen files
  again immediately before replacement. No branch moves. Later edits stay
  in the working tree.
- Under the worktree Git directory, `super-git-stage/` retains the previous
  index and a receipt with the old and new index fingerprints. These local
  files can reveal private filenames. They are not automatically pruned.
  An interrupted install can leave `pending.json` and Git locks. Both
  desktop write actions refuse to proceed with a pending receipt.

If the result is uncertain, stop. Inspect the live index, named backup,
recorded checksums, HEAD and later Git activity. A matching checksum can
help identify which version is present. Never copy a backup over a newer
index or remove a lock without checking for active writers. There is no
automatic rollback. Aborted execution may leave unreferenced objects.

### Desktop Local Commit

The desktop commit helper has its own confirmation and plan.
[ADR 0003](adr/0003-local-commit.md) records the original decision. The reader, draft
editor, folder picker and log selection cannot commit anything on their own.

1. **Inspect.** Resolve the canonical checkout, common-directory family,
   per-worktree Git directory, local branch and full HEAD. Require a unique
   checkout of the branch, an ordinary self-contained index, no active
   operation or conflict and a configured identity.
2. **Preview.** Require all selected paths to be staged. Show exactly which
   versions will be committed, which stay staged and which working changes
   are excluded. Callers without an explicit selected scope must still match
   the entire index. A plan binds both identities, the exact draft, branch, parent, raw index
   hash, staged modes and object IDs, tracked changes, excluded path names
   and both rendered diffs. Untracked file contents are outside the plan.
   No file is staged. Reject partial or unreadable reviews.
3. **Confirm.** The user checks the work target, message and staged versions,
   acknowledges them and presses **Commit Locally**. The button cannot run
   twice from one review.
4. **Execute.** Reinspect before and under the index lock. Prepare the tree
   from a private index. For subsets, verify the full parent-to-candidate
   delta against the selected staged entries. Verify the object created by
   `commit-tree` before updating any ref.
   Only the named local ref can move. Recheck the target, reviewed state
   and parent while the ref transaction is prepared. After a positive
   response check HEAD and the raw index before recording success.

A successful checkout stores a receipt in its own Git directory under
`super-git-commits/<plan-id>.json`. There is no push or automatic undo.
Pre-publication failures can leave unreferenced Git objects. If the result
is uncertain, **do not retry**. The helper leaves `pending.json` in the same
directory and refuses further commits there. Check the named branch, HEAD
and reflog against the recorded parent and candidate. An interruption
before candidate creation can leave only the intent and parent. An
interrupted writer can also leave Git locks. Establish the outcome and
check for running Git processes before any manual recovery. The app never
clears another writer's lock or automatically rolls back a branch.

### Work Commit and interrupted operations

[Work Commit](adr/0006-work-commit.md) executes independently reviewed
single-checkout plans. The user must approve the exact target and staged
patch of each remaining checkout, then explicitly start execution. The
coordinator cannot stage files or widen a selection. It does not guarantee
atomicity across repositories.

The work journal distinguishes a verified failure before publication from
a missing or untrustworthy response. An executing entry found after restart
is uncertain. Approvals never survive a close, interruption or failed run.
Successful targets are ineligible for re-execution. A verified refusal
requires a fresh preview and confirmation. An uncertain target blocks the
queue. **Check Receipt** is read-only and requires all of the following.

- Matching canonical checkout, family, local instance, branch and tip.
- A completed receipt and matching binding for the plan and work UUID.
- A matching Git object with the recorded tree and sole original parent.
- No active locks, pending commit or incomplete staging record.

The adjacent `.binding` checksum detects a misplaced receipt in a trusted
environment. It does not authenticate a malicious host. A missing file,
changed branch or unverifiable object cannot establish success. Check the
branch, reflog and local records manually. Archiving an unresolved run after
manual inspection never changes Git or marks a target successful.

Verified successes link locally once two are available. Failure to save a
link must never trigger another Git commit. A link-only retry rechecks the
receipts. A changed group or branch may require manual linking.

### Work History and historical evidence

The local work list shows recorded outcomes. The read-only detail helper
verifies checkout identity, the full commit ID, reachability, object,
parent and tree. A work result additionally requires its completed receipt,
work binding, matching message and selected paths. Never silently fall back
to ordinary log inspection when a requested proof fails. A plain log detail
has no work receipt claim. Neither route can approve, execute or repair a
write.

Commands in the timeline are fixed labels with observed exit codes and
elapsed times. No raw commands are accepted from a journal. The UI cannot
repeat an event. Older records may have no command data. An untrusted local
host can change its own files. These records do not provide a tamper-proof
audit service.

### Offline space overview

Overview reads local worktrees and Git objects on demand. A remote-tracking
ref can be stale, replaced or absent. Its reflog reports local activity only.
Ahead and behind require a complete local comparison. Working status errors
and unsupported configurations must never become clean or zero counts.

The desktop log and overview readers disable optional locks, lazy fetching,
Git transport protocols, replacement refs, external filesystem monitors and
inherited trace destinations. Submodule entries, possible shared indexes,
incomplete responses and Git warnings keep status unavailable.

[Desktop conversion checks](adr/0021-desktop-filter-safety.md) apply to
working status, unstaged review and the disposable add. A system or global
driver may be installed. Verify the complete path set against the working
tree, index and HEAD before and after each comparison. Reject local drivers,
active filter rules even without a driver, ambiguous or unsupported sources
and incomplete evidence. Run each conversion-capable command with private
Git metadata and without external drivers. A changed proof invalidates the
result. A failed status must disable stage and commit review. Never suggest
deleting a filter to get around this check.

Use a trusted Git tool for filtered assets. These checks require trusted
local folders, executables and temporary storage. They do not change the
separate public CLI contracts.

An incoming patch requires the same checkout, branch, upstream ref and full
tips, and the selected ID must still belong to the bounded upstream-only
list. Neither a watch match nor an upstream inspection can verify a work
receipt, create a link, change the checkout or authorize a write.

### Read-only interest cues

Cue settings stay in the private session. A path preference belongs to a
repository family and its local instance. Verify commit membership and
checkout identity on both sides of a read. Compare repository-relative
paths as exact bytes or directory components. Ignore no failures when
deciding that a commit did not touch a path. Missing objects, unsupported
paths, truncated records, local parent overrides and shallow boundaries
can leave path evidence unverified. Other kinds of cue remain independent.

Cues do not hide rows, assert issue membership, assign importance or
publish links. Pressing Return still uses the ordinary verified detail
reader. Opening the patch can focus a matched file without excluding
other changes. See [the decision](adr/0012-interest-cues.md).

### Tauri Fetch review

A standard macOS Organizer checks HTTPS readiness through the isolated
reader. Resolve all Open Tabs from native workspace IDs and approved
checkout generations. Reject an outside local sender before a probe.
The webview gets group members, validated host names and local ref
observations. The standard binary cannot deserialize an execution request.

[Fetch Practice](../desktop/tauri/FETCH.md) has its own launcher, identity
and fresh private workspace. Bind the exact local bare path or the
disposable loopback endpoint, certificate and approved family to a
one-use review. Only a decision from the native primary owner can
authorize one group. Check the same inputs again, synchronize private
intent before dispatch and report only verified tracking updates. An
unconfirmed operation blocks additional transfers. A generated login
belongs only to the designated loopback test group. Never transfer a
login or approval to another group, profile or process invocation.

### Reviewed local fetch

**Review Fetch** refreshes local information for Open Tabs and starts
with no checked groups. A log selection, search, saved space, reference
or work target cannot narrow or expand the approval. Opening the review
neither contacts a remote server nor starts authentication. Only explicit
execution can start a transfer.

A single approval covers at most four worktrees across all selected groups.
Keep each family and remote together. Block an oversized group without
silently dropping members or splitting it into separate approvals.

The default overview never fetches. The local transport accepts only a
canonical local bare SHA-1 origin and a standard clone. Reject additional
or rewritten refspecs, includes, command settings, hooks, symbolic or
ambiguous targets, shared storage and in-progress operations. Do not pass
a configured URL or arbitrary arguments to a transport. Fetch from a
private projection into quarantine with file transport as the only allowed
protocol. No credential lookup, tag following, pruning, submodule recursion
or automatic maintenance is part of this operation.

Confirm the exact group and revalidate the review before publishing.
Guard every reviewed local branch and HEAD separately. Only approved
tracking refs can advance or be created. A verified pack can remain
unreferenced after a late refusal. No change to an index, working file,
local branch, HEAD reflog or FETCH_HEAD is permitted. Never replay or
roll back a completed group. A missing response stops the queue and leaves
an unconfirmed local record. Check the refs and start a new review.

Use trusted local filesystems. Mounts, host compromise and adversarial
filesystem swaps during system calls are outside this boundary. See the
[fetch decision](adr/0009-reviewed-space-fetch.md).

### Reviewed HTTPS fetch

Review binds the exact validated repository URL, trusted CA bytes, local
configuration, identities, branch tips and tracking scope before connection.
No network access is needed for preview. An optional Basic credential
belongs to one group and can be used on its GET and POST only. The default
is anonymous. Do not inherit Git credential helpers, Keychain logins, curl
configuration, proxies, cookies or netrc. Never print a credential, raw
network response or authentication header. A refusal requires a new review.

Ordinary HTTPS uses a system CA bundle and one pinned public IPv4 address.
Always verify the server certificate and hostname. The isolated test trust
can apply only to an explicitly bound loopback origin in a disposable
demo. Reject URL userinfo, redirects, unsupported schemes and unreviewed
changes. Revalidate before the POST and before publication. A failed or
unconfirmed request cannot authorize another network attempt.

Keep the verified object and ref checks from the local path. Use only
trusted servers and hosts. This trial cannot prevent remote logging or
guarantee erasure of all process memory. See the
[HTTPS decision and limits](adr/0010-reviewed-https-fetch.md).

### Incremental HTTPS disclosure

A local tracking ref can contain a private commit. Never enumerate local
branches or upload arbitrary IDs for negotiation. Only offer the exact
tips previously verified for every selected upstream of this local family,
instance, URL and trust binding. The private desktop profile, its salt and
the local user account are trusted. A caller cannot provide evidence in
a request. The approval includes the decision to disclose prior tips.

If any required record is absent at review, send no have lines. An exact
advertisement match can finish without a pack after checking local object
completeness. Otherwise a bounded full receive is required. Drift after
approval, a broken baseline, missing or unapproved ACKs and unverified
objects stop the operation. A failed incremental attempt never silently
retries. Verify individual pack IDs against the approved walk and reject
unreachable or extraneous objects before importing the received pack.

Local reconstruction is limited to a 512 MiB private non-delta pack and
index. The 64 MiB HTTPS response limit still applies. See
[ADR 0011](adr/0011-incremental-fetch.md) for coverage and limitations.

### Preview Produces A Contract

`preview` creates a plan with action kind, preconditions, state fingerprint,
resolved paths, risk metadata, and action-specific undo or recovery strategy.

The plan is not a shell script. Documentation fields such as
`reference_commands` must not be executed directly.

### Execute Revalidates

`execute` must re-check the plan before writing:

- schema version
- plan hash
- supported action kind
- supported options
- repository root
- operation state
- fingerprint
- resolved pathset

Git commands are rebuilt from internal allowlists, not copied from the plan.

### Undo Requires Provenance

`undo` treats token input as untrusted.

For the current `stage_changes` action, undo is index-only:

- validate token schema
- validate repository identity
- validate snapshot path
- validate snapshot checksum
- validate local undo registry record created by `execute`
- validate current index checksum
- restore the pre-execute index snapshot only if the current index still matches
  the execute result

`undo` does not edit working-tree files.

The CLI create preview identifies the source by repository paths and
resolved ref. It does not bind the source directory's filesystem instance.
Creation execution is intentionally disabled on non-Unix platforms until
the new checkout generation can be verified there.

For new worktree creation, record the actual checkout generation in
both the result token and the local execution record. Reject old proofs
without this binding. Claim a completed record exclusively, persist
`undo_intent` before removal and mark the record `undone` without a
reusable token on success. An interrupted claim or a partial failure
requires inspection of the recorded path, Git list and branch before
any further action. Never repeat the removal automatically.

Worktree removal and undo of creation require an independent index
flag check. A clean status can hide local edits. Reject assume-unchanged
entries, skip-worktree entries present on disk and indeterminate flags
or paths. A provably absent sparse path is allowed. Recheck before
removing the checkout. A competing external writer can still race Git.

For the current `worktree_create` action, undo is removal-only for the linked
worktree created by `super-git`:

- validate token schema
- validate repository family identity
- validate the local execution record under the Git common directory
- require a completed execution record whose undo token matches the provided
  token
- require the target to still be a linked, unlocked, non-prunable worktree
- require the target HEAD/ref to match the execute record
- require no in-progress Git operation and a clean target working tree,
  including ignored files
- remove the linked worktree with `git worktree remove` without `--force`
- remove a parent directory created by `super-git` only if it is empty

`worktree_create` undo does not delete branch refs, remote refs, commits,
history, dirty files, untracked files, ignored files, locked worktrees, or main
worktrees.

## Current Write Boundary

The public CLI has four Git write actions.

```text
stage_changes
worktree_create
worktree_remove
history_edit
```

The `predict` verbs (`predict merge`, `predict rebase`) are deliberately
outside this boundary: they are reads with no plan, no execute, and no undo,
and they never perform automatic conflict resolution. Their
`git merge-tree --write-tree` backend touches no refs, index, working-tree,
or config state, though it may write unreferenced, gc-collectable objects
into the object database (`predict rebase` additionally wraps each clean
step's tree in an unreferenced synthetic commit) — the safety docs state
that nuance instead of claiming an unqualified "read-only".

`stage_changes` stages the unstaged/untracked pathset captured by `preview`,
but only after `execute` confirms that the pathset and fingerprint still match.

`worktree_create` creates one linked worktree from an executable
`super-git.plan.v0.2`, but only after `execute` revalidates plan hash, source
ref, ref-policy consistency, repository family identity, family snapshot, branch
occupancy, target path safety, and post-create HEAD/ref state. It writes a local
execution record before Git may mutate worktree metadata.

`worktree_remove` removes one existing linked worktree from a confirmed
`super-git.plan.v0.3`, but only after `execute` validates a separate
`super-git.confirmation.v0.1` artifact, revalidates the target immediately
before deletion, writes an execution record, and confirms the command is not
being run from inside the target worktree. It is destructive and does not
return an automatic undo token.

`history_edit` rewrites the `base..HEAD` range of the current branch from a
`super-git.plan.v0.5` built out of declarative
`pick`/`reword`/`squash`/`fixup`/`drop` instructions, plus reorder by changing
the instruction list order. Execute re-derives a fresh plan from the live
repository and requires its plan id to match (so author identity, messages, the
instruction order, and embedded replay predictions cannot be forged through a
tampered plan), rebuilds the commits with `git commit-tree` while preserving
each original author, writes an intent record, then moves the branch ref with a
compare-and-swap against the pre-execute tip. A post-verify check proves the
final tree is exactly the expected one; any failure after the ref moved but
before working-tree synchronization starts rolls the branch back. Published
ranges are `preview_only` and require a separate
`super-git.confirmation.v0.1` artifact with a typed phrase.

The tree-preserving ops (`pick`/`reword`/`squash`/`fixup`) and clean reorder
keep the final tree identical to the pre-execute tree and never touch the
working tree or index. Reorder still uses the Stage 7 replay predictor as a
guard: predicted conflicts, predicted final-tree changes, and v0 empty replay
steps block before execute. A clean reorder is ref-only and uses the normal
`restore_branch_tip_snapshot` undo token.

`drop` is the one tree-changing op and is gated harder, regardless of published
state: the preview embeds a kept-commit replay prediction that is plan_id-bound,
a predicted conflict blocks the plan, and a clean prediction still always
requires the confirmation artifact with the typed phrase
`drop <N> commit(s) from <branch_ref> at <tip> for plan <short-plan-id>`.
History editing and its undo require the exact local worktree, Git
directory and generation, a direct HEAD pointing to the approved
`refs/heads/` branch, and a direct branch with a single checkout.
Reject missing legacy identity fields, symbolic chains, tags and
ambiguous occupancy before moving a ref. Recheck the target under
the prepared ref transaction. This cannot lock every external worktree
against concurrent changes.

Drop execute requires a clean
working tree (untracked counts as dirty), and because
ignored files are invisible to that status-based gate while
`read-tree -u --reset` would silently overwrite an ignored file on a path
the new tip tracks, it additionally hard-blocks ignored-path collisions
(exact match or file/directory squatting, field `ignored_path_collision`)
before the ref moves. Compare the materialized paths on the actual
filesystem too. Case or Unicode aliases can refer to the same ignored
file even when the Git path bytes differ. Refuse ambiguous paths and
unsupported filesystem checks. Non-colliding ignored files such as
build output stay allowed. On non-Unix platforms, refuse drop and
its worktree-restoring undo until equivalent checks are available.
For both drop and its undo, recheck collisions, ordinary edits and
untracked paths after replay or preparation and again before file
synchronization. Compare the index with the **source** commit even after
the branch moves. The destination can legitimately differ from the
original index. A late change can still race the last check. If the ref
has moved, preserve any local work and compare both recorded tips with
the actual ref, index and files before attempting manual recovery.
A failed replay may leave unreferenced objects.

Execution verifies the rebuilt tip's tree against the prediction's
`final_tree` oracle before the ref moves, and after the CAS ref move
synchronizes the index and working tree to the new tip with
`git read-tree -u --reset` (no hooks, no ref writes, sparse cones
respected). A failure after the ref moved but in or after that sync is
not called a rollback: it surfaces as `execute_partial_failure` with the
observed ref tip, sync progress, and a `safe_next` hint, and the execution
record stays in `intent` state so undo and re-execute both fail closed.

Undo restores the pre-execute branch tip from the execution record, again via
compare-and-swap, and refuses if the branch has advanced since execute. For
tree-preserving edits it moves only the branch pointer: the working tree and
index are untouched. Drop executions record the undo kind
`restore_branch_tip_and_worktree`, the symmetric inverse of drop execute:
before any write it requires a clean working tree (untracked counts as dirty)
and blocks ignored-path collisions against the pre-execute tip (the exact
mirror of the execute-side gate — the user may have created a new ignored
file where the dropped commit's path is about to revive), then restores the
ref and synchronizes the index and working tree back to the pre-execute tip.
A sync failure after the ref was restored is reported honestly as
`undo_partial_failure`, never as a rollback. Older binaries refuse the kind
with `unsupported_undo_kind` instead of half-restoring the ref without the
working tree, and the record's embedded token must match exactly, so a
token downgraded to the ref-only kind is refused rather than skipping the
working-tree restore.

A successful undo consumes the execution record: the replay guard exists to
prevent applying the same effect twice, and once the effect is reverted the
identical plan (plan ids are state-based) must be executable again instead of
being locked out of the branch forever. Local undo cannot un-publish history
that was already pushed, and dropped commits' objects may remain in the
object database — drop changes what the branch points at, not what exists.

Future actions must earn their way into the allowlist with tests and docs.

Global config and repository-registry writes are separate from Git repository
writes. For example, `repo forget` edits only `super-git`'s config registry and
must not delete repository directories, worktrees, bare Git directories, `.git`,
or working-tree files. Ambiguous `repo forget` selectors fail before writing,
including cross-kind matches such as one repository id and another repository
name. Because saved repositories become preview input for later worktree
actions, `config validate` treats malformed registry entries as invalid instead
of silently accepting arbitrary ids or relative paths.

Worktree creation is implemented as a typed Git write family, not a raw
`git worktree add` wrapper. The preview contract is documented in
`docs/internal/plans/2026-06-07-c6-0-worktree-create-preview-contract.md`.
`preview worktree-create` is read-only, does not use `--force` or
`--guess-remote`, does not imply remote branch tracking, and hard-blocks a
branch that is already checked out in another worktree. Target paths are
resolved from config during preview and frozen into `super-git.plan.v0.2`;
execute must not re-expand config templates as trusted authority. `execute`
supports executable `worktree_create` plans only after revalidating the plan
hash, source ref, repository family, branch occupancy, target path, and
post-create HEAD/ref state. Reference commands remain documentation-only.

Worktree create undo is intentionally narrow: remove the clean linked worktree
created by `super-git` when local provenance and state checks still match. It
does not delete branch refs, remote refs, commits, or user-created files.

## Destructive Preview Boundary

`worktree_remove` preview is the first destructive preview boundary.

The guiding rule is:

```text
Worktree remove is not an undoable action; it is a previewable destructive action.
```

This means removal must not copy the `worktree_create` undo model. Removing an
existing linked worktree deletes a filesystem tree and Git worktree metadata.
`super-git` cannot promise to recreate untracked files, ignored files, local
build outputs, editor state, or process state after deletion.

The first `worktree_remove` slice established the preview boundary:

- exact absolute linked-worktree path only
- read-only target scan
- no `--current`
- no `--force`
- no branch, remote-ref, commit, or history deletion
- hard blocks for main, bare-primary, current, detached, staged, unstaged,
  untracked, ignored, conflicted, locked, prunable, in-progress, and submodule
  targets
- running editors, terminals, development servers, and file watchers are not
  detected and must be reported as a limitation
- `reference_commands` stay documentation-only
- `undo_strategy.kind` is `not_available`
- `recovery_hints` are advisory, not a reversibility guarantee

The removal plan includes `target.generation` in the plan ID. Verify the
reciprocal Git pointers and the working and private Git directories before
and after inspecting state. Check that generation on both sides of the
intent record. Require a fresh preview and confirmation for older plans
without this evidence. A process can still race the final Git command.

Worktree removal execute requires a separate `super-git.confirmation.v0.1`
artifact. That artifact is explicit authorization, not execution permission by
itself: execute still re-parses and re-hashes the plan, matches the confirmation
to the plan and target identity, revalidates the full target state immediately
before deletion, writes an intent record, then calls `git worktree remove`
without `--force`.

Successful worktree removal results do not return an `undo_token`. The local
execution record states `automatic_undo_available: false` so downstream agents
cannot accidentally treat the destructive action as reversible.

`worktree_remove` is not the only confirmation-gated action: a `history_edit`
plan over a published range — and every `drop` plan, regardless of published
state — also requires a `super-git.confirmation.v0.1` artifact. The difference
is reversibility — a confirmed history edit still returns an undo token (restore
the branch tip, and for `drop` the working tree), while a confirmed worktree
removal never does.

The confirmation contract is documented in
`docs/internal/plans/2026-06-07-c7-c-worktree-remove-confirmation-contract.md`.

## Risk Vocabulary

The project is converging on a two-axis risk model:

- severity: how much damage a wrong action can cause
- reversibility: how confidently the action can be undone

The current implementation already separates read-only inspect data, preview
plans, guarded execute, and registry-backed undo. `history_edit` exercises both
axes: an unpublished tree-preserving range, including clean reorder, is medium
severity and `reversible_if_unchanged` with no human confirmation, while a
published range or any `drop` is high severity, still
`reversible_if_unchanged` locally, and requires explicit human confirmation —
for a published range because local undo cannot un-publish remote history, and
for `drop` because it changes the final tree and synchronizes the working tree.
Future work will expand this into
richer warnings and human-confirmation rules for high-risk actions.

## Untrusted Repositories

`super-git` wraps the system `git`, so it inherits Git's standard code-execution
behavior when pointed at a repository whose configuration or hooks are
attacker-controlled. The ambient-environment vectors (`GIT_CONFIG_*`,
`GIT_NAMESPACE`, object-directory and external-diff variables) are scrubbed
before every `git` invocation, but a repository's own `.git/config` and hooks
are part of the repository under inspection.

- **Read commands** (`inspect [path]`, `status [path]`, `wt list [path]`,
  `repo add/save <path>`) accept arbitrary paths. They run `git` with
  `core.fsmonitor=false`, `core.untrackedCache=false` and
  `GIT_OPTIONAL_LOCKS=0`. Use a supported modern Git. Old Git versions can
  treat even the word `false` as a hook path.
- **Write commands** run against the repository the plan is bound to, not an
  arbitrary path. They keep standard Git behavior: in particular,
  `worktree add` fires the repository's `post-checkout` hook. Running a write
  action implies you trust that repository.

Treat inspecting or registering a repository you do not control as carrying the
same risk as running `git status` / `git worktree add` in it yourself.

## Experimental Windows read-only adapter

On local fixed NTFS volumes, the desktop history and revision Files readers
can bind a checkout to the volume ID, opened directory file ID and creation
time. Canonical names come from opened handles, not a lowercased path or
a removed namespace prefix. Every ancestor is checked for reparse points;
UNC/device paths and redirected or uncertain metadata are refused.
Direct catalog verification requires standard reciprocal linked-worktree
records and a supported configuration. All family HEADs and optional lock
markers must pass bounded, regular, opened-handle checks before Git lists
worktrees. Families with missing or uncertain
linked records, or more than 100 linked administrative entries, are not
supported in this initial slice.

This is intentionally read-only. A Windows browsing identity is not a
write-approval identity. Working status, selective staging, commit,
history edit, fetch and verified worktree execution remain subject to
their existing platform-specific refusals. Windows scoped registration
from a parent and persistent family tracking remain unavailable.

On Windows, ordinary Organizer uses Add Folder for registration. Restrict
marker search and direct review of its results to the Manager Practice
example root. Check ancestor markers to reject a nested root. Never
follow a gitfile to its target or invoke Git during that search. Keep
the native witnesses out of the renderer. A continuation revalidates
the walk and rotates the five-minute search token.

Direct review consumes that token before a native prompt which defaults
to No. Show the exact checkout and explain the linked family lookup.
Check the primary window, session, generations and deadline again
before dispatch and publication. Only the native Yes
permits one fresh direct preview. Reject linked paths outside the
approved example root even after confirmation.
A separate choice of exact members and a fresh family check are required
to register anything. Cancellation, expiry or a failed check requires
a new search. Never convert search metadata into a checkout grant.

The handle walk verifies an observed identity, not a filesystem transaction.
Git still reads the explicitly selected trusted repository; this adapter is
not an adversarial filesystem sandbox and does not establish a general
Windows mutation lock. External editors or metadata rewrites can race a
read; checks before and after reject observed drift. No protection against
every concurrent ABA replacement is claimed.
