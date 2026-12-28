# super-git

Browse worktrees, compare staged and unstaged edits and create a reviewed
local commit on macOS. The JSON-first CLI provides inspection and guarded
operations for automation.

[Try the Tauri Organizer](desktop/tauri/README.md#organizer) with
**ManagerPractice** to review a family, arrange tabs, save two spaces and
reopen a selected commit with a separate work target. The new profile
does not import AppKit data. The primary macOS Organizer can
[compare staged and working versions](desktop/tauri/README.md#inspect-a-pinned-checkout-on-macos)
in a pinned main or linked checkout.

[Try the read-only Tauri log](desktop/tauri/README.md) to browse real local
Git history in a separate application for macOS and Windows. Start with
`desktop/tauri/Practice.command` or `Practice.cmd` after building. The
existing macOS app remains the place to work with drafts and commits.

On macOS, run **`desktop/trial.command`** or open **Super Git Organizer.app** after
building. Choose **Open Example Space** for real Git histories in a private
external directory, or **Open My Workspace** for your own folders. Reopening
a profile restores its tabs, draft and reading position. Neither choice
performs an automatic fetch. [Start the trial](docs/desktop.md#start-the-trial).

[Practice with large logs](docs/desktop.md#practice-with-large-logs) using
`desktop/practice.command` for three isolated Git histories. To add your own
folders in a separate, initially empty profile, use `desktop/workspace.command`.
Neither launcher imports the standard workspace.

[Inspect Changes](docs/desktop.md#inspect-changes) in the pinned work
target while another log is open. Compare HEAD to the index or the index
to the working file. Switching comparisons keeps the draft version.

[Open or switch tabs](docs/desktop.md#open-and-reorder-tabs-in-work) with
**+** or ⌘T. Search by folder, repository alias, branch or path. Close
with × or ⌘W and use ⇧⌘T to reopen a closed tab. Control-Tab cycles
through the visible layout. ⌘1 through ⌘9 select existing tabs by
position. The draft stays pinned.

[Read branch and tag labels](docs/desktop.md#read-the-labels-on-a-commit)
beside the subject. Check the actual HEAD while viewing a cached remote
history. Choose **Columns** to compare author and committer timestamps
and keep the layout across restarts.

[Recover a draft](docs/desktop.md#keep-a-draft-after-an-external-change)
after a branch change or [retry a failed session save](docs/desktop.md#when-a-session-save-fails)
without repeating Git operations.

[Scroll through history](docs/desktop.md#scroll-and-jump-through-history).
Move down the log to read older rows. With the table focused, use ⌘↓
to reach the oldest local row and **Jump → Back to Reading Position**
to return to the same commits and scroll position.

Use [Files](docs/desktop.md#browse-files-at-a-commit) beside the selected
commit to inspect a Git tree, follow a file or folder and compare a merge
with each parent. The window stays on that revision while you browse.

[Select and copy log rows](docs/desktop.md#select-and-copy-log-rows).
In **Work**, use ⌘-click for individual commits or Shift-click for a range.
Drag column headers into the order you want and press ⌘C in the log for
tab-separated text. Use **Copy** for full IDs or a single commit message.

[Find repositories under a folder](docs/desktop.md#find-repositories-under-a-folder).
In **Manager**, choose **Add Folders…**. Select an existing worktree to
review its family once, or select a project folder and click **Find Repositories…**.
When a search has more than 100 Git markers, use **Continue** to check
the next batch. Queue verified checkouts with **Select All** and review
up to 100 at a time without starting a new search. Remember
the folder to **Rescan** later. Searches run only on request.
[Track a worktree family](docs/desktop.md#track-a-worktree-family)
to pick up new linked worktrees when you open Manager or choose Refresh.
Review the parent folders and exact members first. New entries stay out
of your open tabs, saved spaces and drafts.

[Review a single checkout](docs/desktop.md#review-a-single-checkout)
when a row needs a closer look. Verification leaves the row unchecked.
A broken link or unsafe setting stays blocked.

[Organize worktrees with Repo Manager](docs/desktop.md#organize-worktrees-with-repo-manager).
Search the saved catalog while local checks run. Arrange repository
families manually or sort by path. Save an ordered list
of worktrees as a **Repo Space** and reuse a folder in several spaces.
Reorder, rename or delete a saved space without changing Git files.
Switching spaces keeps the draft pinned to its original checkout.
[Forget unused registrations](docs/desktop.md#forget-unused-registrations)
after reviewing the selected paths.
[Try a copy of a previous workspace](docs/desktop.md#try-a-copy-of-a-previous-workspace).

[Review changes since a checkpoint](docs/desktop.md#review-changes-since-a-checkpoint)
without losing the surrounding history. Run `desktop/checkpoints.command`
to explore a merge, backdated commits and path cues. Only an explicit
confirmation records a new checkpoint.

[Browse branches and tags](docs/desktop.md#browse-branches-and-tags)
without switching your checkout. Use **All Commits** to see work beyond
HEAD. Run `desktop/refs.command` to try an older checked-out branch beside
a newer cached remote branch. Your draft stays on the pinned worktree.

[Check a Repo Space](docs/desktop.md#check-a-repo-space) with
`desktop/overview.command`. Compare the open worktrees with their locally
stored upstream refs, see uncommitted changes and inspect incoming patches
without a checkout or fetch. Save an author or subject filter for next time.
The server's current state stays unknown.

[Spot interesting changes](docs/desktop.md#spot-interesting-changes) in
the log and across tabs. Try `desktop/cues.command` to see independent
author, title, missing issue key and repository path cues. Jump between
matching rows while keeping the surrounding history visible.

[Review Fetch from Work](docs/desktop.md#review-fetch-from-work) to see
the upstreams for **Open Tabs**. Review starts offline with no groups
checked. Only **Fetch Selected** starts the approved transfers. Try
`desktop/fetch.command` with local bare repositories. This macOS trial
also supports a restricted subset of HTTPS origins. It never pulls or pushes.

[Try HTTPS fetch](docs/desktop.md#try-https-fetch) with
`desktop/https.command`. Use a temporary demo account for one repository
while another stays anonymous. The local server also demonstrates a blocked
redirect. No external account or system trust change is needed.

[Compare incremental transfers](docs/desktop.md#compare-incremental-transfers)
with `desktop/incremental.command`. Review a full pack, one small update
and an unchanged result. Check how many Git objects and bytes arrived.
Negotiation uses only previously verified tips from the approved upstreams.

[Try the desktop demo](docs/desktop.md) to review changed files, write a
local draft and search two histories while keeping the work target pinned.
Choose files or whole folders in a flat list or directory tree. For a file
with further edits, keep the staged version or review its replacement.
Stage and commit use separate confirmations. Other staged paths stay ready
for the next task.

[Link related commits](docs/desktop.md#link-work-across-repositories)
under a name you choose. From either log, open the exact partner or browse a
group spanning several repositories. The links stay local. Neither the commit
messages nor the repository files change when you make a link.

[Work Commit](docs/desktop.md#commit-one-task-across-repositories) lets you
review two to four repositories individually and commit them in order.
Each result stands on its own. The app stops at the first failure, keeps
successful commits and links verified results under the work name.

[Work History](docs/desktop.md#find-past-work) finds a task by date, file,
SHA, message or command. Review its failures and recovery, check the receipt
against Git and inspect the original patch. Run `desktop/history.command`
for a prepared example with an archived task and a partially completed one.

The CLI follows this safety lifecycle for supported reversible writes.

```text
inspect -> preview -> execute -> undo
```

Undo is action-specific, not promised for every write. Destructive flows must
use explicit confirmation and recovery contracts when automatic undo cannot be
honestly proven.

Recreate plans after upgrading. Explicit worktree removal requires the
checkout generation in the confirmed plan. Worktree creation undo
requires its original checkout and an unused execution record.
The create preview still identifies its source by paths and ref.
Creation execution requires Unix checkout identity support.

The desktop uses the same Rust library. Its local session records the viewed
worktree and selected commit separately from the intended work target.

## Why This Exists

Git is powerful, but its critical state is spread across status output, internal
files, reflog, index state, worktree metadata, and command-specific edge cases.
Humans often rely on IDEs or GUI tools to keep that state visible. Coding agents
usually operate from a terminal and must reconstruct the state from scratch.

`super-git` aims to give both humans and agents a safer contract:

- See the repository state in one structured snapshot.
- Preview write actions before changing the repository.
- Execute only validated plans, not arbitrary command strings.
- Undo supported writes through local provenance checks.
- Keep JSON as the default output, with `--human` for terminal reading.

## Current Status

This project is still early, but the first safety loop exists.

Implemented in the CLI:

- `super-git inspect [path]`
  - repository root
  - worktree family context
  - HEAD and detached/unborn state
  - upstream ahead/behind
  - working-tree summary and conflicts
  - in-progress Git operation
  - warnings, risk hint, summary, and guarded next-action candidates
- `super-git preview stage-changes`
  - builds a read-only plan for staging current unstaged/untracked changes
- `super-git preview worktree-create --ref <ref> [--repo <selector>]`
  - builds a read-only plan for creating a linked worktree
  - recognizes blocked cases such as occupied branches, remote-tracking refs,
    and target collisions without writing
- `super-git preview worktree-remove --worktree <absolute-linked-worktree-path>`
  - builds a read-only destructive-action plan for removing an existing linked
    worktree
  - reports strict hard blocks, human confirmation requirements, no automatic
    undo, and manual recovery hints without deleting anything
- `super-git preview history-edit --base <ref> [--instructions <file|->]`
  - without `--instructions`, returns a read-only survey of the editable
    `base..HEAD` range (commits, published state, signatures, hard blocks)
  - with a `super-git.instructions.v0.1` document (`pick`/`reword`/`squash`/
    `fixup`/`drop` per commit, plus reorder by changing the item order),
    builds a rewrite plan; `pick`/`reword`/`squash`/`fixup` and clean reorder
    plans are tree-preserving, while `drop` removes a commit's patch from the
    final history
  - unpublished tree-preserving plans execute directly; published ranges and
    all `drop` plans produce a `preview_only` plan that requires a separate
    human confirmation artifact
  - `drop` and reorder plans embed replay predictions (a predicted conflict
    blocks the plan; nothing is ever auto-resolved); drop carries the predicted
    `final_tree` that execute must land on, while reorder is allowed only when
    the predicted final tree equals the old tip's tree
- `super-git predict merge --theirs <rev> [--ours <rev>]`
  - predicts merge conflicts between two commits via `git merge-tree`,
    reporting per-file conflicts by index stage; a predicted conflict is a
    successful prediction, not an error
  - a read verb, not a plan: no `plan_id`, nothing to execute or undo, and
    never any automatic conflict resolution
  - touches no refs, index, or working-tree state (it may write unreferenced,
    gc-collectable objects into the object database)
- `super-git predict rebase --base <rev> --onto <rev>`
  - predicts where replaying the linear `base..HEAD` range onto a new tip
    would conflict, step by step, stopping at the first predicted conflict
  - reports per-step conflicts in the same shape as `predict merge`, plus a
    summary with the predicted reach and (when fully clean) the final tree
  - same read-verb rules: no plan, no execute/undo, no automatic conflict
    resolution, no ref/index/working-tree writes
- `super-git execute --plan <file|-> [--confirmation <file|->]`
  - re-validates the plan and state before writing
  - executes only internal allowlisted actions: `stage_changes`, executable
    `worktree_create` plans, confirmed `worktree_remove` plans, and
    `history_edit` plans
  - writes local provenance before reporting success
  - for destructive `worktree_remove`, requires a separate confirmation
    artifact and returns no automatic undo token
  - for `history_edit`, rebuilds commits with `commit-tree` (author identity
    preserved), moves the branch ref with compare-and-swap, verifies the final
    tree against the expected one, and requires the confirmation artifact when
    the range is published
  - for `history_edit` reorder plans, uses the replay prediction to rebuild
    commits in the requested order while keeping the final tree identical; it
    is ref-only and does not require or clean the working tree
  - for `history_edit` plans containing `drop`, additionally requires a clean
    working tree (untracked counts as dirty), blocks ignored files sitting on
    paths the new tip tracks, verifies the rebuilt tip against the predicted
    `final_tree` before the ref moves, and synchronizes the index and working
    tree to the new tip afterwards — the typed phrase
    `drop <N> commit(s) from <branch_ref> at <tip> for plan <short-plan-id>`
    is always required
- `super-git undo --token <file|->`
  - treats token input as untrusted
  - for `stage_changes`, validates repository, snapshot checksums, current
    index checksum, and local registry provenance before restoring the
    pre-execute index
  - for `worktree_create`, validates local execution-record provenance, target
    worktree identity, clean state including hidden index flags, lock state,
    and HEAD/ref drift before
    removing the linked worktree
  - for `history_edit`, validates local execution-record provenance and that
    the branch still points at the post-execute tip, then restores the
    pre-execute branch tip with compare-and-swap (local only; it cannot
    un-publish pushed history); a successful undo consumes the execution
    record so the same plan can be executed again
  - for `history_edit` drop results (`restore_branch_tip_and_worktree`),
    symmetrically requires a clean working tree and no ignored-path
    collisions against the pre-execute tip, then synchronizes the index and
    working tree back to it after the ref restore
  - never deletes branch refs or history; working-tree files change only in
    the drop family's documented synchronization, never by content editing
- Supporting commands: `doctor`, `config path`, `config show`,
  `config validate`, `config set-worktree-template`, `repo save`, `repo add`,
  `repo list`, `repo forget`, `status`, `wt list`

## Quick Start

On macOS with Swift, Cargo, Git and Python 3, run `desktop/trial.command`.
The launcher builds the app on first use. See the
[desktop guide](docs/desktop.md) for requirements, controls and tests.

For the CLI, run the following commands from a checkout.

```bash
cargo run -p super-git-cli -- doctor
cargo run -p super-git-cli -- inspect
```

In a disposable repository or throwaway worktree with unstaged/untracked
changes:

```bash
cargo run -p super-git-cli -- preview stage-changes > /tmp/super-git-plan.json
cargo run -p super-git-cli -- execute --plan /tmp/super-git-plan.json > /tmp/super-git-result.json
cargo run -p super-git-cli -- undo --token /tmp/super-git-result.json
```

By default, every command returns a JSON envelope:

```json
{ "ok": true, "data": {} }
```

Failures use the same contract:

```json
{ "ok": false, "error": { "message": "...", "causes": [] } }
```

Use `--human` when reading directly in a terminal:

```bash
cargo run -p super-git-cli -- --human inspect
```

## Documentation

- [Documentation map](docs/README.md)
- [Getting started](docs/getting-started.md)
- [Command reference](docs/command-reference.md)
- [Safety model](docs/safety-model.md)
- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [ADR 0001: CLI First](docs/adr/0001-cli-first.md)
- [ADR 0002: Read-only desktop history](docs/adr/0002-desktop-history.md)
- [ADR 0003: Reviewed local commit](docs/adr/0003-local-commit.md)
- [ADR 0004: Selective staging and commit](docs/adr/0004-selective-staging.md)
- [ADR 0005: Explicit local links](docs/adr/0005-linked-work.md)
- [ADR 0006: Work Commit](docs/adr/0006-work-commit.md)
- [ADR 0007: Work History](docs/adr/0007-work-history.md)
- [ADR 0008: Local Repo Space overview](docs/adr/0008-space-overview.md)
- [ADR 0009: Reviewed Space Fetch](docs/adr/0009-reviewed-space-fetch.md)
- [ADR 0010: Reviewed HTTPS fetch](docs/adr/0010-reviewed-https-fetch.md)
- [ADR 0011: Incremental fetch](docs/adr/0011-incremental-fetch.md)
- [ADR 0012: Interest cues](docs/adr/0012-interest-cues.md)
- [ADR 0013: Reference history](docs/adr/0013-reference-history.md)
- [ADR 0014: Review checkpoints](docs/adr/0014-review-checkpoints.md)
- [ADR 0015: Unified trial and external examples](docs/adr/0015-unified-trial.md)
- [ADR 0016: Repo Manager and named spaces](docs/adr/0016-repo-manager.md)
- [ADR 0017: Work and Manager navigation](docs/adr/0017-manager-navigation.md)
- [ADR 0018: Repository discovery](docs/adr/0018-repository-discovery.md)
- [ADR 0019: Work log selection and copying](docs/adr/0019-log-selection.md)
- [ADR 0020: Manager usability](docs/adr/0020-manager-usability.md)
- [ADR 0021: Desktop filter safety](docs/adr/0021-desktop-filter-safety.md)
- [ADR 0022: Checkout verification](docs/adr/0022-checkout-verification.md)
- [ADR 0023: Work navigation](docs/adr/0023-work-navigation.md)
- [ADR 0024: Responsive Manager](docs/adr/0024-responsive-manager.md)
- [ADR 0025: Family catalog](docs/adr/0025-family-catalog.md)
- [ADR 0026: Changes](docs/adr/0026-changes.md)
- [ADR 0027: Revision files](docs/adr/0027-revision-files.md)
- [Commit messages](docs/contributing/commit-messages.md)
- [Archived original notes](docs/archive/original-notes/README.md)

## Development

Required tools:

- Git
- Rust toolchain
- Cargo
- rustfmt
- Clippy

Verification:

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
bash scripts/ci/test.sh
git diff --check
```

The test script runs all of `cargo test` in a temporary home outside the
checkout. Set `TMPDIR` to an external directory for local runs. CI reports
the presence of LFS settings before isolation without printing their values.

The desktop can inspect an ordinary checkout with Git LFS installed globally
when [file conversion checks](docs/desktop.md#working-status-and-git-lfs)
succeed. An active filter keeps status unknown and prevents stage and
commit review. No LFS executable is required for the checks.

## Non-goals For Early Versions

- Reimplementing Git
- Replacing mature Git GUI tools
- Running raw Git commands from `inspect` suggestions
- Pushing or rewriting history from the desktop prototype
- Building a plugin system before the safety lifecycle proves itself
