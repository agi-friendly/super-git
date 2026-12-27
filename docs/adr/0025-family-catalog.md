# ADR 0025: Track approved local worktree families

## Status

Accepted for the macOS trial. Extends [discovery](0018-repository-discovery.md),
[continued searches](0020-manager-usability.md), [checkout verification](0022-checkout-verification.md)
and [Manager refresh](0024-responsive-manager.md). The public CLI,
Git write plans, Fetch and authentication contracts are unchanged.

## Context

A repository can have many short-lived worktrees in a neighboring folder.
A search of that folder cannot follow arbitrary pointers outside its root.
At the same time, asking the user to register every new worktree of an
already trusted repository undermines the purpose of the catalog.

## Decisions

### Separate one-time selection from continuing consent

A direct Add Folders selection permits the existing family read, including
Git's sibling list. Review proposed additions before a second read and
registration. Ordinary discovery keeps its original boundary and starts
with nothing checked. Select Family groups exact verified rows by family
and local instance. Neither action opts into future additions.

Track Family starts from a specific verified main or linked checkout. The
user reviews direct parent folders, previews the actual worktrees, and
confirms a fresh check of that inventory. An approval binds the anchor,
parent identities, scope mode, settings, admin records, branch metadata
and working folder generations. No alias or branch identifies a checkout.
An individual registration retains its own search root and review proof.
Unknown settings that require individual review cannot authorize a family.

### Bound the family read

The private catalog helper checks an exact primary and its standard
worktree admin slots. Require the same local volume, reject symbolic
detours and verify reciprocal pointers, per-worktree settings and common
identity. Use a single isolated `git worktree list --porcelain -z` for a
complete family. Reconcile its paths, branches, detached state, locks and
prunability with the verified records. Recheck the snapshot before
publication. A result is local evidence at a point in time. Filesystem
reads and Git commands do not form one atomic transaction.

A full preview fails if any endpoint is outside the proposed parents.
With **Exclude worktrees outside these folders**, classify such slots
lexically from their admin pointers without following or returning the
excluded paths. Bind those slots to the decision too. If any slot is
excluded, avoid the broad Git listing entirely. Use isolated path queries
for each included live checkout. Preserve missing records without guessing
prunability. Invalid pointers, configuration and changed identities remain
blocking. These scopes govern catalog discovery and refresh. Explicitly
opening a trusted checkout still uses the regular Git history reader.

### Preserve work across refresh

Store the opt-in and the first verified member generation in the local
profile. A member generation binds its exact folder and Git directory
to local filesystem identities. Refresh once per active family on Manager
entry or explicit Refresh. Previously scoped entries also recheck their
own approvals. Keep the cached list usable, cancel obsolete work and
apply observations in current order. Do not add tabs, rewrite saved spaces,
choose targets or transfer drafts. Keep unavailable or replaced members
visible. A forgotten row stays excluded until explicitly restored.
Pausing stops additions and passive family checks. Reopening a tracked
checkout still validates its identity. Forgetting a main checkout pauses
remaining members. Removing the final registration clears the rule.

Trust at most 32 direct parent folders and 100 worktrees per tracked
family, including the primary and excluded slots. Verify the current
member again before a tracked draft enters review or execution. Never
treat family consent as write approval.

### Continue registrations in the same review

Keep the 100-marker search step and the separate limit of 100 registered
checkouts per confirmation. Preserve explicit choices across Continue.
Queue all eligible worktrees on request. Keep the family crossing the
cutoff together in the next approval when it fits. Split an oversized
family if necessary for one-time registration. Recheck and save each
batch independently. Earlier saves survive later errors and cancellation.
Only remaining choices can be submitted again. Never infer that a skipped
or missing worktree has been deleted.

## Compatibility

Profiles without tracking retain their existing selection and gain no
automatic opt-in. Test on a copy of a closed profile. Retain the original
profile for rollback. An older app can discard tracking data and cannot
enforce its generation checks. See the [desktop guide](../desktop.md#track-a-worktree-family).
