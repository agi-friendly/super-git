# ADR 0019: Work log selection and copying

## Status

Accepted for the Super Git Log macOS trial. Extends the [history
reader](0002-desktop-history.md), [reference scopes](0013-reference-history.md)
and [Open Tabs](0016-repo-manager.md). The public CLI, Git write approvals
and Fetch transport rules remain unchanged.

## Context

A developer may need to paste a few commits into a review, compare two
histories or share a single message. Column order determines what is useful
to paste. Two repositories can contain the same object ID, and loading
another page can move a row within a combined log. A transient selection
must leave the reading position, draft, work target and remote approvals
independent.

## Decision

Allow ranges and nonadjacent selections in the Work log. Show the count
and keep a single saved cursor. While appending a page, match selected
rows by repository family and instance, exact checkout path and Git
directory, full SHA and applicable reference scope and snapshot. Reset
the batch on search, combined view, reference or checkout changes.
Clear it if a page can no longer account for every selected row.
Restore only the saved single selection on restart.

With the table focused, ⌘C copies the selected rows in display order.
Use the visible text columns in their current order. Skip the graph
drawing and include the Source label when present. Preserve the displayed
short ID and subject decorations. Replace tabs and line breaks inside
cells with spaces to keep the tab-separated rows aligned.

Offer separate commands for full IDs, undecorated subjects, a single
full message and private absolute worktree paths paired with full IDs.
Reject path output when a path contains a tab or line break. Limit
nonempty text output to 8 MiB. Preserve message line breaks. The existing
verified detail read includes the patch and its limits. Discard a delayed
message if the selection, scope or clipboard has changed. Details and
marking a link require one row. Text fields keep their native shortcuts.
Automated UI checks use a private test pasteboard.

## Fetch review

The Work shortcut and History menu request an offline refresh of Open Tabs
followed by the existing [Fetch review](0009-reviewed-space-fetch.md).
The log selection and displayed reference have no role in that request.
Start with no groups checked. Require an explicit action to attach a
one-time credential and another to start any transfer. Keep the limit of
four worktrees across all checked groups. Back to Overview closes the
review, and Close returns to Work.

## Consequences

Copied text can contain private history and paths. Choose the format
appropriate for the destination. The app uses separate workspace and
example defaults. Test an earlier closed profile on a copy and retain the
original for rollback. The Mac implementation leaves Windows behavior
unverified. See the [copy walkthrough](../desktop.md#select-and-copy-log-rows),
[review shortcut](../desktop.md#review-fetch-from-work) and
[upgrade procedure](../desktop.md#try-a-copy-of-a-previous-workspace).
