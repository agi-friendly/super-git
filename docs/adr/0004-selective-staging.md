# ADR 0004: Stage working versions and commit selected index entries

## Status

Accepted for the macOS prototype. This extends the complete-index workflow
in [ADR 0003](0003-local-commit.md). Public CLI commands keep their original
contracts.

## Context

One checkout can hold a partially staged file, a separate staged task and
new working files. Choosing paths alone does not say which version of a
partially staged file belongs in a commit. Rebuilding the entire index from
disk risks including unrelated edits.

## Decision

Make two independent approvals. Stage the chosen working versions into the
pinned checkout. Then review and commit only the chosen index versions.
Users who already have the right versions staged can skip the first operation.
Cancelling a commit leaves any previously approved staging intact.

| File state | Initial version | When included |
| --- | --- | --- |
| Staged only | Staged | Commit the index entry. |
| Staged with later edits | Staged | Preserve the working edits. Choosing Working requires a separate acknowledgement of the replacement. |
| Unstaged edit, deletion or untracked file | Working | Review staging first. |
| Conflict or multiple states at one path | Unavailable | Resolve separately, then reload. |

Flat and Tree are projections of the same draft. A folder represents
individual Git paths, including children hidden by a collapsed folder.
Filtering limits bulk actions to matches. Existing version choices survive
expanding a partial selection. All selections are private to the draft until
a reviewed operation succeeds.

## Staging

The private staging helper runs literal Git operations using a temporary
index and object directory. The existing object database is read through
Git alternates. Preview compares the original and proposed index trees and
requires the entire delta to equal the requested working paths. It refuses
silent unstaging. The plan binds the checkout identity, branch and parent,
raw index, selected file contents and modes, proposed tree and patch.

Rebuild under the index lock and prepare a verification-only ref transaction.
Store the reviewed blobs by ID, back up the previous index, record intent and
recheck the working files and index immediately before the atomic replacement.
Keep the lock until verification and the local receipt are complete. Staging
never moves a branch. A failed attempt can leave unreferenced Git objects.

Preserve the original index timestamp when copying it. Git relies on that
timestamp to notice same-size edits made within its timestamp resolution.
When preparing the real replacement, preserve Git's resulting timestamp too.
A staged patch is read with an empty working directory so Git cannot
substitute a working file with matching stat data for the staged blob.

## Committing

The desktop explicitly requests the selected scope. A request without that
scope still requires reconciliation with the entire index. A subset uses
a private index populated from the reviewed parent. Apply only the selected
stage-zero object IDs and modes, including deletions. Verify the complete
candidate tree delta against the exact raw staged records before publishing
the existing guarded local commit. Never rewrite the live index in this step.

The two writes have separate receipts. They do not form an atomic group.
A later working edit remains on disk. Other staged changes remain staged
against the new parent. See [operation limits and recovery](../safety-model.md#desktop-selective-staging).

## Follow-up

Prefer explicit local links between successful commits before coordinating
several writers. A link would identify each endpoint by repository family
and full object ID. Record the user's grouping intent and show unavailable
endpoints after rewrites. Shared messages and close timestamps cannot establish
a relationship. Multi-repository execution will need separate previews,
results, recovery and retry eligibility per checkout.
