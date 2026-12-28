# ADR 0029 · Local catalog and viewing state in Tauri

## Decision

Keep the original read-only launch and add a separate [Organizer](../../desktop/tauri/README.md#organizer)
on macOS and Windows. The primary window owns catalog edits. Each secondary
log has its own reading position and checks that its checkout is still
granted before delivering a page. AppKit stays available.

## Authority

- The trusted launcher supplies a new, private, single-writer profile
  directory. Only a native folder choice can start a direct proposal or
  a search. A search is explicitly scoped to one approved parent.
- A direct choice may preview a family only after checking layout, exact
  generation, config and reciprocal pointers. A family is a grouping.
  No sibling is selected implicitly. A saved entry stores its exact scope.
  A metadata change can require individual review of the same location,
  admin directory, generation and scope. Replacement identities do not
  inherit existing permissions.
- macOS search skips nested repositories below a checkout and avoids
  hidden, redirected and excluded folders. Search is bounded to five
  levels, 2,000 folders, 20,000 entries and 100 markers per step.
  Continue checks the prior walk. Registration accepts up to 100 explicit
  rows per action. Recheck the root and selected metadata before publishing
  the whole batch. Reject an over-budget confirmation. A currently
  blocking worker can take longer to stop than the scan's 15-second budget.
- On Windows, ordinary Organizer uses Add Folder for direct selection.
  Only Manager Practice offers Find Repositories, a metadata-only search
  of its example root on local fixed NTFS. A marker cannot enter a
  registration batch. **Review directly…** consumes the search token before
  displaying a native Yes/No dialog on the primary window. An explicit Yes permits a new direct
  family preview confined to that root. The preview starts unchecked with
  a fresh token. No root or ongoing permission is saved by this path.
- Window sessions own cancellation and grant tokens. Native IPC receives
  verified row indices and local layout actions. The UI may display paths
  for disambiguation. It cannot submit a path, fabricate an entry or invoke
  an arbitrary Git operation. A background result cannot restore a forgotten
  entry. An unavailable root is not a request to find another checkout.
- Only a confirmed saved layout changes a space. A layout and the current
  tabs have separate orders. The target is set on the first open and on
  explicit pin changes. It survives closure of its tab. It is never a write
  approval. The selected SHA is derived from a row on a native page.
  Restoring the same tab checks the saved scope and a bounded neighborhood
  of the old location. An unresolved selection is not replaced by HEAD.

## Limits and evidence

There is no automatic family tracking, background network access or
cross-OS profile conversion. A separate, closed-profile copy rehearsal
is [required before retirement](../desktop-parity.md#legacy-profile-handoff-before-retirement).
A profile save uses an exclusive lock, a same-directory temporary file,
and comparison against the last observed file. An unrelated external
writer is not part of an atomic Git transaction. Verify local data integrity
and failure handling in the packaged application on each OS.
