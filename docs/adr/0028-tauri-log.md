# ADR 0028 · Start the shared desktop with a read-only log

## Decision

Adopt Tauri for incremental macOS and Windows desktop work. Keep AppKit
as the working baseline, including the existing trial, drafts and review
flows. Start with the [local log](../../desktop/tauri/README.md). Keep its
Cargo project independent so building the core and CLI needs no desktop
SDK. The core remains the source of Git policy.

## Why

The two desktop platforms need the same navigation, text handling and
graph semantics. Both can run a local webview, but input and focus behavior
can differ. Start with strict TypeScript, a virtualized grid and a bounded
history model. One build-time dependency is enough for this slice. Revisit
the component layer when the live views share more state or the rendering
cost warrants it. Measure the same commits on both hosts.

## Boundaries

- Practice generates local histories once outside the development checkout.
  Each launch validates that data. A separate folder launcher takes an
  explicit selection. Neither imports a previous profile.
- Reject linked families, indirection, aliases, unknown settings, unsupported
  layouts and unavailable readers. Verify an exact standalone root and
  its single available catalog entry. Bind the checkout and admin directory
  generation and configuration to the launch. Recheck the native grant at
  read time, compare the exact catalog and metadata identities, and verify
  again before returning a result. No status read is requested.
- Each read runs in a fresh child with isolated environment and a bounded
  pipe. The host cancels a superseded job and ignores late responses.
  This detects changes at checks. It cannot freeze a directory against an
  external writer between system calls.
- Only bundled content gets the named log commands. The native host owns
  the root, effective identity, observed ref names, snapshot and navigation
  tickets. A continuation checks the next SHA and ordered parents. The
  display independently checks the graph boundary and keeps original text
  while normalizing search keys.
- Each window has independent requests and selections. The renderer cannot
  open arbitrary windows or URLs. No generic filesystem, clipboard, process,
  network, credential or Git execution interface is granted.
- A local historical selection is never an approval. Files will require a
  server-verified selected row and exact path tokens. Any future changes
  or writes must preserve the independent pinned target and pass their
  own platform review. No persistent session migration is part of this decision.

## Acceptance

Compare released binaries with Git on fixed merge histories, including
short tail pages, re-entry, cancellation and checkout replacement. Verify
invariants before and after reading. Native keyboard, composition and
accessibility checks remain distinct from automated webview event replay.
See the [repeatable checks](../../desktop/tauri/README.md#verify).
