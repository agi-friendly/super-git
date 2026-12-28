# Committed Blame integration slice

The shared Files viewer can request last-change attribution on the
current committed text preview. It uses the existing revision command,
isolated reader and cancellation budget. No new permissions are needed.
Verify the packaged application on each supported OS independently.

## Ownership

- The host keeps the selected checkout, member generation, full commit
  ID, snapshot and raw path token. The renderer supplies only the current
  viewer ticket and an inclusive range or null.
- A regular committed blob preview establishes the ticket. The revision
  worker calls the Rust reader in a private bare directory. The process
  uses the verified local object store with no live index, working tree,
  original config, external diff, text conversion, user mailmap, lazy
  fetch or replace refs.
- Before publishing, the host rechecks the requested checkout, scope,
  revision, token, pending generation, range and exact displayed text.
  It rotates the ticket and returns only display labels for paths.
  Origin IDs do not authorize another navigation or any Git write.
- The renderer matches the current selection and bounds. It uses text
  nodes for metadata and source content. Closing Files drops the
  pending request. Reopening or changing the selection invalidates
  the previous result.

## Limits

The reader supports up to 256 KiB per committed blob, 2,000 lines,
16,384 entries in the object store and 4 MiB of porcelain or serialized
attribution data. The Git blame subprocess has a 15-second deadline
inside the existing worker cancellation budget. Linked checkouts,
shallow history, symlinks, gitlinks, binary or invalid text and
unverifiable objects can prevent attribution. Repository checks
are observations under a trusted user account.

## Reading a range

A range reports the last change Git assigned to each line in the
selected snapshot. It does not enumerate every edit, follow deleted
lines or guarantee a unique mapping through merges, renames and
repeated lines. In Practice, the separate [Trace changes](RANGE-TRACE-PREWORK.md)
action shows Git's line changes, boundaries and uncertainty.

## From line origin to file history

Use the current viewer ticket and selected child index to request file
history. The line's full origin commit ID is only a local match hint.
Highlight every matching parent edge in native order, including when
two parents give different patches. Never send the origin label or ID as
an argument or substitute an unrelated comparison if the origin is absent.
Only an explicit click on a row grants a comparison by its current index.

History invalidates the native blob ticket. Back uses the current ticket
to browse the same entry and the newly issued ticket to read the original
range. Verify the selected checkout, revision, entry, line and full
origin again before restoring focus. Discard both steps on cancellation.
An uncertain read clears the prior content. No working file or new log
scope is opened.

## Verification

Run the web tests, nested Rust tests and packaged
`tests/verify_blame.py` check from the [build guide](README.md#verify).
The Python check uses a private worker pipe and three real synthetic
revisions, then checks the linked control. Manager Practice exercises
the actual Files route, ticket rotation, rejection and cancellation
inside a hidden webview. Repeat independently on both supported hosts.

The packaged Practice check opens a committed line, inspects its root
comparison and returns to the same Blame row. Manager also exercises the
round trip on restart before checking the saved draft. The separate
`tests/verify_file_investigation.py` calls the packaged worker on a generated
merge with Korean names and CRLF. It checks three line origins, explicit
parent patches, an exact rename and an ambiguous history stop. This worker
check does not exercise native window controls or a physical keyboard.

## Native integration acceptance checklist

- Current visible Files blob -> Blame; selected revision differs from checkout
  HEAD, exact old text and SHA; HEAD Files uses its separate frozen anchor.
- Switch tabs/ref, close viewer, or supersede range while worker pending:
  no stale output, no path/selection leak, worker process cancelled.
- Real synthetic rename, line shifts, CRLF/repeated lines/Unicode names,
  merge parent attribution and empty/binary/symlink/huge controls.
- Renderer sends only ticket and bounds. Forged raw path, token, SHA,
  worker command or stale ticket denied. Output has no raw token/host path.
- Native object-store and scope refusal before successful publication; no
  changes to staged/worktree/refs/index bytes. No network access.
