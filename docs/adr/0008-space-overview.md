# ADR 0008: Local Repo Space overview

## Status

Accepted for the macOS prototype. Extends [desktop history](0002-desktop-history.md)
and [commit inspection](0007-work-history.md). The public CLI stays unchanged.

## Context

A developer reviewing several repositories needs to see which local branches
have work to publish, which have upstream changes to read, and where the
comparison cannot be made. The local Git database cannot prove what a
server currently holds. An upstream-only commit also falls outside the
ordinary log viewer's HEAD reachability check.

## Decision

Read each of the current space's four or fewer tabs independently on request.
Use the exact worktree root and recheck known checkout identities. Report
working status separately from the comparison. Count both sides of the
symmetric difference of the two full tips. Use Git's upstream mapping,
including the special local remote `.`. Leave missing and ambiguous
comparisons uncounted. Shallow history cannot establish a complete count.

Show the local scan time and the last upstream reflog entry when it names
the observed tip. The latter can be absent, can reflect a manual update,
and may be much older than the last fetch. Never convert either timestamp
into a server freshness claim. Do not consult credentials or run a fetch.

Offer two bounded ranges per checkout, each with at most 50 commits.
Keep one row per checkout and full object ID, even for the same subject,
author and timestamp. Show the source of each patch independently of the
selected worktree and the pinned write target. A saved watch contains
only the explicit filters. Name, subject and issue patterns are navigation
aids and never create a link or establish ownership.

For an upstream-only selection, the private reader rechecks the checkout,
branch, full tips, configured upstream and membership in the displayed
range before and after loading the patch. It shares the object renderer
with history but cannot supply receipt evidence. Keep the existing HEAD
and work proof checks on their original routes.

## Consequences

- Closing the overview leaves the current log, draft and pin in place.
  Opening a worktree log explicitly returns to that checkout's HEAD history.
- The local scan is a set of observations taken at different times. Readers
  can reject drift. Files or refs can still change after observation.
- A split index, external filter configuration, submodule or warning can
  prevent a reliable working status. A safe comparison may still be shown.
- Network refresh, background polling, remote writes and full-history
  indexing are outside this decision. See the [walkthrough](../desktop.md#check-a-repo-space).
