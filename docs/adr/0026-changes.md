# ADR 0026: Inspect the two sides of a pinned change

## Status

Accepted for the macOS trial. Extends [whole-file selection](0004-selective-staging.md)
and [filter isolation](0021-desktop-filter-safety.md).

## Context

A user can read repository B while preparing a commit in A. A single
path in A may have a staged edit and additional working edits. Resolving
a diff from the active tab, or changing the draft version when the user
switches comparisons, would make the commit difficult to predict.

## Decision

Keep one pinned editor, message and draft selection. Replace only the
log pane during inspection. A refresh reads the target again. An explicit
file and side request contains the exact checkout, HEAD, branch, local
instance, generation and Git status record. It never contains an approval
or the message. Compare unmodified UTF-8 path bytes. Refuse uncertain
metadata and ambiguous rows. Carry the original name for a rename.

The private Rust reader checks the isolated status and the selected
change around the read. Staged comparison uses the index and an empty
working directory. Working comparison checks regular files without
following links. New files show raw text with an untracked label.
The Git view verifies the index and filter settings again. AppKit discards
responses for replaced selections and keeps the saved draft version visible.

## Consequences

A displayed patch is an observation at read time. A later editor save
can make it stale. Existing staging and commit plans independently review
and validate the selected versions. Working means the whole file. Hunk
selection and unstaging need separate safety contracts. Existing refusal
policies still apply even if the file can be inspected.

The JSON protocol and comparison rules live in the Rust core. The native
working-file adapter currently requires Unix support. Windows needs its own
checkout identity and file-access validation before exposing this reader.
