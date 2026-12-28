# ADR 0027: Browse a verified Git tree in an independent window

## Status

Accepted for the macOS trial. Extends [reference history](0013-reference-history.md)
and [log selection](0019-log-selection.md).

## Context

A checkout can be on a different commit from the log selection. Linked
checkouts and independent repositories can show the same commit ID. A
merge can have a different diff against each parent. Reading a file from
the working directory would answer a different question.

## Decision

Open one modeless Files window at an explicit single row or at the viewed
checkout HEAD. Freeze its source. Keep the active Work selection, editor
and draft independent. A new explicit Files action replaces the viewer.
Discard pending results on close, cancellation or loss of the source grant.

The private Rust reader accepts a verified checkout generation, exact
scope and snapshot, absolute page offset and full commit ID. Recheck the
row before and after reads. Derive objects from the selected tree. Keep
Git path bytes in opaque tokens. Resolve display names only for presentation.
Never follow a symlink into the filesystem, enter a submodule, fetch a
missing object or interpret input as a Git revision expression.

Read one directory at a time. Load a blob, path history or patch only on
request. Walk parents in Git order and rederive the exact comparison before
returning a patch. Keep file renames only with unique equal-content evidence.
When origins disagree, disclose incomplete ancestry. Scope folder history
to its path. Refuse file comparisons that also include sibling paths.

## Consequences

The viewer reads committed content only. It does not provide checkout,
file edits, line history or write approval. Explicit limits and shallow
boundaries can yield partial history. The portable JSON boundary uses
Git objects and paths. A platform without verified local checkout
identity must still refuse the operation. AppKit supplies presentation.
