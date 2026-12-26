# ADR 0014: Explicit local history checkpoints

## Status

Accepted for the macOS trial. Extends [reference history](0013-reference-history.md)
and [interest cues](0012-interest-cues.md). No CLI operation or Git write is added.

## Context

Opening a log or selecting a patch does not establish how much history a
developer reviewed. A merge can make older commits appear in a branch for
the first time. Commit timestamps, authors, issue keys and titles cannot
reliably identify those changes. One selected SHA is also insufficient for
a union of independent branch histories.

## Decision

Let the user record the complete displayed history scope after reviewing
its exact tips and explicitly acknowledging the coverage. A checkpoint
covers all ancestors of those tips, including pages that are not loaded and
rows hidden by search. It expresses the user's decision about a scope.
It does not prove that each patch was opened. Opening, searching, navigating,
fetching, reloading and closing never advance a checkpoint.

Keep history checkpoints separate from reading cursors, the pinned editor,
fetch receipts, credentials, links and work journals. Store the checkout
identity, checked-out branch, scope, root names, object IDs, peeled commit
IDs, symbolic targets, a versioned integrity check and the local save time.
The application lookup is specific to a worktree and scope. Revalidate the
worktree and admin directory identities, local family and instance, branch
and exact reference spelling in Git. Linked worktrees have distinct review
records. The two-worktree combined view has no shared checkpoint.

## Comparison

Let S be the commits reachable from the saved roots and C the commits
reachable from the displayed roots. Mark exactly C minus S as new. Each
old branch must still exist and advance by fast-forward or stay unchanged.
Each tag must retain its original object. A symbolic reference must retain
its target. Do not let reachability through a sibling branch hide a rewind.
Additional roots contribute only their newly reachable commits.

Check the candidate difference against independent positive walks. A
date-prioritized negative revision query with an early exit can report a
backdated descendant's ancestor as absent. A saved cursor outside page
one is now checked directly against a positive walk of the current roots.
Stream IDs and retain only the bounded difference on the client.

A missing root, replaced checkout, rewrite, unsupported alias chain,
shallow history, partial clone or incomplete comparison remains unresolved.
Never report zero on incomplete evidence. Do not overwrite a damaged store.
An individually unverifiable checkpoint may be replaced explicitly if the
present history is verifiable. Forget removes only the current local record.
Re-read the displayed snapshot and the local store before saving.

## Consequences

- The main log, ordering and graph stay intact. Prior tips, earlier history
  and new commits have separate labels. Cued-only navigation intersects
  the two signals without changing the complete list or the saved watch.
- The private reader bounds root data to 4 MiB, the request to 8 MiB and
  the new set to 50,000 IDs. There are separate limits of 256 symbolic
  references and 256 distinct changed tip pairs. Overflow cannot produce a
  truncated success. Large histories can take time to verify.
- This is a comparison of local graph snapshots. It does not detect a
  temporary move that returned to the same endpoints. Missing objects
  can block a comparison. This is not a content integrity scan of every
  blob, a tamper-proof audit trail or a statement about server freshness.
- See the [native walkthrough](../desktop.md#review-changes-since-a-checkpoint).
