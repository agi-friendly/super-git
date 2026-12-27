# ADR 0023: Work tabs, reference labels and log columns

## Status

Accepted for the macOS trial. Extends [reference history](0013-reference-history.md),
[selection and copying](0019-log-selection.md) and
[Manager usability](0020-manager-usability.md). The approval model, public
CLI, local status checks and Fetch limits are unchanged.

## Context

A user comparing commits usually wants to read a single checkout at a time.
The tab, displayed history, saved combination, checkout HEAD and pinned draft
can all refer to different things. A short tab name is useful only while the
underlying identity remains unambiguous.

## Decision

### A tab is a shortcut

Close exactly the tab under the mouse. Closing a background tab preserves
the log, selected rows and search without another history query. Closing
the viewed tab opens its right neighbor, or its left neighbor at the end.
Closing the last tab leaves the Work editor and its pinned target available.

Keep up to 32 closed shortcuts in memory for the current layout. Remember
their original positions and available checkout identities. Reopening first
verifies the checkout and restores its saved single cursor. If verification
fails, keep the prior history intact. Switching spaces discards temporary
close history. Neither closing nor reopening a tab changes saved membership.
Only Manager can explicitly update that list.

### Names are local presentation choices

Key aliases by repository family and local instance. A linked checkout
shares the repository alias. A replacement repository at the same path
does not. Keep original paths, Git directories, branches and object IDs
in the session's identity records. Aliases may collide. Expose the
working folder, parent or a differentiating label alongside the alias
where needed and keep paths in tooltips.

A new optional `manager.aliases` array stores names privately. Removing
an alias is explicit. Forgetting a checkout does not delete its family's
alias. Existing sessions have no aliases until a user sets one.

### Reference labels describe local evidence

Use the checkout's verified HEAD for its marker, even while another
history is displayed. Use the peeled commit of an annotated tag. Match
a ref to the full commit ID in the same checkout. Order labels by the
exact selected ref, actual HEAD, local branch, remote-tracking ref,
commit tag and symbolic alias, then by UTF-8 name within a group.
A representative HEAD label includes the checked-out branch, so the
same local branch does not contribute another count to that label.
Keep both destinations available in the list. A symbolic remote HEAD
shows its target explicitly. Detached HEAD has no invented branch.

Selecting a ref in the commit's menu uses the existing verified view
route. A ref does not imply permission to check out, fetch or change a
work target. Existing combined lists use the viewed catalog and the
other checkout's own HEAD. They never borrow labels by matching SHA
across repositories.

A catalog-only request still checks checkout identity, reference metadata
and graph boundaries before and after the request. It never needs a
second log walk. Reopening a saved named history reads the checkout
metadata first and walks only that history. Status verification for the
pinned editor remains independent. No hidden tab needs a patch or log.

### Column preferences belong to a profile

The private log response adds the committer name and both ISO timestamps
with recorded offsets. The existing short date and ordering timestamp
retain committer semantics. Read these fields in the same NUL-delimited
Git walk. Never infer authorship from the committer or use server time.

Store presentation order, widths and visibility in optional
`logColumns` session data. Preserve one information column and show a
single Source in filtered or combined results. Cues and review markers
remain conditional on their evidence. Automatic layout adjustments must
not overwrite manual widths. Restore defaults without touching the
current search, selection, tabs or drafts.

Ordinary row copy uses visible text columns in order, excluding graph
geometry. Dedicated subject, full ID, message and checkout-path actions
retain their previous meanings.

## Consequences

A fresh tab lookup still verifies identity and working state. Visual
feedback and verified data readiness have different latencies. Measure
them separately on each target machine. See [Work navigation](../desktop.md#open-and-reorder-tabs-in-work)
and [verification](../desktop.md#verify). Windows mappings, separate
history and changes screens and new Git write actions are outside this
decision.
