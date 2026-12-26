# ADR 0005: Explicit local links between commits

## Status

Accepted for the macOS prototype. This implements the navigation follow-up
in [ADR 0004](0004-selective-staging.md). Commit execution remains scoped
to one checkout.

## Context

One change can involve several independent repositories. A developer reading
one log needs the exact other commits later, without reconstructing the work
from message wording or timestamps. A linked checkout can move or disappear.
A different clone can occupy an old folder and contain identical Git objects.

## Decision

Save a named local group only after the user chooses its members. Each group
has an independent UUID and at least two distinct endpoints. A commit may be
a member of several groups. Looking up membership from any endpoint yields
the same group. A mark can survive a restart but is not a relationship.

Each endpoint has two parts.

- **Identity.** The family ID based on the canonical Git common directory,
  its local filesystem instance token and the full commit object ID. The
  current implementation hashes the Unix device and inode numbers plus
  creation time when available. Sibling worktrees share this identity.
- **Navigation.** The canonical root and per-worktree Git directory identify
  the checkout to open. Saved labels are for display. They never establish
  membership or authorize operations.

The locator rejects revision syntax, abbreviated hashes and non-commit
objects. It disables lazy fetching and replacement objects. It checks the
local object, reachability from that checkout's current HEAD and the exact
ID returned with the subject. It checks the checkout, instance, branch and
tip again before returning. Opening a row performs another verification.
A group can still be inspected when one destination is unavailable.

Keep the records in a private, versioned file next to the desktop session.
The session lock serializes writers. Replace the file atomically after
validating an edit. Do not store commit text, authors, patches or remotes
in the link file. Do not add trailers, notes, refs or files to repositories.

## Consequences

- A missing path, changed identity, absent object and object outside the
  current history have distinct states. No lookup checks out a branch,
  fetches data or maps a rewritten commit to a new SHA.
- A user can explicitly change the saved checkout from a verified sibling
  carrying the same commit. A new clone or changed SHA needs a new explicit
  association. Group removal affects only the local metadata.
- This identifier is intentionally machine-local. Copying the metadata to
  another device is unsupported. Moving a repository or remounting a disk
  can invalidate it. Reuse of filesystem identifiers, especially without
  creation time, or replacement of content inside a preserved Git directory
  can defeat this distinction. The token is a consistency check, not a
  globally unique repository identity.
- Two independently approved commits can be linked from their successful
  receipts. There is no batch write, shared transaction or automatic retry.
  A future coordinator would need per-repository outcomes and explicit
  handling of partial success before adding successful receipts to a group.
