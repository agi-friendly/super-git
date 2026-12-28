# Selected-line change trace in Practice

**Trace changes** runs Git line-log on the inclusive selection in an
eligible committed blob. In contrast, **Blame** gives one origin per
line. Neither promises unique semantic line ancestry.

The existing revision IPC takes only a current viewer ticket and line
bounds. Both the viewer and worker require a main checkout in a Practice
grant. The reply is bound to the same selection, scope, checkout identity,
page snapshot, path token, line count and SHA-256 of the complete UTF-8
text, including line endings. The host drops private proof fields before
display. The operation shares the window's revision cancellation generation
and worker deadline. Success and verified stop notices rotate the ticket,
retaining only the original preview's navigation rights.

## Comparing a selection

In ordinary Files, **Last edits in history** combines a bounded Blame
read and file history for the exact same child. It groups only the
current lines by full origin ID. It does not call the trace reader,
infer intermediate revisions or follow labels to different paths.
A stop notice never becomes an empty successful trace.

Practice can match an existing trace to the same file history by full
revision **and** exact parent, including a root's null parent. A trace
ID alone is never a grant. Both views keep the original comparison
indexes and ask the host for a patch only after an explicit choice.
Missing evidence stays visible. Returning to the selection requires
a fresh browse of that child with the current ticket.

The hidden Practice check covers both routes. The standard macOS Manager
check also toggles all comparisons and inspects an earlier file patch.
`tests/verify_selection_origins.py` compares two nonadjacent line groups
and a reverted edit against independent Git output. It uses an ordinary
synthetic Folder grant to verify trace refusal and a shallow stop.

## Trace reader

The Rust entry point is
`git::log::files::blame::range_trace::inspect(TraceRequest { query, member_id, token, range })`.
The query, member ID and raw token come only from native Files state. Range
contains inclusive 1-based integer bounds for the selected committed blob.
Never turn a returned commit SHA into a navigation grant.

The trace accepts only a complete linear ancestry of at most 200 commits,
with exact full parent IDs. A merge anywhere in that ancestry stops the
read. No parent is selected automatically.

It verifies the exact raw path in each ancestor tree until root, absence,
or a nonregular type. It uses Git `log -L` with `--no-renames`, no patch,
no external diff, no textconv, private bare config and a single full selected
revision. A generated excluded boundary SHA prevents including earlier
nonregular/absent paths. Returned SHA/parent pairs must appear in order in
the already verified linear chain. They are Git's change commits for the
selected line range, not semantic identities for every prior line.

The viewer distinguishes four stopping points.

- `root_commit` includes the applicable root.
- `path_introduction` means the exact path was absent in the preceding
  commit. Creation, rename and copy cannot be distinguished.
- `type_change` means the preceding path was not a regular stored file.
- `git_stopped_earlier` means Git stopped tracing before the verified
  chain or path boundary. The reason is unknown.

Repeated lines, delete/replace, and diff algorithm choices can be ambiguous.
The output carries this limitation explicitly. Actual Git fixture evidence
shows default `-L` omits pure rename and merge commits, so neither is silently
presented as fully mapped history.

The reader bounds the whole local object store by declared sizes from
Git cat-file. Limits are 16 MiB per historical blob, 4 MiB per metadata
object, 512 MiB total declared object bytes and 4 MiB of command output.
One 15-second deadline covers size preflight, ancestor walk, exact tree
checks and line-log. Existing Files/log verification and object namespace
walk add their own deadlines. The worker enforces a 45-second overall limit.
This refuses known oversized historical blobs before the line-log. It is
not a hard process address-space limit or a filesystem sandbox. Existing
path-based object namespace checks can detect ordinary drift, not defeat an
adversarial concurrent owner replacing and restoring names. A future
ordinary-repository public gate needs stronger object-store isolation and
native process resource enforcement.

The core tests cover a Unicode path containing a colon, a rename, repeated
lines, an old revision with a changed working copy, merge refusal, type
change, stale or malformed requests, ancestry and historical blob limits.
The [packaged checks](README.md#verify) compare six traces with Git and
verify unchanged fingerprints. The hidden Manager Practice check opens
the root, returns to Blame, declines an overlong history and cancels a
pending trace without moving the pin or the reading position. Verify the
packaged webview separately on each host.
