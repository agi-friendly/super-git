# ADR 0003: Review one worktree's staged changes and commit locally

## Status

Accepted for the macOS prototype. This follows the
[initial CLI decision](0001-cli-first.md), the [read-only history trial](0002-desktop-history.md)
and the [preview proposal](../internal/plans/2026-12-26-commit-preview.md).

## Context

People need to compare a past change in another repository while writing
a message. A file checkbox cannot distinguish the version already in Git's
index from later edits on disk. The CLI's existing staging action requires a
clean index and covers all resolved changes. It cannot express this workflow.

## Decision

Use one pinned checkout, one message and the complete existing index.
Keep history browsing and Repo Space shortcuts independent. The reader
remains read-only. A separate private helper accepts typed preview and
execute requests. It accepts no command strings. The public CLI stays
unchanged.

A matching selection, a complete review, an explicit acknowledgement and a
freshly revalidated plan are all required. Show the staged patch against
the parent and the excluded edits against the index. List untracked names
without reading their contents. Block unsupported hooks or signing instead
of silently bypassing them.

Hold the checkout's index lock. Build the tree from a private copy, verify it
against the index and check the candidate commit's parent, tree, identities
and exact message, adding a final newline when missing. A prepared Git ref
transaction checks the old object ID and locks the branch and HEAD. Recheck
the symbolic target and the entire plan before authorizing the ref update.

Keep a local intent record before creating objects and save the candidate
ID before moving a ref. Require a positive result and verify the new HEAD
and unchanged index before reporting success. See [failure handling](../safety-model.md#desktop-local-commit)
for uncertain outcomes.

## Consequences

- The prototype creates no stage, push, amend, merge or automatic undo action.
- Independent worktrees may share repository refs. Block a target branch
  checked out in multiple places. A successful commit is visible to the
  family through that one branch ref.
- Use trusted repositories and a filesystem that supports the required
  locks. Git locks coordinate cooperating writers. They cannot prevent
  arbitrary changes to working files. A late edit cannot enter the frozen
  tree through this workflow.
- A failed execution may leave an unreachable object or a pending receipt.
  No automatic rollback or retry is attempted after an uncertain write.
- Partial-index selection, multi-repository execution, related-commit links
  and generalized command history need separate decisions.
