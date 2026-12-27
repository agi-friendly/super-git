# ADR 0024: Browse the saved catalog during checkout verification

## Status

Accepted for the macOS trial. Extends [Manager navigation](0017-manager-navigation.md),
[Manager usability](0020-manager-usability.md) and [Work navigation](0023-work-navigation.md).
The [checkout verification rules](0022-checkout-verification.md) still apply.

## Context

Refreshing many checked-out folders can take seconds. A user who wants
to look up a path, arrange a space or return to a draft already has a
saved catalog. Waiting for the last checkout before allowing the first
search makes the cost of every entry proportional to the entire catalog.

## Decision

Display the current profile's saved entries and label the check in
progress. Verification of known locations is independent of Add Folders
and explicit search. Prepare empty AppKit controls for a saved catalog
while Work opens. Reuse a viewport of cells. Bind the current layout,
draft protection and history again on entry. Never preload another
log or patch to prepare the view.

Give a passive refresh up to 60 seconds, with a three-second helper
budget per location. Stop on exit. A filesystem call can delay cancellation. Retain the search boundary and saved review proof of each
scoped checkout. A refresh does not rescan saved roots.

Only the active job may deliver results. Stop, exit, new discovery,
registration and confirmed Forget invalidate earlier work. A cancelled
or expired pass cannot publish a partial catalog. Preserve the current
order and merge observations by exact path after checkout identity
checks. Preserve selection by path across a branch filter update. Write
the current session only if entries changed. Never replace live names,
membership, tabs, drafts or order with a worker's older copy.

Recheck on opening a log. Cached display data grants no permission to
write, access a remote or skip checkout verification. Missing entries
retain their original paths. This decision leaves the registration unit
and batch limits unchanged.

### Separate the two navigation controls

Left Browse changes the main view. The right Add worktrees source changes
only the candidate list. Keep one pending edit in memory when a user
leaves the editor to inspect a list. Restore the edit with its member
order, name, source and search. Require the user to resolve it before
leaving Manager. Never serialize an incomplete space into the catalog.

Saving a space updates only that named combination. Update Space copies
the proposed list into the active space without navigating. Opening a
space or choosing Create & Open changes tabs explicitly. Create Only
keeps the current layout. Retain explicit saves so a series of clicks,
a partial name or a cancelled reorder never publishes intermediate
membership. Undo for saved combinations is deferred.

### Keep a good log during a failed folder choice

An interactive Open Folder is a proposal to replace the current view.
Verify the folder before clearing the previous search, selection or
scroll position. Check the nearest marker against Git's resolved root before
reading the common directory or history. An ordinary local parent can
offer Find Repositories
without searching it. Only explicit approval opens discovery. Never
classify all Git failures as ordinary folders or display arbitrary Git
stderr in that sheet.

## Consequences

A cached branch can be old. The local check can be stopped and retried.
Ready-to-search and fully checked are separate measurements. Use
[desktop verification](../desktop.md#verify) on synthetic independent
repositories and linked worktrees, including delayed replies. The
profile schema, CLI and Git operation contracts remain unchanged.
