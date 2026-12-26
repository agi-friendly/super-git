# ADR 0011: Incremental HTTPS fetch from verified upstream tips

## Status

Accepted for the macOS trial. This changes the full-transfer-only behavior
of [ADR 0010](0010-reviewed-https-fetch.md). Review, TLS, one-time credentials
and the [guarded tracking transaction](0009-reviewed-space-fetch.md) remain
in force. The local bare transport and public CLI keep their contracts.

## Context

A small new commit can sit on top of a history larger than the response
limit. Repeating the entire pack wastes bandwidth. Unrestricted negotiation
could expose a developer's unpublished commits to a server. Even a local
tracking ref can be edited manually or carried over from a different origin.

## Decision

The helper derives a proposed base from a current, exact tracking ref.
Use it only when a private record matches the repository family, local
instance, reviewed origin and trust binding, full upstream name and exact
tip. The local branch name and local HEAD are never a source for a have
line. An input request cannot supply a have list or its own evidence.

After verified publication or an independently checked unchanged result,
save an opaque match value in the desktop profile. The input includes a
random per-profile salt outside the record directory. Store neither URLs
nor candidate object IDs in those new records. The existing activity journal
is display-only. The trust boundary includes the user account, desktop
profile and installed executables. These files cannot authenticate a host
against its own operator.

All selected upstream refs must qualify together. Approval covers both
the scope and the eligibility decision. Revalidate after advertisement and
local verification, before any POST, and keep the existing checks before
publication. Never silently change transfer mode or retry after rejection.

| Observation | Request |
| --- | --- |
| All advertised tips equal local tracking tips | Validate complete selected histories locally. Finish after GET, including on a new profile. |
| Tips differ and every prior tip is proven | Want the changed tips and offer only distinct, approved prior upstream tips. |
| Tips differ and any evidence is missing or invalid at review | Request complete selected histories with no have lines, subject to the existing limit. |
| Evidence or settings change after approval, or a proven base cannot be validated | Stop and require a new review. |

Construct a temporary bare repository from only the approved old histories
with no thin packs, delta reuse, tags or unrelated branches. Use it as the
private receiver's only alternate. Never give the receiver access to the
whole client object store. Require an acknowledgment of a proposed base
for an incremental response. Check every ACK and reject duplicates,
unoffered IDs, truncation and trailing bytes.

Validate the received pack with Git, check the indexed object IDs against
the approved revision walk, verify connectivity and reachability, and
require each branch to fast-forward independently. An old tree or blob can
be reused by a new commit. An unrelated or redundant full history is not
a valid incremental response. Import only the incoming pack. No additional
pack is needed when Git proves a fast-forward to objects already present.

## Consequences

- Report advertisement and POST body lengths separately, including actual
  Git pack bytes and object count. Do not count TLS or HTTP headers.
  A GET-only result has zero pack bytes and still receives an advertisement.
- A current clone can establish its first evidence without downloading
  a large history. A behind clone with no verified base can still exceed
  the 64 MiB response limit. The private local baseline is bounded to
  512 MiB of uncompressed non-delta pack and index. It requires local
  CPU, disk space and a history walk, including for unchanged results.
- Rewrites, shallow histories, missing objects and unsupported responses
  can block a fetch. No automatic ref movement, pruning or user credential
  reuse is introduced. A failed evidence save does not undo a confirmed
  update. Future reviews can fall back to the bounded full path.
- [The walkthrough](../desktop.md#compare-incremental-transfers) measures
  three explicit approvals against a disposable HTTPS server.
