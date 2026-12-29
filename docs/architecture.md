# super-git Architecture

The Rust core serves a JSON-first CLI, the AppKit desktop and the
[Tauri log](adr/0028-tauri-log.md). The AppKit desktop has separate entrypoints for read-only history, selective staging
and a reviewed local commit. The public CLI commands keep their existing contracts.

## Read-only Tauri application

`desktop/tauri` owns its Cargo workspace, dependency locks and embedded
TypeScript assets. Its launcher chooses a standalone root or three
fixed Practice roots. The native process retains the grant. Only an
isolated, short-lived child calls the core catalog and reference readers.
The native window session handles cancellations, snapshot-bound tickets
and page seams. The webview draws visible rows, tracks selection by
commit ID and keeps a temporary reading position. It has no write adapter,
path input or connection to the AppKit session store. See the
[build and verification guide](../desktop/tauri/README.md).

### Primary HEAD in isolation

[Primary Refs](../desktop/tauri/PRIMARY-LOGS.md) uses a separate
macOS role. Rust binds a v3 approval to the exact local branch, physical
loose and packed records, checkout identity and opaque sibling markers.
Only private workers verify objects, peel tag IDs and walk the approved
tip. The native owner rechecks the original manifest around each page.
A small log can use a memory index. The larger generated example has
a one-use offer for repeated private reads. Registration, offer and
page tickets are distinct. Neither mode can supply a Workspace member.

In the standard macOS Organizer, [Read Main Only](../desktop/tauri/README.md#read-main-only-on-macos)
shares these object, cursor, expiry and display contracts. A separate
typed action on the existing Manager channel owns a single-use native
session. A folder and approval come only from the launcher. An isolated
main reader supplies a complete count, index or checked page and fresh
manifest evidence. The Manager publishes under its generation fence.
Save the optional main_record in the same atomic profile transaction as
other local metadata. It stores display fields and fingerprints, never
a Workspace member, log rows, an object copy or a reusable approval.
The example profiles and the private process protocols remain distinct.

### Branch and worktree experiment

[Branch Practice](../desktop/tauri/branch-practice/README.md) has its own
macOS Tauri build. Both branch trials opt into the core branch reader.
Before creating its window it binds a fixed example to its scoped family,
checks branch tips in batches and pairs them with verified worktree
records. The renderer receives an immutable snapshot. Its only other
command reports the hidden interaction check as a boolean.

The [Manager integration](../desktop/tauri/MANAGER-BRANCHES.md) reuses
the standalone table's search and sort model and the core's batch reader.
An opt-in primary window keeps a separate inspector generation and one
short-lived ticket. The host resolves a base from a previously verified
row and checks layout and family membership again before publication.

### Synthetic Changes inspection

[Changes Practice](../desktop/tauri/changes-practice/README.md) has an
independent Tauri manifest, dependency lock and three-command interface.
A fixed local launcher generates a standalone Git family of one. The
reader pairs verified loose objects, a self-contained index and regular
working bytes in memory. It shares the core change and side types, index
validator, Windows path identity and private ACL checks. No worker launches
Git to compute a displayed change. Only the independent test oracle uses
a local Git executable.

[Work Changes Practice](../desktop/tauri/WORK-CHANGES.md) is an opt-in
Organizer role. It uses the sealed sample reader for checkout metadata,
a verified single-commit history and both sides of a change. It reuses the
normal workspace store, navigation, pinned drafts and Changes pane.
Its separate capability set excludes discovery and Git execution.

### Tauri Organizer

[ADR 0029](adr/0029-tauri-workspace.md) adds a primary-window catalog.
A trusted launcher supplies folder choices to the native host over
a fixed protocol. The native profile owns exact checkouts and root
proofs. A proposal can grant only reviewed rows. The web UI can arrange
saved IDs and switch the viewing scope. A saved position is restored
only after matching the full SHA in a freshly verified history.

The macOS [closed profile copy](../desktop/tauri/README.md#copy-a-closed-appkit-profile-on-this-mac)
runs at launch before any webview is created. The trusted local launcher
supplies an explicit source and a private Organizer base. Rust locks
the original, parses a bounded in-memory copy and verifies the entire
direct family using the existing isolated readers. A second confirmation
precedes revalidation. Fresh workspace records, space IDs and draft
versions go through the normal store. The host reopens and compares
the saved state before publishing the directory with an exclusive rename.
The ordinary Organizer can reopen it by ID. The host keeps that ID in
the native state through ordinary edits and checks the locked document
against the directory before returning a model. No renderer import API exists.

### Tauri inspection

The revision dialog obtains a grant from a verified log page, then uses
short-lived native handles for tree entries and parent comparisons. The
committed snapshot never falls back to the working filesystem. A separate
worker operation checks the pinned synthetic sample for the Changes pane.
The regular primary macOS Organizer uses a dedicated worktree reader
only after a Changes request. The ordinary worktree reader requires
a known Apple Git installation. It validates the checkout and its local
volume, then checks system and user settings before granting that read.
The shared Rust desktop index reader verifies a bounded, no-follow
snapshot, checks its format-specific trailer and preserves its timestamp
in a private copy. The same captured bytes supply the proof and the copy. Working reads,
cached previews and path checks must not reopen an externally replaced
index. Git operations that explicitly install a new index keep their
separate transaction and authorization requirements. It accepts a registered member
from the host, never a folder request, plan or preview. It shares the
[conversion guard](adr/0021-desktop-filter-safety.md) and
[per-side diff reader](adr/0026-changes.md) with AppKit.
For [committed Blame](../desktop/tauri/BLAME-INTEGRATION.md), the same
revision worker resolves the current blob and optional line bounds.
On main checkouts in Practice, that viewer can also [trace a range](../desktop/tauri/RANGE-TRACE-PREWORK.md).
It requires explicit inclusive bounds and verifies the entire committed text
against the preview before showing changes. Origin and trace IDs are display
data only. The native window has independent cancellation generations for the log,
revision inspection and working comparisons. A staged set uses one
cancellable worktree reader for its ordered patches. The host resolves
the saved draft after checking the original revision. The worker never
receives its text. Verify the current authority
again before publishing results. These operations do not invoke a writer.

The [working set](../desktop/tauri/README.md#review-working-versions-before-staging)
uses the same Changes worker and cancellation lane. The native host
checks the profile and listed positions before dispatch and publication.
The worker reads selected M and MM files together, holding the original
file identities and checking the index, status and contents again.
The renderer labels replacements and derives exclusions from the same
list. Only a synthetic test compares these observations to Writer Lab's
private Stage plan. The ordinary path cannot invoke that planner.

The [single-commit list](../desktop/tauri/README.md#follow-one-commit)
takes a row on the current native page through the existing revision
command. A lower-panel generation shares the window worker budget with
Details but has no viewer ticket. It checks the approved source, snapshot,
layout and page before publishing. A raw first-parent comparison produces
only path and status. Table explicitly asks for Details, then matches the
ordered paths, parents and commit against the list digest. The webview
counts only validated ordinary-file hunks. A floating Details viewer
owns its own ticket and can retain its snapshot while the list advances.

The [native statistics Table](../desktop/tauri/README.md#compare-changed-files-in-one-commit)
uses a separate read inspector in the primary macOS Manager Practice
window. The original Details ticket identifies the selected page and row.
The native host matches raw Git path bytes against the first-parent patch
before exposing section indexes. A comparison with any other parent
returns a table without jump targets. Tree and List use the existing
Details response without starting this worker.

### Committed diff presentation

The standard primary [patch reader](../desktop/tauri/README.md#read-a-unified-diff)
can project the same verified unified patch into two columns. Each visual
row refers to the original parsed indexes. Consecutive removals and
additions align by position, with separate placeholders for missing sides.
Context, hunk headers and file boundaries terminate a run. A missing
newline note belongs to the preceding side. The projection never infers
path relationships or computes line similarity.

Split DOM nodes are created on the first request for that view. The
original text stays in a separate element. Hunk navigation and file
jumps use the same source indexes. An explicit jump replaces the previous
scroll anchor even if the scroll surface was already at its limit.
Changing a parent replaces that reader and starts in Unified again.

### Tauri committed patch export

Only the primary macOS Manager Practice window can prepare an export
preview or save a patch from an example checkout.
Details retains the originating page ticket and row. A separate inspector
resolves the parent ordinal, prepares exact bytes through a short-lived
worker and keeps them native. The webview has a bounded preview and an
opaque single-use ticket. A small system AppKit panel returns a destination
only to the host. No general filesystem plugin is installed. The host
rechecks the grant and regenerates the patch after the panel returns.
The no-overwrite publisher never receives a Git command. See the
[trial and verification steps](../desktop/tauri/README.md#save-one-committed-patch-on-macos).

### Selected commit comparison

The standard [selected-commit view](../desktop/tauri/README.md#compare-selected-commits)
reuses the existing revision channel. A list carries native page tickets
and offsets within those pages. A comparison carries only an opaque list
ticket and a numbered row. The live and pinned views have independent
generations under the same window budget. Only an explicit file action
starts a patch comparison. Single-row and multi-row requests are distinct.

The worker groups selected rows by exact page, inspects each original
commit and all ordered parents and repeats the page checks. Two adjacent
selected pages can share a 200-row observation plus one excluded witness.
Each ID must still belong to its own 100-row slice. A partial last page
is valid. The 8 MiB log-output budget is shared, so a pair of unusually
large pages may be refused together. The public cursor stays at 100 rows.
No observation or approval is reused across requests.

The optional macOS [changed-file view](../desktop/tauri/README.md#selected-files-in-macos-practice)
uses the log inspector's window-local concurrency budget. The host freezes
source-local page positions and the worker verifies the union of first-parent
changes. The webview sees numbered paths and display labels. Only the
worker handles raw Git path tokens. A second read validates the original
selection before producing either a contiguous comparison or separate
selected edges. Combined HEADs has distinct source walks without these
page grants and remains outside this route.

The live list waits 140 ms after a selection change before requesting
paths. It owns a separate inspector and snapshot from the modeless viewer.
The viewer can stay pinned while the list advances. No file diff is
requested by the list until a file is activated. An additional single-row
Table request in Manager Practice verifies the original report digest and
joins statistics using matching raw paths and reciprocal rename endpoints.
Counts never originate from a decoded filename or a renderer-supplied SHA.

### Local presentation and messages

The primary Organizer serializes layout changes and reading hints without
advancing catalog revisions. A fixed column vocabulary and bounded widths
exclude free-form preference data. A separate native message request
checks the pin before and after a fresh metadata read. The UI sends an
edit token and text. A draft is keyed by member generation and local
repository identity, independent of the visible tabs and their order.

### Local history investigations

The Tauri Combined HEADs tab holds two independent HEAD walks and validates
both responses before publishing the pair. The primary Organizer supplies
the current viewing checkout and the pinned work target. The display
keeps one occurrence per source and full object ID, even for shared
ancestry. A source filter never grants a read. The same window can resume
the loaded pair until a new log, layout change or canceled read retires it.
The primary Organizer retains
the full page coordinates and current grants for explicit Linked Work
membership. Jumps persist the resolved checkout and exact reading hint
in one profile update. A group cannot grant access to a checkout.
A malformed link index is unavailable independently of draft text.

Text cues use the current rows. The macOS Organizer resolves each path
request to a native page and ordered SHA list. Checkpoints require a
separate one-use review, fresh comparison and acknowledged local save.
These operations have separate cancellation generations. No selection
is a mutation approval.

### Commit bookmarks

The standard primary Organizer exposes one typed, profile-only bookmark
command. Save, Visit and Retention pass a native page ticket and row.
Visit, Retention and Remove identify the saved record by opaque ID.
Changes and visits require an independent bookmark revision. The host
checks active layout and window generation around the existing bounded
Linked Work **row** inspection. Visiting can move to a verified loaded
row. Editing the period cannot navigate. List and Remove need no Git read.

The optional section records a checksum, the observed UTC floor, opaque
IDs, exact scope, checkout branch, full SHA, grant binding digest and
timestamps. Version 1 retains its original serialization and 24-hour rule
until an explicit period or preference edit. Version 2 records the default
and each mark's independent period. An omitted per-record duration means
24 hours in either version. Only an explicit indefinite period can pair
with a null expiry. The native host computes every finite deadline.

One locked profile replacement commits an edit and its optional default
change together. Existing marks never inherit a changed default. A malformed
section blocks bookmark operations independently of saved messages.
Bookmark changes leave the layout revision and reading hints alone.
An explicit successful visit uses ordinary single-row selection and its
usual reading hint.

### Draft references

The existing primary bookmark channel also accepts explicit draft pin
requests. The two lists share the clock and the private profile transaction.
Version 3 adds a separate pin revision and a bounded list of references.
Ordinary bookmark defaults and revisions do not change on pin operations.
Versions 1 and 2 keep their previous encodings until the first pin.

A renderer supplies an existing page ticket, row number and the editor
token from a fresh draft preview. Target slot and layout revision are
equality checks against the current native pin. The host checks the
loaded row and separately reads the pinned member's metadata, with
the same Organizer-to-window lock order around both worker calls.
An explicit attachment creates a per-draft UUID in the same atomic
replacement as its first reference. The original edit token excludes
this ID, so attaching cannot change the message editor revision. Ordinary
edits retain the UUID. Discard and changed-basis restore end that association.

The draft editor reads a temporary list on request and compares the saved
draft token before and after that read. It never replaces the message with
a refreshed copy. The editor cannot navigate to a source. The separate
list can locate a currently loaded source only after another live check.

### Reference positions and tab comparisons

The primary Organizer retains at most 32 recent scope hints per granted
checkout. A renderer can select a loaded full ref name. The host resolves
the saved offset internally and the viewer accepts only the same commit
ID. This does not change the work target or another ref position.

The primary standard Organizer can display a table of registered
worktree HEADs without a new worker operation. The existing single-member
catalog check projects its branch and full HEAD into a transient display
field. Initial registration, tracking changes and unchecked startup records
carry no such evidence. A successful opening in Work supplies its original
page only after generation checks, including a distant restore. A refreshed
row supersedes the previous observation. Reordering alone cannot replay
older native labels.

The table retains at most one observation per catalog slot. A title and
committer timestamp require a loaded row at that exact full ID or a direct
local branch tip with the same name and ID from an open log in the same
registered family instance. Only metadata relevant to registered members
is retained. A subject over 1,024 UTF-16 units is omitted. This cache
contains no page tickets and is never written to the profile.

The macOS tab comparison reads only current Open Tabs, one local history
per request. Bind each request to the current profile revision, reject
unknown extra metadata and recheck the registration before publishing.
The working reader and network are outside this capability.

### Sealed example reviews

The primary macOS Organizer can request a reviewed staged subset or
a proposed index for the fixed Manager Practice sample. Both use the
existing Rust preview contract. File indices are resolved against fresh
status rows. The launcher checks its original example fingerprint,
the worker verifies index and file evidence, and the host compares the
pinned identity and saved draft again before publication. A preview
operation cannot execute its plan.

The optional macOS [Writer Lab](../desktop/tauri/WRITER-LAB.md)
separates read-only input validation in `writer/preflight.rs` from
authorization in `writer/plan.rs`. A native observation binds a profile
generation, pinned checkout, draft revision, verified settings and status
snapshot. Only the lab's independent grant can create an intent and ask
for confirmation. The ordinary application has no route to that planner
or executor.

For [generated pairs](../desktop/tauri/WRITER-LAB.md#staging-across-profiles),
the native profile enrollment fixes one Atlas checkout for both owners.
The epoch stays in the native review. After consent, the writer compares
the seal again and keeps the reservation through local journal publication
and shared settlement. A peer checks its own journal against the shared
chain without opening the owner's journal. The original pair remains
test-only for installation. Stage Practice has a distinct sealed grant,
fixed checkouts and a native sheet on the requesting window. Its initial
peer registration retains the shared lock. Replacement requires a second
decision after revalidation. Hidden packaged checks always cancel.

### Writer Lab history

The optional Writer Lab reads its existing version 1 journal in newest-first
pages of 50. A native ticket binds the window, page coordinates and verified
seal. Opening one row checks the entire journal, derives its original
registration and requests a read-only proof through the bounded worker.
The history inspector owns a cancellation generation independent of the
writer's one-use decision. No recovery or execution token is returned.

The modern historical commit reader requires an exact checkout generation
and a v2 binding for the attempt. Unlike reconciliation it permits a later
tip when the original commit is still reachable. The host checks the
restricted loose object store before and after the worker. The UI exposes
the committed message and patch only for a verified commit. For older
staging it checks the live index and its installation receipt separately.
See [Work History](../desktop/tauri/WRITER-LAB.md#work-history) for the
scope of the recorded metadata.

### Family observation in Tauri

A primary macOS Organizer can record a bounded set of direct parent
identities for a registered main checkout. A five-minute, single-use
native proposal is bound to the exact layout revision. A second
inspection must reproduce the reviewed family before the profile
transaction can save the rule. A later explicit recheck compares only
within those parent folders. It does not publish new grants. Forget
revokes tracking for every affected family. Discovery-only and Windows
checkouts have no tracking permission.

## Trial entry point

The native [profile chooser](adr/0015-unified-trial.md) runs before session
loading. It selects one profile per process. The shell launcher resolves the
same bundle while preserving the caller's working directory. Example setup
runs in a separate process using only packaged Python modules, system tools
and the app's own Git helpers. The shell walkthroughs and test scripts share
its external path resolver. Build products can remain inside the checkout.
The app never locates a repository by scanning the example data directory.

The large-history practice launcher creates a separate catalog from
verified identities. Setup-only Git options stay on the generating command.
Each checkout must pass both direct catalog inspection and an exact-root
metadata read before the session is created. Opening Manager first cannot
turn an unvisited tab into a path-only placeholder. A failed shortcut
with no Git directory is unavailable. It cannot authorize a lookup as a
new folder. The separate workspace launcher starts with no demo scope
and uses its own state directory.

## Layers

### Core Library

`super-git-core` owns Git command execution, repository validation, config
storage, status/worktree parsing, repository inspection, preview plan creation,
execute validation, and undo validation.

The core library is independent of terminal and desktop rendering. It also
owns the paged HEAD and reference readers in `git::log`.

### CLI

`super-git-cli` provides the `super-git` binary. Its public command set stays
independent of the private desktop reader.

Output is JSON-first. Success uses `{ ok, data }`; failure uses `{ ok, error }`.
`--human` switches to terminal-friendly rendering.

Current commands:

- `super-git doctor`
- `super-git config path`
- `super-git config show`
- `super-git config validate`
- `super-git config set-worktree-template [options]`
- `super-git repo save [path]`
- `super-git repo add <path>`
- `super-git repo list`
- `super-git repo forget <id-or-name-or-path>`
- `super-git status [path]`
- `super-git inspect [path]`
- `super-git preview stage-changes`
- `super-git preview worktree-create --ref <ref> [--repo <id-or-name-or-path>]`
- `super-git preview worktree-remove --worktree <absolute-linked-worktree-path>`
- `super-git preview history-edit --base <ref> [--instructions <file|->]`
- `super-git predict merge --theirs <rev> [--ours <rev>]`
- `super-git predict rebase --base <rev> --onto <rev>`
- `super-git execute --plan <file|-> [--confirmation <file|->]`
- `super-git undo --token <file|->`
- `super-git wt list [path]`

### Desktop UI

The [macOS prototype](desktop.md) uses AppKit and a bundled Rust reader.
A background request sends JSON over stdin and receives one response. A
generation counter discards stale replies when the user switches quickly.
The reader is a Cargo example to keep the existing CLI entrypoint unchanged.

The reader resolves the root, family ID and per-worktree Git directory. It
walks the current tip in topological order and returns 100 commits plus a
continuation when another row exists. The next request checks the tip before
applying an offset. The UI carries pending parent IDs across page boundaries.
A saved selection outside the first page triggers a reachability check.
Nearby rows keep the original list context. Distant selections use the
same bounded lookup as a jump. The history-edit survey cap is independent.

The optional status request reads NUL-delimited porcelain v1 from the pinned
worktree, even when the log shows another root. Both status columns and rename
sources survive the JSON boundary. An unavailable status is distinct from
an empty list. The editor saves its own path choices and message per family,
canonical root and worktree Git directory. A sibling lock protects atomic
session saves against a second app instance.

Shared Git reads and private stage and commit commands set both
`core.fsmonitor` and `core.untrackedCache` to false and suppress optional
locks. The fixed-path discovery, Fetch receiver and ref publication builders
use the same pair of command-line overrides. The required index and ref
locks for confirmed writes remain in force. Stage and commit policy checks
read scoped declarations before the two forced values so that an external
monitor cannot masquerade as an ordinary preference. Public CLI writes
retain their existing behavior.

The desktop's [working-file guard](adr/0021-desktop-filter-safety.md)
collects scoped configuration keys, the relevant file settings, private
ignore and attribute files, and the complete set of candidate paths. Git
checks attribute resolution separately in each source. A temporary Git
directory isolates status, the unstaged diff and selective add from
later driver configuration changes. The caller discards a result if
revalidation fails. Helper input and output use separate pipes so large
NUL-delimited path lists cannot deadlock on a full output buffer.

The saved cursor tracks a single full commit ID. Searches, combined
views and multi-row selections are temporary. The AppKit combined log displays
source labels in place of graph edges and orders loaded commits by time,
preserving input order on ties. Shared ancestry collapses only within one
repository family and local instance at an exact full ID. Titles and dates
never establish related work.

[Work log selection](adr/0019-log-selection.md) follows the source
checkout and history scope. When a page is appended, each selected row
is matched by family, instance, worktree path, Git directory, full SHA and
applicable reference scope and snapshot. An index alone cannot restore
a row after another source inserts an earlier commit.

Copy Rows follows the table's current visible text columns. Source text
can occupy the graph column when the graph is hidden. Drawing geometry is
excluded. Explicit full-message copy uses the same checkout and scope
verification as Details, including its size and patch limits.

The [Work navigation](adr/0023-work-navigation.md) layout is private
session state. `logColumns` holds stable column IDs, visibility, order
and explicit widths. `manager.aliases` maps family and local instance to
display text. Closed-tab shortcuts are bounded in memory. An inactive
close, alias edit or ref-label update can redraw labels without walking
Git or disturbing a multi-selection.

HEAD and scoped pages carry both author and committer names and recorded
ISO timestamps from one Git walk. The private `desktop-refs` helper also
accepts a catalog-only HEAD request at offset zero, without a selection
or snapshot. It checks the catalog twice without walking commits. Named
history restoration uses checkout metadata and the selected ref walk.
The checkout remains the source of actual HEAD and status.

The shared worktree generation binds the physical checkout and Git
administrative directory. The history reader, catalog and Overview
return it as `member_id`. A family can contain multiple generations
with one repository instance. Stage, Commit and Fetch plans carry the
specific generation and reject a replacement at the same path. See
[checkout approvals](safety-model.md#checkout-generation-and-approvals).

The work target changes only on first open or an explicit pin. Switching
the tab list can leave the target outside it. The draft remains bound to
that checkout, and the editor and review identify the target separately.

The flat list and folder tree use the same checkout-scoped draft. A mixed
file defaults to its staged version. The Stage plan binds the local repository
instance as well as the checkout path. The private `desktop-stage` helper
prepares only requested working versions in a temporary Git index and
object store. It publishes approved changes under the checkout's index
lock, leaving its branch and working files alone. An approved stage does
not grant permission to commit.

The private `desktop-commit` helper delegates to `git::local_commit`. Only
the pinned editor supplies the input. Preview inspects fresh status, builds
the included and excluded patches and fingerprints both the draft and Git
state. Execute requires an explicit confirmation, reconstructs the plan,
creates and verifies one candidate and performs a guarded ref transaction.
When the selection excludes other staged work, the candidate starts at the
parent and receives the selected index entries only. The real index remains
byte-identical through the commit. The original whole-index contract remains
the default for callers that omit the scope.

The editor clears only the committed draft after a verified receipt. Other
drafts and the viewed history remain independent. See
[ADR 0004](adr/0004-selective-staging.md) and the [safety model](safety-model.md).

### Linked Work

The app stores one local record per named group and derives both directions
of navigation from its members. `WorkLinks` validates and replaces the record
file under the session lock. `LinkController` keeps temporary navigation
separate from the draft, pin and write confirmations. The private
`desktop-locate` reader checks a specific checkout and full object ID, and
only reads the subject after checking reachability. The application rejects
late answers for a different selection or group. Link edits do not use
the stage or commit helpers.

See [ADR 0005](adr/0005-linked-work.md) for local identity, portability and
recovery limits.

### Repo Manager

The private `desktop-catalog` helper in `git::log::catalog` resolves the
selected checkout through a common layout and settings check. The direct
route then reconciles that row with Git's family list. An unchecked or
unavailable sibling cannot become a new scoped registration. Manager
expects a standard non-bare primary and reciprocal linked paths. The
lower-level family reader remains available independently.

The AppKit manager merges these records by canonical path and groups
verified entries by family and local instance. Branches are display and
search fields. The catalog, active space ID, ordered spaces and their
last viewed paths live in the optional `manager` field of `session.json`.
The existing `space` array holds Open Tabs. A session lock and atomic file
replacement protect both together. Named lists share checkout identities,
while each list has its own order. See [ADR 0016](adr/0016-repo-manager.md)
for switching, limits and compatibility with the prior profile.

[Work and Manager](adr/0017-manager-navigation.md) share a single AppKit
window and session. All Repositories and Favorites group folders by Git
family. The optional `manager.favorites` array holds main worktree paths.
Recent uses verified visits. Open Tabs follows the current tab order.
The Spaces column lists the saved spaces containing each checkout. A
collapsed parent can show how many linked worktrees belong to spaces.

[Manager verification](adr/0024-responsive-manager.md) runs separately
from browsing the cached catalog. A cancellable job delivers only
checkout observations to the latest layout on the main thread. The
editor keeps pending changes local to its window. Saving a named
combination and opening it are independent actions.

An Add Folders request keeps one transient result per chosen path, in
input order. A successful result identifies the canonical checkout.
Another selection from an already verified family can reuse its catalog
entry. An ordinary parent folder offers a separate search. Refreshing
known locations updates availability without searching for new folders.
The history loader checks its request generation before publishing a new
selection.

### Catalog and tab ordering

The manual catalog order lives in `manager.entries`. The optional
`manager.pathOrder` flag changes the display order without rewriting that
array. A manual family move keeps the main checkout and its linked entries
together. Space order and each space's member order are separate lists.
The space ID survives a rename. Deleting the active space clears its ID
and preserves the open paths, current visit and pinned editor.

Forget checks every highlighted path against the live layout and saved
references before updating the catalog. `manager.forgotten` retains local
checkout identities so a visit or family refresh cannot silently restore
a forgotten row. Explicit re-registration can clear the corresponding
record. This profile data is private.

The Work tab chooser filters registered entries and eligible visits.
Opening a result goes through the same checkout verification as opening
a folder. A tab drag saves the reordered `space` array and selects the
viewed path without reloading its log. See
[ADR 0020](adr/0020-manager-usability.md) for persistence boundaries.

### Tracked families

[Family catalog](adr/0025-family-catalog.md) adds optional
\`manager.trackedFamilies\` and per-entry \`member\` observations. Each rule
binds the verified main checkout and local instance to approved parent
directory identities. Each tracked row remembers the working folder
and admin directory generation. This also protects a pinned draft when
no tab is open. An old path cannot silently confer trust on a replacement.

The private catalog bridge validates reciprocal pointers before a full
family listing. An explicit limited query with exclusions uses individual
path checks and never asks Git to list the whole family. Manager shares
a fresh family lookup during each refresh. Individually approved roots
remain independent. New members join only the catalog.

### Repository discovery

On macOS, **Find Repositories…**, **Rescan** and **Restart Search**
each start a directory walk on request. `DiscoveryWalker` opens one component
at a time, checks directory identities, stays on the selected volume and
stops descending at checkout markers. It records directory and marker
metadata for a bounded, in-memory queue.

`DiscoveryScan` checks up to 100 markers per step. **Continue** rechecks
the recorded folders and markers before processing the next queued
candidates. Each step has its own 15-second budget. The panel restores
checked candidates by exact path when it sorts the combined results.
Restarting replaces the queue and clears the choices.

Each ordinary candidate goes to the private `desktop-catalog` helper with its
search root. This Rust path checks the exact checkout, Git directories,
supported settings and linked pointers within that root. It does not ask
Git to enumerate sibling worktrees. A first direct registration uses
the normal family reader and may include checkouts elsewhere. Adding
an already discovered path again retains its original scope.

The shared settings classifier recognizes Git's quoting of branch merge
refs containing comment delimiters. The original bytes still bind the
review and never become command arguments.

A scoped assessment returns either one verified row or an empty list
and a pending review. The latter starts no Git subprocess. The helper
provides an opaque digest of paths, identities, local settings, HEAD and
link metadata. A separate request presents that digest for verification.
Malformed request shapes cannot switch to a wider lookup. Only reviewed
scoped rows persist a `reviewProof`. Reopening a tab also checks the
original registration. See [ADR 0022](adr/0022-checkout-verification.md).

`manager.scanRoots` records paths and local directory identities. A
discovered catalog entry retains its approving root in `discoveredIn`.
The app rechecks roots and selected entries before saving the updated
session. A later availability check of that entry can verify the exact
path without walking the root. Search results, progress and pending
choices stay transient. See [ADR 0018](adr/0018-repository-discovery.md)
for root boundaries and [ADR 0020](adr/0020-manager-usability.md)
for continuation. [ADR 0025](adr/0025-family-catalog.md) allows
multiple explicit registration batches in one review. Publish each
freshly verified batch before advancing the selection. A recorded
family member inside an approved directory can reuse that separate
authority for recognition during a linked-only search.

### Work Commit

The app collects staged choices from Open Tabs. A run accepts two to
four repositories with at most one checkout per repository family.
Each approved plan is bound to its own checkout, instance and work UUID.
The coordinator tracks a single active run in the session directory.
Each successful result is saved before the next operation begins.
The run stops at the first failure or uncertain outcome.

The private commit helper accepts an optional work UUID and local repository
instance. Its read-only reconciliation operation verifies a specific receipt
against the original work identity, checkout, branch tip and commit object.
The app publishes only rechecked successes to a Linked Work group with the
same UUID. See [ADR 0006](adr/0006-work-commit.md).

### Work History

Work Commit records dated events in its existing journal. The optional
`trace` field on the private commit helper requests a list of measured
Git operations. It is separate from the plan and receipt. An interrupted
request may have no returned command data.

The desktop loads active and archived records independently. The
`desktop-history` helper checks a selected commit and its first-parent
patch without invoking a writer. A historical receipt can refer to a
reachable ancestor. Recovery still requires an exact tip match. See
[ADR 0007](adr/0007-work-history.md) for the two evidence levels.

### Reference history

The ordinary checkout page supplies the worktree identity, HEAD, branch,
siblings and any verified file status. The reference timeline holds a
separate set of commit rows. The private `desktop-refs` helper resolves
the catalog and walks immutable full IDs. It passes the roots through
stdin, avoiding argument list limits and revision parsing of user text.

Each continuation and path batch carries its original scope and snapshot.
`desktop-ref-detail` verifies exact row membership before and after patch
inspection. `desktop-ref-locate` resolves linked endpoints against their
current scope. Neither path accepts a work receipt. A saved HEAD selection
survives scope changes, and each reference keeps its own bookmark. See
[ADR 0013](adr/0013-reference-history.md).

### Changes

The log and the [Changes pane](adr/0026-changes.md) share one editor.
The private `desktop-changes` bridge reads one path and one side from
the pinned checkout. The scope guard brackets each request. The UI can
discard superseded responses without dismissing or moving the reading
cursor. Existing approval helpers still perform their own fresh reads.

### HEAD continuation and draft recovery

The HEAD reader checks the same history boundary as a named ref. A
cursor binds the checkout generation, branch snapshot, tip and offset
to the expected next SHA and parents. Each page rechecks the snapshot
after reading. AppKit checks registered discovery proofs and family grants
before reading and again before accepting the batch. Direct unregistered
tabs keep their reader identity checks. AppKit validates both timelines
before appending either.
A limited or failed page is never interpreted as a complete history.
Location and detail requests also reject unsupported parent overrides.

The optional session commit review contains a copy of the exact draft
and a read-only receipt lookup key. It cannot start a write. On startup,
match the stored draft byte-for-byte and validate the completed receipt
before consuming any choices. Recover successful work targets from the
journal separately. Publish storage failures independently of log status.
Keep current tabs independent of both recovery and the saved work queue.

### Continuous history and direct jumps

The Work scroll view requests another page on downward user input within
25 rows of the tail. Layout, restoration and repainting do not request
pages. Only one continuation runs at a time. Superseding navigation
invalidates the generation and asks the active reader to stop. Returning
results cannot move a newer selection. Before publishing rows, capture
the visible source and full ID, the partly clipped row height and the
horizontal scroll position. Match them after rebuilding the table.

The private `desktop-refs` window request walks the same verified roots
in Git topological order. Validate the child-to-parent order, unique IDs,
remaining lanes and complete termination. Keep the lane frontier for
the chosen page. Hydrate only that page by its exact IDs and compare all
parents with the compact walk. Recheck the checkout generation and
snapshot before accepting the result. Ordinary scrolling out of a window
uses the next SHA and parents, without requiring a new compact walk.
The original prefix and one temporary return position remain separate
from the jump window. Absolute offsets keep path cues and patch inspection
on the correct source page. This cache never supplies a write target.

### Files at a revision

The [Files viewer](adr/0027-revision-files.md) holds its own immutable
query. The `desktop-files` helper verifies the source page, resolves
one directory or file by Git path bytes and derives parent comparisons.
AppKit owns the independent window, navigation and cancellation. The
viewer has no draft, staging request or commit approval.

### Review checkpoints

A private `desktop-checkpoint` helper uses the reference catalog, graph
boundary and identity validation from the log reader. It computes the
complete difference between the current and earlier commit sets and
checks the result against independent positive walks. The comparison
uses full object IDs and verifies each earlier root separately.

AppKit displays the answer alongside the original log. Paging and
search reuse the comparison for the same displayed snapshot. Scope
changes invalidate pending answers. The app alone owns the local record
file. After explicit confirmation it requests a fresh verification
before replacing the specific record. See [ADR 0014](adr/0014-review-checkpoints.md).

### Space Overview

The AppKit sheet queues one `desktop-overview` process per open tab,
with up to four concurrent reads. The sheet preserves tab order and rejects
conflicting saved identities. Each reply carries an independent working
status, tracking kind and comparison. Closing the sheet cancels pending
work and discards late replies. No overview action moves the pin or
edits a draft.

The ordinary log and overview share defensive status reads. The
`desktop-incoming` helper checks membership against the original two tips
before and after reading the selected commit. It reuses the first-parent
renderer while keeping upstream-only commits outside the ordinary HEAD
and work-receipt proof routes. See [ADR 0008](adr/0008-space-overview.md).

### Interest cues

The log and overview share the same AppKit cue column and keyboard
navigation. They evaluate author and title rules locally. Rows retain
their original checkout, full ID and page offset when the surrounding
list is sorted or searched. The private `desktop-cues` process reads
one validated page at a time with a batched Git tree comparison.
A result can update the cue column only for the current generation.
The app reuses path evidence across local filters and invalidates it
on reload or settings changes. No data from this feature is needed
to approve a write or start a fetch. See [ADR 0012](adr/0012-interest-cues.md).

### Reviewed Space Fetch

Work and the History menu can request a review after the next offline
Overview refresh. The request belongs to that panel and is consumed once.
It carries no commit selection, credentials or approval. Closing the
review returns to Overview. An ordinary refresh never queues a transfer.

`FetchController` groups eligible worktrees by family, checkout instance
and remote. The review accepts up to four worktrees across checked
groups. A group exceeding that limit stays blocked. The controller requires
a new unchecked review for every batch and waits for each helper result
independently. The local fetch journal records the latest attempt per
upstream, separately from command history and drafts.

`desktop-fetch` is a separate private process. Its Rust client validates
local paths, settings, identities and exact refs. The transport constructs
a private sender and receiver, performs one local Git fetch per selected
group and verifies a self-contained pack. The publication layer guards the
local branches and applies only the reviewed tracking updates with old-tip
checks. It reports the difference from the previous tracking tips. See
[ADR 0009](adr/0009-reviewed-space-fetch.md) for the isolation model.

### Reviewed HTTPS transport

For HTTPS the private fetch helper binds the canonical URL and trust
material to the review. A one-time credential travels separately over
stdin. Only the confirmed group can start DNS or HTTP. The isolated
curl processes perform an advertisement GET and, when needed, an upload-pack POST.
The app refuses redirects. The Git protocol reader validates the selected
heads and receives any requested pack into a private bare store. Both local
and HTTPS readers converge on the same object checks, branch guards and
tracking-ref transaction. The latest observation uses a destination digest
so a different origin cannot inherit a successful check. See
[ADR 0010](adr/0010-reviewed-https-fetch.md).

### Incremental negotiation

Before an HTTPS review, the private helper checks opaque records in
`fetch-bases` against current upstream tips. Eligibility is bound to the
approval. A local scratch repository reconstructs only those approved
histories. The receiver can use that scratch store to verify incoming objects.
It cannot consult other client objects. An exact advertised match can
establish a first observation after the same full local validation.

Each successful HTTPS response reports distinct advertisement, POST and
pack byte counts, the pack object count and the number of offered tips.
The app compares the previous transfer only for the same destination,
scope and prior tips. The journal cannot authorize negotiation.
See [ADR 0011](adr/0011-incremental-fetch.md).

## Git Strategy

The project does not reimplement Git. It calls the installed system `git`
through `std::process::Command`.

Command arguments are passed as arrays instead of shell command strings. This
keeps paths with spaces safer and avoids shell interpretation.

## Inspect Contract

`inspect` is read-only.

It returns a versioned safety snapshot with repository root, worktree context,
HEAD, upstream comparison, working-tree summary, in-progress operation, warnings,
risk hint, summary, and guarded next-action candidates.

`inspect` does not grant execution permission:

- `summary.execution_permission` is `not_granted_by_inspect`.
- `next.execution_contract` is `preview_required`.
- `next.raw_git_allowed` is `false`.
- action `reference_command` values are documentation references.

## Preview/Execute/Undo Contract

Write actions enter through a staged safety lifecycle. The full loop for
undoable actions is:

```text
inspect -> preview -> execute -> undo
```

`preview` reads current state and creates a plan with action-specific
preconditions, state fingerprint, resolved paths, risk metadata, and undo
strategy. The plan is a contract, not a script. `reference_commands` are
explanatory and cannot be executed by `execute`.

`execute --plan <file|->` validates schema, plan hash, action kind, options,
repository root, fingerprint, and resolved pathset immediately before writing.
State drift becomes `precondition_mismatch`. Actual Git commands are rebuilt
from the core allowlist. Destructive actions may also require
`--confirmation <file|->`; confirmation is parsed and validated as a separate
artifact, not as prompt text.

Successful execute results use `super-git.execute.v0.2`. Undoable actions
include an `undo_token`; destructive non-undoable actions such as
`worktree_remove` omit it by contract.

`undo --token <file|->` is action-specific. `stage_changes` undo validates
token schema, repository identity, snapshot checksum, current index checksum,
and local undo registry provenance before restoring the previous index
snapshot. `stage_changes` undo never edits working-tree file contents.

`worktree_create` undo has a different boundary: it validates local execution
record provenance, confirms the target is still the clean linked worktree
created by `super-git`, refuses locked/prunable/main/dirty/drifted targets, and
then removes the linked worktree with `git worktree remove` without `--force`.
It must not delete branch refs, remote refs, commits, history, or user-created
files.

`history_edit` undo restores the pre-execute branch tip recorded in the local
execution record, using a compare-and-swap so it refuses if the branch advanced
after execute. For tree-preserving edits it moves only the branch pointer — the
working tree and index are untouched. For `drop` it is the symmetric inverse of
execute: it requires a clean working tree, blocks ignored-path collisions
against the pre-execute tip, then synchronizes the index and working tree back
to that tip. A successful undo consumes the execution record so the same plan
can be executed again; local undo cannot un-publish history that was already
pushed.

Two independent guards protect local files that a clean Git status can
miss. Removing a checkout checks the index flags against the physical
paths. A tree-changing history edit checks for filesystem aliases of the
destination paths, including during undo. Keep each guard close to the
operation that can remove or replace a file. Before moving a branch
and before synchronizing files, a tree-changing edit and its undo compare
the index with the original tip and require clean working files. Keep
the partial result for inspection if the second check fails.

Not every Git write can honestly offer automatic undo. Destructive actions such
as removing an existing linked worktree must say so in their preview contract,
require separate confirmation plus fresh revalidation, and provide recovery
hints instead of pretending to be reversible. Successful destructive actions can
therefore omit `undo_token`.

## Config

Registered repositories are stored in a JSON file under the resolved
`super-git` app home. `super-git-core::config::store::ConfigStore` owns this
storage.

The app home now resolves from `SUPER_GIT_HOME` first, then from the
OS-specific `ProjectDirs` config location. `super-git config path` reports the
resolved home, source, and config file. `super-git config show` reports the same
location plus the currently loaded config. `super-git config validate` reports
validation issues without writing the file.

`config.json` uses schema version 1:

```json
{
  "schema_version": 1,
  "settings": {
    "worktree": {
      "parent_template": "{main_path}.worktrees",
      "name_template": "{repo_name}__{ref_slug}",
      "ref_slug_algorithm": "path_safe_v1"
    }
  },
  "repositories": [
    {
      "id": "sha256:<git-common-dir-identity>",
      "name": "atlas",
      "kind": "worktree_family",
      "main_worktree": "/path/to/atlas",
      "git_common_dir": "/path/to/atlas/.git",
      "saved_from": "/path/to/Atlas Review"
    }
  ]
}
```

Legacy v0 files without `schema_version` are migrated in memory. Legacy entries
that no longer resolve to Git repositories are skipped because they cannot be
assigned a worktree-family identity. Saving always writes the current v1 shape
using the existing atomic write pattern. Unknown future schema versions fail
instead of being partially interpreted.

Saved repositories are stored as worktree families, not individual linked
worktrees. `repo save [path]` uses Git's common directory as the family identity
so saving the main worktree and a linked worktree deduplicates to one entry.
The identity hash preserves path case so case-sensitive filesystems do not
collapse different repository families that differ only by case.
`repo add <path>` remains as a compatibility alias for `repo save <path>`.
Bare-primary families are supported with `kind: "bare_worktree_family"` and
`main_worktree: null`.

`repo forget <id-or-name-or-path>` removes only the saved registry entry. It
never deletes repository directories, linked worktrees, bare Git directories, or
working-tree files. Selectors match full repository id, path-like selectors, or
unique repository name. Ambiguous selectors fail without rewriting the config
file, including cases where the same token points to different repositories by
different selector kinds.

Worktree template settings can be edited with
`config set-worktree-template`. Template variables use braces, not shell syntax.
C5 supports `{main_path}`, `{repo_name}`, and `{ref_slug}` plus the
`path_safe_v1` slug algorithm name. `config validate` also checks saved
repository registry shape: ids must match the saved `git_common_dir`, path fields
must be absolute, ids must be unique, and bare-primary entries must not claim a
`main_worktree`. The template command validates field-specific rules before
saving:

- `parent_template` must contain `{main_path}` exactly once and must not contain
  `{ref_slug}` or a literal `..` path component.
- `name_template` must contain `{ref_slug}` exactly once and must not contain
  `{main_path}` or path separators.
- `ref_slug_algorithm` currently supports only `path_safe_v1`.

Config is preview input, not execute authority. Worktree preview commands
resolve and freeze paths into plans; execute does not re-expand template strings
as trusted instructions.

Shell hooks, copy patterns, and multiple profiles are out of scope until the
core safety lifecycle has explicit preview and confirmation rules for them.

## Worktrees

Worktree management remains an important differentiator. The current foundation
is safety-gated:

- `inspect.worktree_context` shows where the current repository sits in its
  worktree family.
- `wt list` returns the full worktree list.
- `worktree_create` supports preview, execute, and automatic undo when the
  created linked worktree is still unchanged.
- `worktree_remove` supports preview and confirmation-gated execute, but no
  automatic undo.

Create/remove workflows must start with preview plans and safety checks before
they become executable. Worktree creation is a typed `worktree_create` plan,
not a raw `git worktree add` command string.

`preview worktree-create` is read-only. It resolves a repository family, source
ref, config-derived target path, family snapshot, branch occupancy, execution
status, risk, and undo boundary into `super-git.plan.v0.2`. Unblocked plans
report `execution.status: "executable"`, but execution still revalidates plan
hash, repository family identity, source ref commit, source-ref/ref-policy
consistency, family snapshot, branch occupancy, and target path safety
immediately before writing. Blocked Git-state cases such as remote-tracking
branch input, ambiguous ref input, occupied local branches, and target
collisions return useful `{ ok: true, data.execution.status: "blocked" }`
plans. Repository selector failures still return `{ ok: false, error }`
because no family-specific plan can be formed.

The first worktree create contract intentionally avoids `--force`,
`--guess-remote`, target overrides, copy patterns, and shell hooks. Preview
should resolve the repository family, source ref, target path, target safety,
branch occupancy, and undo boundary before execution is possible. The detailed
contract is recorded in
`docs/internal/plans/2026-06-07-c6-0-worktree-create-preview-contract.md`.

`undo` supports unchanged `worktree_create` results by consuming the worktree
undo token from `execute`. The execution record under the Git common directory
is required provenance; partial or tampered records are not cleanup permission.
Successful undo removes only the linked worktree and an empty parent directory
created by `super-git`, and refuses ignored files as well as tracked or
untracked changes before removal.

Worktree removal has a different boundary. Removing an existing linked
worktree is a destructive action, not an undoable cleanup action. The C7
contract starts with exact absolute linked-worktree paths, read-only target
scanning, no `--force`, no branch/history deletion, no automatic undo, and
human confirmation. The detailed checkpoint is recorded in
`docs/internal/plans/2026-06-07-c7-0-worktree-remove-preview-contract.md`.
The execute-side confirmation model is recorded separately in
`docs/internal/plans/2026-06-07-c7-c-worktree-remove-confirmation-contract.md`:
`execute` parses typed `super-git.confirmation.v0.1` artifacts for
`worktree_remove`, binds the checkout generation to the confirmed plan,
revalidates the full target state, writes a local execution
record, and then removes only the linked worktree without deleting refs or
history.

## History Edit Workflows

`history_edit` is the fourth write action: a plan-based rewrite of the
`base..HEAD` range on the current branch.

- `preview history-edit --base <ref>` without instructions returns a read-only
  survey of the range (commits, published state, signatures, hard blocks).
- With a `super-git.instructions.v0.1` document (`pick`/`reword`/`squash`/
  `fixup`/`drop` per commit, plus reorder by changing the item order), preview
  validates the instruction program against the scanned range and freezes it
  into `super-git.plan.v0.5`. Unpublished tree-preserving ranges, including
  clean reorder, are `executable`; published ranges and all `drop` plans are
  `preview_only` and require a separate typed-phrase confirmation artifact.
- `execute` re-derives a fresh plan from the live repository and requires the
  plan id to match, rebuilds commits with `git commit-tree` preserving each
  original author, writes an intent record, moves the branch ref with a
  compare-and-swap, and post-verifies the final tree. Tree-preserving ops,
  including clean reorder, must keep it byte-identical to the pre-execute tree
  and leave the working tree/index untouched; `drop` must land on the
  prediction's `final_tree` oracle and then synchronizes the working tree to
  the new tip (after a clean-tree and ignored-collision gate). Reorder uses the
  replay prediction's per-step trees to rebuild from the first moved position,
  but it is still ref-only because the final tree is unchanged.
- Undo restores the pre-execute branch tip (and, for `drop`, the working tree),
  then consumes the execution record so the same plan can be executed again, as
  described above.

## Plugins And Guides

Plugin or guide systems are future work. They should not appear before the core
safety lifecycle is stable enough to teach.

First, the project should prove which Git workflows deserve first-class support
and which can be delivered as documentation, guides, or optional extensions.

## Windows reader adapter (experimental)

The common Rust log, refs and revision Files DTOs are shared. The Windows
adapter verifies local NTFS paths using opened handles and feeds their
canonical spelling and file generation into the read-only checkout
identity. The existing metadata policy checks standard linked pointers and
configuration before Git runs. The read-member generation is separate
from the write-bound generation, which still refuses Windows.
This does not change the AppKit UI or enable Windows index mutations.

On Windows, only Manager Practice offers Find. Its native picker supplies
the example root to the private metadata worker. The host retains the
exact root, marker witnesses and continuation cursor. A Finder reply exposes
only display rows, a search token and progress. The renderer can request one row by
index. The host consumes the search, asks the original primary HWND for
consent and moves a confirmed grant into a single worker call. The
worker holds the selected marker during the direct family lookup, stays
inside the example root and rechecks the marker before returning. The
result enters the same unchecked direct proposal path as Add Folder.
Ordinary Windows Organizer uses Add Folder for direct registration.
The macOS scoped search still uses its own walk, proof and registration
contract.
