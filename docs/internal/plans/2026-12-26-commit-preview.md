# Proposed first commit preview

**Historical proposal.** [ADR 0003](../../adr/0003-local-commit.md) records the
implemented scope and [the desktop guide](../../desktop.md) describes how
to test it. The following proposal predates execution support.

Keep the existing CLI stage operation separate. It requires a clean index
and covers all resolved changes, so it cannot represent a choice of paths
made alongside existing staged work.

## First experiment

Preview a commit for **one pinned worktree, using the complete existing index**.
Let people review what is staged right now, including changes they staged
outside this app. Show the draft picks beside the actual index. If these
differ, stop at an explanation. A path checkbox cannot identify a file version.

| Live Git state | Candidate content | What to explain |
| --- | --- | --- |
| Staged only | Index entry, mode or deletion | Show the staged diff against HEAD. |
| Staged with further edits | Index version only | Show both diffs separately. The extra edits stay outside the candidate. |
| Unstaged only or untracked | None | Keep the path in the draft and explain why it is excluded. |
| Staged path outside the draft | Present in the index | Block confirmation until the entire scope is reconciled. Never silently include it or unstage it. |
| Conflict, ambiguous path or missing checkout | None | Block the action and preserve the draft. |

Keep partial selection, initial commits, detached HEAD, in-progress operations,
submodule changes and simultaneous commits across roots outside this first
experiment. A future path-specific plan needs its own rules for preserving
unrelated staged work and partially staged files.

## Inspection and preview

1. Resolve the pinned family, root, per-worktree Git directory, branch ref and
   full HEAD again. A log tab, search result or combined row has no authority
   over the target. Block on target drift.
2. Bind a new typed preview to the exact parent, message bytes, author,
   signing and hook policy, index contents and modes, and working-copy
   differences for the reviewed paths. Treat an empty message or empty index
   diff as blocked. Do not modify the index to build the preview.
3. Show the target name, disambiguating location, branch, full parent, staged
   changes and excluded edits together. Changing the target, content or
   message invalidates the preview. A status code alone cannot identify
   changed bytes.
4. Require explicit confirmation against the particular plan and worktree.
   Repeat all checks immediately before any future execution. Refuse stale
   plans. Never reuse an earlier confirmation after recomputing one.

## Before allowing execution

Prove the commit can be made from exactly the reviewed index and parent while
respecting hooks and signing and detecting concurrent edits. Confirm the new
commit's tree, parents and branch tip. Record a local intent before a write
and its observed outcome afterward. If the outcome is uncertain, retain the
draft, report the observed state and block automatic retries. Never promise
automatic undo or publish a ref. A separate decision and implementation
review must precede any write capability.

The first tests should cover partial staging of one file, unselected staged
changes, index or working-copy edits that leave status codes unchanged,
branch switches, linked worktrees sharing paths, a failing hook and a
process interruption after the ref moves.
