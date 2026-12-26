# ADR 0017: Work and Manager navigation

## Status

Accepted for the Super Git Spaces macOS trial. Extends
[Repo Manager and named spaces](0016-repo-manager.md) and preserves the
existing JSON CLI, Git helpers and approval boundaries.

## Context

Developers need room to distinguish long folder and branch names while
looking for one checkout. They need an ordered list when arranging tabs
or editing a space. Selecting several related folders can register one
Git family, and the outcome of each choice must remain clear.

## Decision

Use one window with **Work** for the log and editor and **Manager** for
browsing and arranging worktrees. Keep the order editor out of the way
until the user selects Open Tabs, changes a selection or edits a space.
Allow a verified checkout to open directly from its row while browsing.

All Repositories and Favorites group by verified Git family and instance.
Store a favorite by its main worktree path. Recent and Open Tabs list
individual checkouts in their own orders. Show exact saved membership
by checkout. A folded parent's linked count describes its children
without assigning their spaces to the parent.

Keep Add Folders explicit. Use the existing local catalog reader, never a
recursive directory scan. Report one result for each selection, including
duplicates and rejected folders. Preserve valid registrations in a mixed
batch. Show failures first so users can choose the intended folders again.
Keep these results separate from background checks of known locations.

During a switch, identify the requested log while loading and discard stale
replies. Mark temporary tab changes in both views. Preserve the work target
and its draft independently from the viewed folder and active space.
Manager actions save private profile state and grant no Git approval.

## Compatibility and limits

Super Git Spaces uses its own workspace and example defaults. The optional
favorites field allows the current reader to open a copy of a closed
Super Git Manager profile. An earlier writer could discard favorites.
Keep the original state available for rollback and leave Git folders in
place. See the [copy procedure](../desktop.md#try-a-copy-of-a-previous-workspace).

The existing 32-tab limit and separate Fetch and Work Commit limits still
apply. No automatic fetch, parent scan, checkout creation or recovery runs
on a view change. The AppKit trial has not been validated on Windows.
See the [navigation guide](../desktop.md#organize-worktrees-with-repo-manager)
for a walkthrough with disposable checkout families.
