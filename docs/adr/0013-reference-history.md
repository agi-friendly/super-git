# ADR 0013: Browse local references independently of checkout

## Status

Accepted for the macOS prototype. This extends the single-HEAD viewer in
[ADR 0002](0002-desktop-history.md). It adds no CLI action, checkout
operation, credential access or implicit fetch.

## Context

An older checked-out branch may have no recent work even when a remote
tracking branch, another local branch or a tag contains newer commits.
Presenting only the current branch without an obvious scope can make the
repository look stale. A developer also needs to keep the current draft,
work target and reading position while investigating a different history.

## Decision

Keep HEAD as the initial scope unless All Commits is requested or a saved
view is available. Provide one-click HEAD and All Commits controls, a
searchable reference browser and a shortcut to the locally cached default
branch of origin, falling back to the literal tracking name
`refs/remotes/origin/main` if available. The displayed date describes the
cached commit. It does not establish server freshness.

Keep the actual checkout page and verified work target separate from
the read-only reference timeline. Selecting a ref never sets a target.
The target and its staged and working versions keep their existing checks.
Comparing two worktrees remains a separate HEAD-only operation.

The reference reader enumerates full names under `refs/heads/`,
`refs/remotes/` and `refs/tags/`. It compares names byte for byte.
The UI can display a short label but cannot pass it as a revision
expression. Distinguish a tag's original object ID from the commit it
peels to. Show unsupported tags without opening them as history.

All Commits walks the union of the current checkout's HEAD and distinct
commit tips from the eligible catalog in topological order. Other namespaces
and reflog-only objects are outside the scope. A commit reachable from
several roots appears once, with the matching names. Use actual parent
IDs to carry graph lanes across page boundaries.

## Consistency

Bind each read to the verified root, Git directory, family, local instance,
checked-out branch, HEAD, shallow boundary and selected scope. A named
view binds its own ref object, peeled tip and alias. All Commits binds the
eligible catalog. Check inputs again after the walk. A changed snapshot
cannot supply continuation rows. Reject grafted histories.

Keep a full-ID bookmark for each scope and a separate HEAD bookmark per
checkout. On reopen, resolve the current scope again and restore only the
exact commit if still reachable. If a name disappeared or a selected
commit no longer belongs to that history, require an explicit selection.
Never substitute another branch with the same short name.

Reference details verify the original page and snapshot before and after
loading a first-parent patch. They do not prove a work receipt. Path cues
use the same range. Explicit links retain the original scope name alongside
the checkout and full SHA, and recheck reachability when opened. Group
membership continues to use repository identity and commit ID.

## Limits

The catalog and each history page have separate 8 MiB output limits.
The shallow boundary file is limited to 1 MiB. Unsupported names, unreadable
objects or concurrent updates can require reload. This is a local snapshot,
without live polling. See the [walkthrough](../desktop.md#browse-branches-and-tags).
