# ADR 0002: Read-only desktop history

## Status

Accepted for a prototype. The choice of desktop framework remains open.

## Context

[ADR 0001](0001-cli-first.md) established a Rust core and a CLI that can
validate Git writes independently of a window. That foundation now supports a
small part of roadmap Stage 11. We need to see whether someone can browse a
second worktree, close the app and resume the first task without confusing
the log with the work target.

## Decision

Bring a read-only history window forward. Preserve the public CLI, JSON
envelopes, opt-in human rendering and action-specific rules for preview,
execution, recovery and undo. The prototype adds a private reader for a new
read operation. It leaves the history-edit range limit at 100 commits.

For this macOS trial, use Swift and AppKit. A native table provides keyboard
navigation, scrolling, text selection and accessibility controls. A small
custom view draws the graph. Parent IDs remain available as text. The
local build uses the existing Cargo lockfile, system Git and the macOS SDK
without a new package manager or an account. Git lookups run off the UI
thread. Measure startup through the first usable selection and measure
switching separately.

Use a process boundary with a single JSON request so a second desktop
implementation can reuse the Rust reader. Spawning the reader and Git has a
cost. Repeated deep pages also repeat the skipped walk. See the
[measurement procedure](../desktop.md) before changing the design.

## Consequences

AppKit limits this UI to macOS. A Windows shell or a cross-platform toolkit
would need the same test histories, keyboard and assistive-technology checks,
build instructions and timing samples. No comparative performance claim or
Windows support follows from this trial.

Session state is local to one app instance. Family identity follows the
core's common-directory identity. A visit also binds the canonical worktree
root and its Git directory. These path-based identities cannot prove continuity
after a clone is replaced in place. A commit belongs to a specific repository
and is restored by its full ID. Neither title nor date is evidence of identity.

The next experiment is keeping a single worktree's draft stable during log
switches. Any future Git write must use the existing safety lifecycle.
