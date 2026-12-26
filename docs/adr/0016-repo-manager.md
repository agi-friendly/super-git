# ADR 0016: Repo Manager and named spaces

## Status

Accepted for the macOS development build. This updates the four-tab
assumption in [ADR 0008](0008-space-overview.md) and isolates the new
profile from [the previous trial](0015-unified-trial.md). The JSON CLI
and Git approval contracts remain unchanged.

## Context

A developer may open one checkout first, then return to different sets of
main and linked worktrees throughout the day. A shared checkout can belong
to several sets. Sorting by name loses the user's arrangement. Inferring
a worktree from a branch or folder label can direct a draft to a different
checkout, especially after a branch rename or a local clone replacement.

## Decision

Keep three kinds of local state distinct.

- **All Repositories** records registered worktrees. The private Rust
  catalog reader verifies the selected checkout and its Git worktree
  relationships. It uses the common directory identity, local instance,
  canonical path and per-worktree administrative directory. The desktop
  UI groups main and linked entries, searches collapsed children and shows
  paths to distinguish equal labels. Unavailable saved paths stay visible.
- **Open Tabs** holds the ordered list in the current window. The first
  folder can open a log without a named space. Temporary changes persist
  across a restart and never replace a saved list implicitly.
- **Repo Spaces** stores named lists in user order. Each space has an ID,
  ordered member paths and a last viewed member. Users can save the current
  tabs or create a space from an independent selection. Filtering preserves
  the selection. Cancelling creation leaves no empty space. Registration
  and explicit changes to sidebar order are saved independently.

Opening a space replaces Open Tabs and restores its last viewed member
when still included, otherwise its first member. A missing member keeps
its identity. Do not open a substitute. The pinned editor stays on the
first opened checkout until the user explicitly changes the work target.
Warn when that target is outside the current tabs. The draft and selected
file versions stay with their original worktree.

Tab and space actions update private application state only. They neither
create worktrees nor run checkout, fetch, stage, commit or rebase. Closing
a tab and removing a member never delete a folder or change another space.
The current UI supports up to 32 open tabs and 32 members per space.
Overview limits local reads to four at once. Explicit Fetch accepts at most
four worktrees across checked groups and never splits an oversized group.
Work Commit requires two to four distinct repositories with one checkout
each and separate approvals.

## Compatibility and limits

Super Git Manager uses separate application, workspace and example paths.
The optional manager data extends the session while the prior ordered path
list supplies Open Tabs. Test compatibility on a private copy of a closed
profile. Keep repository paths unchanged. Use the original profile with
the original app for rollback. A state copy isolates drafts and layout,
but the repositories it references remain shared.

The catalog is local to this profile. Registration does not scan parent
directories, import another client's settings, repair disconnected folders
or create worktrees. Windows behavior remains unverified. See the
[desktop guide](../desktop.md#organize-worktrees-with-repo-manager) for
the two-space walkthrough and [profile procedure](../desktop.md#try-a-copy-of-a-previous-workspace).
