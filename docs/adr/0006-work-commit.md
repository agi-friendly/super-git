# ADR 0006: Work Commit across independent repositories

## Status

Accepted for the macOS prototype. This coordinates the existing [selected
commit](0004-selective-staging.md) operation and publishes successful results
to [Linked Work](0005-linked-work.md). The public CLI remains unchanged.

## Context

One task may span several repositories. Each checkout has a separate index,
branch, signing policy and failure boundary. A retry that repeats an already
successful command could commit unrelated work. A lost process response also
cannot tell the app whether a branch moved.

## Decision

Allow one active named run with two to four distinct repositories selected
from Repo Space. Use one checkout per repository. The user stages files
before preparing the run. Each target binds the checkout, repository
instance, parent, branch, chosen paths and message. A shared message is
optional. Preserve an individual draft's unused text on success.

Require a separate fresh inspection, staged patch and approval for every
remaining target. The plan includes the work UUID, so matching inputs in two
runs cannot share a receipt. Approvals live only in memory. The final
button launches the approved operations sequentially in the displayed order.
Each call uses the existing guarded single-checkout writer. There is no
cross-repository atomicity. Stop on the first failure or uncertain outcome.
Do not push, roll back earlier results or launch retries automatically.

## Journal and recovery

A private journal under the session lock persists the current run. Replace
and sync it before sending each writer request. Persist a result before
starting the next request. A storage failure halts execution.

| State | Permitted next action |
| --- | --- |
| Needs review | Inspect this checkout and approve its current plan. |
| Approved | Execute only after all remaining targets are approved. Closing the sheet discards approvals. |
| Executing | Wait for the one writer. On restart treat the outcome as uncertain. |
| Committed | Show the verified receipt. Never submit this target again. |
| Failed | The preview failed or the writer reported a verified pre-publication refusal. Reinspect before trying again. |
| Uncertain | Check the receipt without writing. No retry or further commit is permitted during uncertainty. |

A completed receipt must match its checkout and work UUID binding, the
current branch tip and the actual Git object's ID, single parent and tree.
The binding detects misplaced records in a trusted local environment. It
does not authenticate an untrusted machine. A pending record, missing proof
or later branch movement can prevent reconciliation. After an unsuccessful
check the user may inspect Git manually and explicitly archive the run as
unresolved. This never converts uncertainty to success.

## Relationships

When a sequence stops with at least two successes, recheck their receipts
before creating or extending the local group. Its ID is the run UUID.
Titles and timestamps do not establish membership. A link failure leaves
Git results intact. Retry saving the links independently, or archive the
unlinked result. A manually removed group or changed membership must not
be silently restored. A user can follow a completed group from the result
window or from any of its linked commits.

## Limits

This scope does not include automatic staging across repositories, a
background queue, multiple simultaneous runs, remote publication, cross-device
recovery or a guarantee that all repositories can commit. The initial
preparation fixes the targets. If a branch or draft no longer matches, end
the run, preserve its results and prepare a new work item for the remaining
checkouts only.
