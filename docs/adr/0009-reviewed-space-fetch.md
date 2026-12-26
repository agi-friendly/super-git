# ADR 0009: Explicit local fetch for Repo Space

## Status

Accepted for the macOS trial. Extends [Space Overview](0008-space-overview.md)
with a separate, opt-in operation. The JSON CLI contract stays unchanged.

## Context

A cached upstream comparison is often the first step in reviewing a set of
repositories. It cannot establish whether the remote changed. Several
worktrees may share one object store and the same tracking ref. Running a
configured fetch in each checkout could update additional refs, follow tags,
prune, run configured commands or prompt for credentials.

## Decision

Keep Overview and Refresh Local offline. Open a separate review. Group the
current tabs by repository family, local instance and remote. Only a single
standard remote named `origin` with a canonical absolute path to a local
bare SHA-1 store is eligible in this version. Reject unsupported settings
and transports. No user credential or network transport is needed.

Preview checks out no files and does not receive objects. The helper
validates the client and the local bare directory and binds an approval ID
to the exact checkout identities, local branches and tips, remote mapping,
configuration, tracking tips and source directory identity. Inspect the
source branch contents only after explicit confirmation. The review
authorizes fast-forward updates or a new tracking ref within that scope.
The client wildcard refspec never serves as a publication instruction.

For each approved group, construct a private bare sender from validated
local data. Advertise only the selected source heads. Use Git's file
transport to fetch into a second, isolated bare repository. Disable hooks,
tags, pruning, submodules, maintenance, commit-graph writes, FETCH_HEAD and
lazy fetching. Discard diagnostics. Validate the objects and the resulting
tips. Compare each tip to the original tracking commit and refuse rewrites.
Report arrivals as the commits reachable from the new tip that were absent
from the previous tip. First observation includes all reachable history.
The patch list shows at most 50 commits per ref.

Import the verified pack without overwriting an existing object file.
Guard each reviewed local branch and HEAD with a separate prepared,
verify-only transaction. These guards are released without commit to avoid
creating HEAD reflog entries. Prepare the direct tracking updates with an
expected old ID or an expected absent ref. Recheck the review with the
locks held. Commit only the tracking transaction, then reread the tips.
An interrupted receive can leave unreferenced objects. Never delete a
pack to compensate for an uncertain result.

## Outcomes

- Each group has its own outcome. A definite failure can leave a successful
  sibling group in place. No cross-repository transaction or undo is offered.
- Stop finishes the current group and skips queued groups. A lost response
  stops the queue. A new review always starts with empty checkboxes.
- Store the latest attempt per local instance and upstream in the private
  desktop directory. Save unconfirmed intent before starting the writer.
  A timestamp describes this app's observation. It provides no guarantee
  about changes after that observation. Never persist credentials, source
  URLs, command arguments, patches or approval tokens in this record.
- Incoming history and arrivals answer different questions. An arrival
  can already be in HEAD. Use the existing local history readers for
  inspection, without creating work links or claiming receipt evidence.
- The trust boundary includes the installed Git tools, local filesystem
  and operating system. Absolute local paths can reside on mounted volumes.
  The trial does not attest mount locality or defend against an attacker
  controlling the host or replacing directories during filesystem calls.
  Use only trusted local storage. HTTPS, SSH, credential handling, background
  refresh, pull and push remain separate decisions.
