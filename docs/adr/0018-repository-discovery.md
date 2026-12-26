# ADR 0018: Explicit local repository discovery

## Status

Accepted for the Super Git Discovery macOS trial. Extends
[Repo Manager](0016-repo-manager.md) and updates the parent folder
behavior in [Work and Manager navigation](0017-manager-navigation.md).
The public CLI and Git write approval contracts stay unchanged.

## Context

A single project folder can hold several independent repositories and
linked worktrees. Choosing every checkout separately takes time. A parent
can also contain unrelated work, private folders, caches and Git pointers
to checkouts elsewhere. Selecting the parent alone cannot establish which
children the user wants to register.

## Decision

Preserve direct registration through **Add Folders…**. A selected checkout
uses the existing Git family lookup. An ordinary parent offers **Find
Repositories…**. Require the user to start each search. In a mixed batch
the direct registrations stand independently of a later search or its
cancellation.

### Bound the walk

Inspect local folders one component at a time. Check directory identities
before descending, skip links and stay on the same volume as the selected
root. Skip hidden, build, cache and dependency directories, application
bundles, bare repositories and Git administrative folders. Stop at the first
checkout marker on each path, even if verification fails. Do not search
within an existing checkout for nested projects.

Search at most five levels below each root. Count the root in its budget
of 2,000 directories and cap enumeration at 20,000 entries per root.
Across all requested roots, check at most 100 checkout markers and use
a 15-second search budget. Keep a total issue count and show up to 100
issue rows. Time and cancellation checks occur between filesystem calls.
A blocked filesystem operation may delay return.

### Verify each candidate

Use the private Rust catalog helper with an explicit discovery root.
Verify one exact checkout, its local instance, common Git directory and
per-worktree administrative directory. A standard linked worktree needs
reciprocal pointers within that same root. This lookup does not enumerate
siblings. Skip submodule pointers, external administrative paths, invalid
markers and unsupported Git configurations. A user can still choose a
trusted checkout directly for the normal registration checks.

Keep existing registrations separate from new candidates. A matching path
with a different checkout identity is a changed location. Retain the
original record. Permission errors and search limits can leave partial
coverage. Report skipped or unavailable entries. A missing result cannot
establish that a checkout was deleted.

### Save only the reviewed choice

Start with no new worktrees checked. **Remember Roots** saves the verified
roots without adding a checkout. **Register Selected** saves the verified
roots and the checked worktrees only. Recheck root and checkout identities,
roles and branches before publishing a single session update. Reject a
stale selection or a cancelled search. **Back** discards pending search
choices. The catalog, tabs, spaces and draft retain their independent
meanings.

Store up to 32 root paths and local directory identities in the optional
`manager.scanRoots` array. Each discovered entry records its root in
`discoveredIn`. Rechecking a known checkout can verify that exact path.
Only an explicit **Rescan** of a selected root or **All search roots**
repeats a saved search. There is no startup search, scheduled scan or
filesystem watcher. Discovery never fetches, checks out a branch or
changes the work target.

## Consequences

The results describe a bounded local inspection. A user may need to
choose a narrower parent or register a checkout directly. Search limits,
unsupported layouts and concurrent changes can affect coverage. These
checks assume trusted local tools and storage. They cannot guarantee a
consistent snapshot of a tree another process is editing.

Discovery has separate workspace and example defaults. To try existing
state, copy a closed profile, keep checkout locations fixed and retain
the original for rollback. Older writers can drop discovery metadata.
The macOS trial does not establish Windows support. See the
[walkthrough](../desktop.md#find-repositories-under-a-folder),
[copy procedure](../desktop.md#try-a-copy-of-a-previous-workspace)
and [verification commands](../desktop.md#verify).
