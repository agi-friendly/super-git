# super-git Roadmap

Stage numbers preserve the original plan. [ADR 0002](adr/0002-desktop-history.md)
brought history browsing forward. [ADR 0003](adr/0003-local-commit.md) adds
a single reviewed local commit to Stage 11. [ADR 0004](adr/0004-selective-staging.md)
extends it to individual file versions.

## Current Position

The separate macOS [Primary Refs trial](../desktop/tauri/PRIMARY-LOGS.md)
checks two generated main checkouts with mixed refs and unverified
siblings. The standard macOS Organizer separately offers
[Read Main Only](../desktop/tauri/README.md#read-main-only-on-macos) for a
directly selected local main, with fresh native approval even after restart.
Full family registration retains its own contract. Remaining checks include
physical picker acceptance, integration on both platforms, larger object
stores and native Windows identity and process isolation.

The standard primary Organizer offers [single-commit bookmarks](../desktop/tauri/README.md#commit-bookmarks)
for the original loaded checkout and history. Each starts with a 24-hour
default until the user chooses a different default for new saves. Individual
periods can change independently. [Pin to Draft](../desktop/tauri/README.md#pin-to-draft)
attaches one verified commit at a time to an existing saved message for
24 hours. It shares the initial lifetime with bookmarks. Whether to share
a configurable default remains open. File and line references and custom
dates remain future work. Neither action inserts text into a message.

The standard primary Organizer now compares [observed worktree HEADs](../desktop/tauri/README.md#compare-registered-worktree-heads)
from existing registered checks and loaded logs. Family-wide branch
inspection remains a separate macOS trial. The table never infers last
use or whether removing a checkout would be safe.

The standard primary Tauri window offers [Unified, Split and Raw](../desktop/tauri/README.md#read-a-unified-diff)
for supported single-commit and Files history comparisons. The two columns
align edits for reading. Hunk staging and inline similarity remain outside
this scope.

Tauri Organizer supports searchable local refs, per-scope reading hints
and a macOS local history overview. It can inspect a second HEAD alongside the viewed checkout,
reopen explicit local links, and annotate loaded rows. Path cues and saved
checkpoints require the macOS verification path. Explicit Changes inspection
is available on verified pins with Apple Git in the primary macOS Organizer.
It requires a self-contained index with a valid format-specific checksum
when an index exists. The standard macOS Organizer can
[review HTTPS readiness](../desktop/tauri/FETCH.md) offline. Explicit
transport is confined to an optional macOS practice build. User repository
transfers, work execution receipts and Windows working status remain gated.


[Branch Practice](../desktop/tauri/branch-practice/README.md) evaluates a
local branch and worktree table on synthetic macOS data. The optional
[Manager integration](../desktop/tauri/MANAGER-BRANCHES.md) adds a
registered family view and a local base selector in the same UI.
Ordinary workspace adoption and Windows validation remain open.

[Changes Practice](../desktop/tauri/changes-practice/README.md) isolates
a read-only, three-version example from ordinary workspace permissions.
Windows native verification and support for real working trees are
separate gates.

The optional [Work Changes role](../desktop/tauri/WORK-CHANGES.md)
connects the sealed comparison to Organizer navigation and the existing
Changes pane. Native platform acceptance, the full Manager gate and
general working-directory support remain separate decisions.

[The first Tauri slice](adr/0028-tauri-log.md) targets macOS and Windows
with a shared read-only log. Verify both platform webviews and native
input independently. The [Organizer](adr/0029-tauri-workspace.md) adds linked checkout grants,
scoped macOS search, tabs, target and space persistence. Windows Manager
Practice limits metadata search and individual direct review to its
examples. Ordinary Windows Organizer keeps Add Folder. Validate the
native confirmation dialog and cancellation before expanding access.
Batch registration from a Windows search and ongoing family tracking
remain separate work.
The primary Organizer now saves column layouts and per-checkout messages.
The macOS Organizer can compare a small set of staged versions with a
saved draft. It can also inspect selected working text edits and show
which staged versions a whole-file operation would replace. Computing
a proposed index and approving an installation remain separate gates.
The macOS [explicit profile copy](../desktop/tauri/README.md#copy-a-closed-appkit-profile-on-this-mac)
supports small closed direct families. Each copy stays bound to its
original ID. General profile migration, Git
execution in Tauri and automatic family tracking remain separate gates.
The [macOS writer experiment](../desktop/tauri/WRITER-LAB.md) exercises
selected Stage and Commit on generated local examples only. Its internal
preflight can compare versions in a synthetic ordinary Workspace profile.
A generated two-profile test covers reservation, non-dispatch, interrupted
Stage recovery and a later approval in the other profile.
Stage Practice provides a manual macOS exercise for two generated
profiles and a fixed set of Atlas files. Physical consent remains a
separate acceptance check.
Enabling general writes still requires native policy and owner confirmation,
durable attempt recovery and independent platform verification.
Committed Files and Details now use verified rows. Blame covers the
last change of lines in a committed text snapshot. Practice can also
[trace a range](../desktop/tauri/RANGE-TRACE-PREWORK.md) through a short
linear history at the same path. Ordinary folders and following ranges
across merges or renames remain separate work. Write approvals require
separate platform gates for identity, locks and recovery. AppKit remains
available throughout the transition.

The standard primary log can [compare selected commits](../desktop/tauri/README.md#compare-selected-commits)
in a single verified checkout. The lower list follows the current
selection while a floating viewer keeps the original snapshot.
Only contiguous, non-merge selections allow accumulated comparisons.
Combined sources remain separate. The shared Windows implementation
requires independent native validation before release.

[Single-commit changed paths](../desktop/tauri/README.md#compare-changed-files-in-one-commit)
follow the selected row in the standard primary log. Space pins the
current Details snapshot. Tree and List need only the path comparison.
Table can count verified first-parent patch lines on demand. Native
Git statistics and multi-parent tables remain restricted to macOS
Manager Practice. Native Windows validation is a separate release gate.

The primary macOS Manager Practice window offers [single-commit patch export](../desktop/tauri/README.md#save-one-committed-patch-on-macos)
for examples only. Manual validation of the native Save panel is pending.
Windows export still needs an independently verified native destination
and publication contract. Applying patches and sending mail remain outside
this workflow.

[Changes](adr/0026-changes.md) compares one staged or working file while
keeping the pinned draft separate from the viewed history. Hunk writes
and unstaging remain future work.

The large-history practice launcher verifies every initial tab for both
Manager and Work. The separate workspace launcher accepts user-selected
folders without importing the demo or a previous workspace.

The desktop verifies HEAD continuation boundaries and local parent
overrides. It separates session save failures from Git success, supports
explicit message retention after HEAD changes and can reopen a closed
work target for a fresh review. Scrolling now requests bounded pages.
Direct jumps locate the oldest local row or a saved full ID without
hydrating all prior commits. Filtered and combined logs use sequential
reading only.

[Files](adr/0027-revision-files.md) browses a committed snapshot and
bounded per-parent file or folder history. Line history remains separate.

Direct and registered desktop checkouts share generation checks.
History edits require exclusive local branch occupancy. Worktree
creation undo consumes a generation-bound execution record.

Explicit removal binds the same checkout generation to the confirmation
through the plan ID and checks hidden index flags. Tree-changing history edits
check actual filesystem collisions, and desktop staging binds the approval
to the local repository instance. These checks grant no new Git actions.

The project has a working read-side inspection layer, three undoable write-side
safety flows, and one confirmed destructive flow:

```text
inspect -> preview stage-changes -> execute --plan -> undo --token
inspect -> preview worktree-create -> execute --plan -> undo --token
inspect -> preview history-edit -> execute --plan [--confirmation] -> undo --token
inspect -> preview worktree-remove -> execute --plan --confirmation
```

`worktree_remove` is intentionally not automatically undoable; it requires
explicit confirmation and recovery hints instead of an `undo_token`.
`history_edit` requires the confirmation artifact when the range is published
and always for `drop`; its undo restores the pre-execute branch tip locally
(and, for `drop`, synchronizes the working tree back to it).

The next stages should expand this lifecycle carefully instead of adding raw Git
wrappers.

Direction note (2026-06-10): capability stages come before observation
surfaces. Reading Git state is already easy for agents; editing history,
predicting conflicts, and driving the lifecycle without juggling plan files are
not. The repository profile and dashboard move after the capability stages so
future dashboards can be designed around real super-git tools instead of
generic Git summaries.

## Stage 1: CLI Skeleton And Inspect (implemented)

- Rust workspace
- `super-git-core` and `super-git-cli`
- `super-git` CLI binary
- JSON-first output with `--human`
- `doctor`
- `repo add`
- `repo save`
- `repo list`
- `status`
- `inspect`
- `wt list`
- repository config storage
- worktree/status/state parsing
- inspect guardrails, warnings, risk hint, and next-action candidates

## Stage 2: Preview/Execute/Undo Foundation (implemented for `stage_changes`)

- `preview stage-changes`
- plan hash and state fingerprint
- execute trust boundary
- precondition mismatch handling
- internal write allowlist
- undo token generation
- local undo registry provenance
- index-only undo for staged changes

## Stage 3: Global Config And Saved Repositories

Implemented:

- app home resolver with `SUPER_GIT_HOME` override
- OS-specific config path from `directories::ProjectDirs`
- `config.json` schema version 1
- v0 config migration to v1 in memory
- saved repository registry by worktree family
- registry-backed `repo list`
- worktree parent/name templates
- `{main_path}`, `{repo_name}`, and `{ref_slug}` template variables
- `config validate` for templates and saved repository registry shape
- `config set-worktree-template`
- `repo forget`, including registry-only safety and ambiguous selector checks
- JSON parse-error coverage and human smoke coverage for C5 config/repo commands

Next:

- no shell hooks, copy patterns, or profile system

## Stage 4: Safe Worktree Create

Implemented so far:

- `path_safe_v1` ref slug rendering
- config-derived target path resolver
- target parent creation policy
- target path safety flags for existing paths, Git dir nesting, existing
  worktree nesting, case-insensitive name collisions, and reserved names
- contract checkpoint for `worktree_create` preview
- internal worktree-family snapshot based on Git porcelain data
- `preview worktree-create --ref <ref>`
- `preview worktree-create --repo <id-or-name-or-path> --ref <ref>`
- source ref classification for local branch, tag, commit, remote-tracking
  branch, ambiguous ref, and unknown ref
- remote-tracking branch input is recognized and blocked
- ambiguous branch/tag/remote/commit ref input is blocked
- branch occupancy hard blocks when a branch is already checked out elsewhere
- explicit `execution.status` and structured blocked reasons
- unblocked plans report `executable`
- clear risk and reversibility metadata
- target path resolved from config and frozen in the plan
- no `--force`, `--guess-remote`, `--target`, copy patterns, or shell hooks in
  the first implementation
- `execute` revalidates executable `super-git.plan.v0.2` worktree-create plans
  before creating one linked worktree, including source-ref/ref-policy
  consistency
- worktree-create execution writes a local execution record and returns a
  worktree undo token
- `undo` removes unchanged linked worktrees created by `super-git` only after
  local execution-record provenance, clean target state including ignored files,
  lock/prunable checks, and HEAD/ref drift checks pass
- successful worktree-create undo preserves branch refs and history and removes
  an empty parent directory created by `super-git` only when safe
- full `locked` and `prunable` worktree snapshot parsing

Next:

- richer ambiguous-ref diagnostics with candidate details

## Stage 5: Safe Worktree Remove

Implemented so far:

- C7-0 contract checkpoint for destructive worktree removal preview
- C7-A read-only target resolver/scanner for exact absolute linked-worktree
  paths
- target identity from `git worktree list --porcelain` plus Git directory
  metadata
- block detection for main, bare-primary, current, detached, staged, unstaged,
  untracked, ignored, conflicted, locked, prunable, in-progress, and submodule
  targets
- clean linked worktrees report `execution_status: "preview_only"` in the scan
  result
- `preview worktree-remove --worktree <absolute-linked-worktree-path>`
- exact absolute linked-worktree path only in the first implementation
- no `--current` shortcut in the first implementation
- no `--force`
- no branch, remote-ref, commit, or history deletion
- report process-detection limitations for editors, terminals, development
  servers, and file watchers
- `execution.status: "preview_only"` for clean removable targets, with
  execution allowed only after a separate confirmation artifact
- `undo_strategy.kind: "not_available"` plus recovery hints instead of
  pretending removal is reversible
- `super-git.confirmation.v0.1` contract for destructive execute
  authorization
- confirmation is separate from display prompt text and is never enough to skip
  fresh target revalidation
- `execute` parses `super-git.plan.v0.3` `worktree_remove` plans and rejects
  missing confirmation with `confirmation_required` before any write
- `execute --confirmation <file|->` parses and statically validates
  `super-git.confirmation.v0.1` artifacts, revalidates the target, writes an
  execution record, and removes only the linked worktree without `--force`
- successful `worktree_remove` execute omits `undo_token` and records
  `automatic_undo_available: false`

Next:

- extend worktree remove coverage with additional stale-state fixtures before
  expanding into remove cleanup workflows

## Stage 6: History Edit (Plan-Based Interactive Rebase)

Why this is next:

- `git rebase -i` depends on an interactive editor, which most agent harnesses
  cannot open. Agents fall back to fragile `GIT_SEQUENCE_EDITOR` scripting, and
  that is a top history-loss failure mode for weaker models.
- History editing is where IDE users gain the most over plain CLI users:
  rewording intermediate commits, squashing, dropping, and reordering. Agents
  deserve the same leverage through a structured contract.
- Unlike worktree removal, history edit has honestly scoped undo contracts:
  tree-preserving edits restore the previous branch tip, while tree-changing
  `drop` also restores the index and working tree to that previous tip.

Implemented so far:

- C8-0 contract checkpoint for plan-based history edit
  (`docs/internal/plans/2026-06-10-c8-0-history-edit-preview-contract.md`)
- C8-A read-only range resolver, published scan, and instruction validation
  with structured block codes in `super-git-core`
- C8-B `preview history-edit` command emitting the history-edit plan
  (`super-git.plan.v0.5` after the C8-drop projection change) with
  survey/executable/preview_only/blocked execution states and a stable plan id
- C8-C execute for unpublished plans: plumbing-rebuilt commits, compare-and-swap
  branch move, tree-identity post-verify with rollback, author preservation, and
  a branch-tip-snapshot undo token
- C8-D undo: provenance-checked branch-tip restore by compare-and-swap, refusing
  an advanced tip and verifying no other ref moved
- C8-E confirmation-gated execute for published ranges: a matching
  `super-git.confirmation.v0.1` artifact with the deterministic phrase plus fresh
  revalidation; the local undo token still applies but cannot un-publish

Planned shape:

- `preview history-edit` over a commit range, returning per-commit subject,
  full message, author, upstream/pushed status, and edit constraints as JSON
- calling preview without instructions returns a read-only survey that
  doubles as the instruction-list template, so weaker agents never
  reconstruct history from `git log` parsing by hand
- a declarative instruction list inside the plan: `pick`, `reword`, `squash`,
  `fixup`, `drop`, and reordering, instead of todo-file strings
- v0 splits history edit into tree-preserving ops (`pick`/`reword`/`squash`/
  `fixup`/clean reorder) and the tree-changing `drop` op; `execute` rebuilds
  the commit chain with Git plumbing and moves the branch ref by
  compare-and-swap, interactive rebase machinery is never invoked, and
  plan-provided text is never executed directly
- hard blocks first: in-progress operations, conflicted paths, and merge
  commits in range; staged and unstaged changes are allowed with a warning for
  tree-preserving plans, while `drop` requires a clean working tree and syncs
  the index and working tree to the new tip
- rewriting commits already on an upstream requires the destructive
  confirmation contract from Stage 5 instead of a silent allow
- undo token restores the pre-execute branch tip after provenance checks

Slicing direction:

- start with `reword` plus `squash`/`fixup`, which cannot produce content
  conflicts
- `drop` landed as the C8-drop series (contract checkpoint:
  `docs/internal/plans/2026-06-12-c8-drop-history-edit-contract.md`):
  C8-drop-A (contract), C8-drop-B (prediction-gated preview), C8-drop-C
  (execute with the `final_tree` oracle, always-on confirmation,
  `read-tree -u --reset` working-tree sync, and the ignored-path collision
  gate), and C8-drop-D (`restore_branch_tip_and_worktree` undo with the
  symmetric clean/collision gates, record consumption so an undone plan can
  re-execute, public docs, and lifecycle hardening). The full
  preview→confirm→execute→undo→re-execute drop lifecycle is covered by tests.
- reordering is the remaining replay consumer; it reuses the same machinery
  but is tree-preserving by contract (final tree must equal the old tip's),
  which puts it in the reword/fold safety class, not drop's. Contract
  checkpoint:
  `docs/internal/plans/2026-06-13-c8-reorder-history-edit-contract.md`
  (C8-reorder-A: contract + Git-behavior spikes done; C8-reorder-B preview
  done; C8-reorder-C execute/undo/public docs done with ref-only semantics)
- commit `split` is intentionally deferred

## Stage 7: Merge And Rebase Conflict Prediction

Contract checkpoint:
`docs/internal/plans/2026-06-12-c9-0-conflict-prediction-contract.md` (C9-0).
Done so far: the C9-A merge prediction core
(`super-git.conflict-prediction.v0.1`), the C9-B `predict merge` CLI verb,
the C9-C rebase-chain prediction core
(`super-git.rebase-prediction.v0.1`, per-step replay that stops at the first
predicted conflict), and the C9-D `predict rebase` CLI verb. The Stage 6
`drop` and reorder consumers have since landed; `inspect` integration remains
open.

- `git merge-tree`-based dry-run prediction for merge and rebase previews
- per-file predicted conflicts with both contributing commits
- prediction feeds Stage 6 `drop`/reorder steps and standalone merge or rebase
  previews; the safe `drop` for wip commits and the tree-preserving reorder
  consumer have landed
- `inspect` gains the branch-relationship context prediction needs, such as
  merge-base and shared-upstream hints
- safe branch refresh from
  `docs/internal/idea/2026-06-07-safe-branch-refresh.md` belongs to this
  family: fast-forward-only branch updates through existing or temporary
  worktrees
- no automatic conflict resolution; prediction and guidance only

## Stage 8: Graduated Execution For Agents

- one-shot execution for low-risk reversible actions, running the same
  preview -> validate -> execute pipeline in a single invocation
- two-phase plan and confirmation flows stay mandatory for destructive or
  history-rewriting actions
- plan piping via stdin/stdout documented as the default chaining pattern, so
  weaker agents do not juggle temp files
- error payloads include machine-actionable next-step candidates, mirroring
  `inspect.next` guardrails

## Stage 9: Repository Profile And Dashboard

Deliberately placed after the capability stages: the dashboard should be
imagined from super-git's own contracts, such as history edit, conflict
prediction, and graduated execution, not from generic Git summaries.

- lightweight repository profile for scale/history hints
- repository size, commit count, initial commit, last commit, and remotes where
  performance is acceptable
- clear distinction between cheap always-on fields and expensive opt-in fields
- multi-repository dashboard model
- registered repository summaries
- stable JSON for future UI surfaces

## Stage 10: Guides For Agents

- `super-git guide list`
- conflict/rebase/worktree/super-git usage guides
- documentation-oriented output for weaker or older coding models
- no fake execution magic: guides teach how to use the existing safety contract

## Stage 11: Desktop Prototype (named Repo Spaces available)

- [Try the macOS log](desktop.md) with a folder, linked worktrees, a pinned
  work target, paged history and exact commit restoration.
- Inspect both Git status columns, keep local drafts per worktree and
  search across the viewed and pinned histories without staging files.
- [Verify desktop file conversion](adr/0021-desktop-filter-safety.md)
  with an unused global driver. Keep active filters and unverifiable
  worktrees outside stage and commit approval. Running an LFS driver
  remains out of scope.
- Select files by folder or list and
  [stage and commit selected versions](adr/0004-selective-staging.md) while
  preserving unrelated index entries.
- [Linked Work](adr/0005-linked-work.md) groups commits explicitly. Jump
  between verified local endpoints, repair a checkout shortcut from the same
  commit or inspect a missing or rewritten destination without substitution.
- [Work Commit](adr/0006-work-commit.md) coordinates separate reviews,
  commits verified targets sequentially and links successes. Retry only
  remaining work after fresh approval. Check uncertain receipts separately.
- [Work History](adr/0007-work-history.md) searches active and archived
  work, shows command results and checks historical commits against Git.
  Only the current run can reopen for review. No archived operation can
  execute. Automatic cross-repository rollback is out of scope.
- [Space Overview](adr/0008-space-overview.md) compares each tab to the
  configured local upstream ref, filters recent and upstream-only changes
  and opens exact patches. Local refresh remains offline.
- [Reviewed Space Fetch](adr/0009-reviewed-space-fetch.md) receives
  explicitly selected local bare branches and reports separate outcomes.
- [Reviewed HTTPS fetch](adr/0010-reviewed-https-fetch.md) adds bounded
  Smart HTTP v0 for standard HTTPS origins with optional one-time login.
- [Incremental fetch](adr/0011-incremental-fetch.md) uses verified prior
  upstream tips, checks unchanged branches without requesting a pack and
  shows transfer sizes. External service validation, larger histories,
  SSH and credential management remain open.
- [Interest cues](adr/0012-interest-cues.md) highlight independent reasons
  in the loaded log and Space Overview. Author, title and path cues can
  guide navigation without grouping or ranking commits.
- [Reference history](adr/0013-reference-history.md) covers named local
  and remote-tracking branches, commit tags and all visible local tips.
  Checkout and branch mutation are independent future decisions.
- [Review checkpoints](adr/0014-review-checkpoints.md) compare explicit
  per-scope Git roots and navigate new commits alongside interest cues.
- [Unified trial](adr/0015-unified-trial.md) separates resumable local
  examples and personal sessions in one AppKit build.
- [Repo Manager](adr/0016-repo-manager.md) registers existing main and
  linked worktrees, opens a log without requiring a space and saves ordered
  combinations. The current macOS trial supports up to 32 open tabs.
- [Work and Manager navigation](adr/0017-manager-navigation.md) adds
  favorite families, recent checkouts, space membership labels and
  per-folder registration results. Try [two spaces and a shared
  checkout](desktop.md#organize-worktrees-with-repo-manager).
- [Repository discovery](adr/0018-repository-discovery.md) searches
  selected local folders on request. Review candidates individually or
  remember search roots for a later manual rescan. Try the
  [discovery walkthrough](desktop.md#find-repositories-under-a-folder).
- [Work log selection](adr/0019-log-selection.md) supports ranges and
  separate rows, copies visible text in column order and offers explicit
  full IDs, a single verified message or worktree paths with full IDs.
  [Review Fetch](desktop.md#review-fetch-from-work) is available directly
  from Work and stays scoped to the upstreams of Open Tabs.
- [Manager usability](adr/0020-manager-usability.md) adds explicit search
  continuation, manual and path ordering, protected catalog removal and
  editing for named spaces. [Rearrange tabs](desktop.md#open-and-reorder-tabs-in-work)
  in Work without changing the saved layout or moving the pinned draft.
  Automatic profile migration, creating worktrees from Manager, Windows
  validation and release packaging remain open.

- [Checkout verification](adr/0022-checkout-verification.md) compares
  identities across Manager entry points, supports common preferences
  and separates an explicit single-checkout review from registration.
  Both paths accept supported Git-quoted branch merge refs and literal
  [monitor and cache booleans](adr/0022-checkout-verification.md#built-in-monitor-and-cache-preferences).
  Repair of disconnected worktrees remains outside the trial.

- [Family catalog](adr/0025-family-catalog.md) adds opt-in tracking
  under verified parent folders, scope-limited checks, member generation
  safeguards and separate batch approvals within one search.
- [Responsive Manager](adr/0024-responsive-manager.md) keeps local
  search and space editing available during verification, separates
  saving from opening a space and preserves Work on a failed folder choice.
- [Work navigation](adr/0023-work-navigation.md) adds reversible tab
  closing, local aliases, checkout and ref labels, and a persistent log
  layout with distinct author and committer times. Cross-platform key
  mapping and other work views still require separate decisions.

## Stage 12+: Integrations And Advanced Git

- Windows Explorer integration
- macOS Finder integration
- Linux file-manager integration
- plugin or extension system
- conflict helper
- patch create/apply workflow
- reflog and branch browser

### Windows core portability

First prove offline log, direct catalog and revision Files on local fixed
NTFS volumes. Keep generation-bound writes blocked until a native locking,
atomic replacement, hidden-path and interruption test suite demonstrates
equivalent safety. Broader discovery, working status and a shared desktop
UI are independent later gates.
