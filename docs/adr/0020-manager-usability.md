# ADR 0020: Manager usability and continued repository discovery

## Status

Accepted for the Super Git Organizer macOS trial. Extends
[Repo Manager](0016-repo-manager.md),
[Work and Manager navigation](0017-manager-navigation.md) and
[log selection](0019-log-selection.md). Updates the marker and time
budgets in [repository discovery](0018-repository-discovery.md).
The public CLI and Git write approval contracts remain unchanged.

## Context

A developer may use different arrangements for a large repository catalog,
a saved project and the tabs open today. A catalog cleanup must leave the
underlying worktrees and other active work intact. In a large search,
registered checkouts and invalid markers can consume the first 100 Git
checks before the user sees any new candidates.

## Decision

### Keep each order independent

Store the manual catalog order in the existing entry list. In All
Repositories, move a main worktree and its registered linked checkouts
together. The Path view sorts by the full path's UTF-8 bytes and keeps
families together. The optional `manager.pathOrder` flag survives a
restart. Switching back to Manual restores the saved arrangement.

Save the order of named spaces independently. Within a space, keep
name and member edits pending until **Save Changes**. A rename keeps
the space ID. Require confirmation to delete the named list. When the deleted
space is active, keep its live layout as Open Tabs. A shared checkout
stays registered and remains in every other list.

The Work tab chooser searches local catalog entries and eligible saved
visits. Reuse the identity-checked open path. Switching to an existing
tab must not create a duplicate. A drag reorders Open Tabs without
reloading the log or changing the current checkout, filter, selection
or draft. Saving the temporary layout to a space is a separate decision.

### Forget registrations safely

Use the highlighted rows for **Forget…**. Checkboxes belong to the tab
and membership editors. Show exact paths and references before confirming
removal. Any use by Open Tabs, Viewing, Work Target, a draft, a favorite
or a space blocks the entire batch. Do not remove an eligible subset.
An accepted batch changes only the local profile.

Remember forgotten locations privately in `manager.forgotten` to prevent
a family refresh or a prior visit from automatically adding them back.
Explicit registration of the same checkout can clear its hidden state.
Forgetting does not erase visit records, branches, repository files or Git
history. Keep saved search roots independent.

### Continue a bounded search

Keep the existing five-level walk, 2,000 directories and 20,000 directory
entries per root, with up to 32 roots. Enumerate within these bounds,
record directory and marker metadata and retain the ordered candidate
queue in memory only. Check at most 100 Git markers per step across all
roots. Registered and rejected markers consume checks too. Each initial
search, continuation and final verification gets a 15-second budget.
A blocking filesystem operation can delay cancellation.

**Continue (N)** rechecks the recorded folders and Git markers before
processing the next queued candidates. Preserve the checked paths as rows
are grouped or reordered. Additional verified rows start unchecked.
Do not treat pending candidates as missing. **Restart Search** clears
pending choices and creates a new queue for the same roots. A changed
snapshot or cancelled search cannot be continued or saved. A timed-out
search cannot continue. Only previously verified matches remain eligible
for a fresh registration check.

Keep the registration limit separate. A single confirmation covers at
most 100 explicitly checked worktrees across the review. Recheck each
chosen checkout's identity, role and branch. Recheck roots and folder
identities before publishing the session. On failure, publish none of
that batch. To add another group, explicitly rescan and choose again.
Partial results never justify deleting registrations. No watcher, remote
query or automatic continuation runs.

### Discovery settings

Direct registration of a trusted new checkout can consult Git's worktree
list beyond the selected directory. Discovery verifies one candidate at
a time and requires both the checkout and its administrative metadata to
stay within a single search root. Rechecking a previously discovered
checkout retains its saved root and cannot adopt unselected siblings.
Relative and absolute linked pointers must agree in both directions.
Discovery reads only single-link regular metadata text files of at most
64 KiB each. It requires UTF-8 paths without line breaks, NULs or colons.

The private Rust discovery reader checks a restricted set of local Git
settings before querying checkout paths. This build additionally accepts
the following settings for discovery.

| Setting | Accepted values |
|---|---|
| `pull.rebase` | `true`, `false`, `merges` |
| `pull.ff` | `true`, `false`, `only` |
| `fetch.prune`, `remote.<name>.prune` | `true`, `false` |
| `core.fsmonitor` | Originally `false`. See the [updated monitor rules](0022-checkout-verification.md#built-in-monitor-and-cache-preferences). |
| `branch.<name>.description`, `branch.<name>.vscode-merge-base` | Nonempty labels using letters, numbers, spaces, periods, underscores, hyphens or slashes |
| `extensions.worktreeConfig` | A single `true` or `false` declaration |

A `config.worktree` file requires `extensions.worktreeConfig=true` and
may contain only `user.name` and `user.email`. Discovery rejects includes,
executable settings, unsupported layouts and invalid linked return paths.
These allowances apply to the offline catalog check. They cannot authorize
pruning, fetching, a hook, a credential helper or any other Git operation.
Each write path keeps its own validation rules.

## Consequences

Profile storage gains local ordering and forgotten checkout identities.
These private records may contain paths. Organizer uses separate workspace
and example defaults. Test a closed Log profile using a copy and retain
the earlier state for rollback. The underlying Git worktrees stay shared.
Windows behavior remains unverified. See the
[catalog guide](../desktop.md#browse-registered-folders),
[continuation walkthrough](../desktop.md#continue-or-restart-a-search)
and [upgrade procedure](../desktop.md#try-a-copy-of-a-previous-workspace).
