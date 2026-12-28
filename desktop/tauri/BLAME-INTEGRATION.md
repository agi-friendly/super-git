# Committed Blame integration slice

This is an independent core + native adapter + renderer module candidate. No
new IPC command, capability, or application route is activated by this branch.
The native integrator must connect the existing revision worker and window
viewer to the adapters, then run native acceptance on both supported systems.

## Contract

- Core: `git::log::files::blame::inspect(BlameRequest { query, member_id, token, range })`.
  The query is the immutable Files scope/selected full SHA/page snapshot,
  including native checkout coordinates; token is the existing hex-encoded raw
  Git path. Never deserialize any of these from direct renderer IPC.
- Native adapter: add `mod blame;` in `revision.rs` when wiring it.
  `revision::blame::inspect(library, identity, anchor, token, range)` is
  worker-only; `display(result, &anchor, token, range)` is native-only.
  A fresh Viewer operation must resolve the current blob ticket to its own
  token, issue the existing isolated worker, and check window, current
  revision ticket, generation and exact pending Anchor/token/range before
  publication. Do not allow origin SHA/token to become a navigation grant.
- Renderer module `web/src/blame.ts`: append to tsconfig file list and
  render only a native-approved current result; call `blameMatches` to reject
  wrong selection/range and `renderBlame` for text-only output. The callback
  carries inclusive line bounds or null only, never path or SHA. Wire close /
  cancellation and ref/checkout switches to existing revision generation.
- Test `node tests/blame.cjs` after installing the repository's existing
  pinned TypeScript dependency. Add to web test command during integration.

The core uses a fresh private bare control directory with a sanitized process
environment pointing to the already verified local object store. No working
tree, index or repository-local config is supplied to blame itself. No
textconv, external diff, external mailmap, lazy fetch, or replace refs. The
original repository's Files/log verification is reused before and after.
Objects are bounded, checked for ordinary type, local volume and generation
drift; linked worktrees, shallow history, symlinks, gitlinks, binary/non-UTF-8,
oversize and unavailable data do not receive invented attribution. The
operation is read-only with respect to the selected repository, not an OS
sandbox against concurrent adversarial filesystem-owner mutation.

Limits: 256 KiB blob, 2,000 lines, 16,384 object namespace entries, 4 MiB
porcelain and serialized result, cooperative walk deadlines and 15s Git
blame subprocess deadline. The whole operation must still run under the
existing worker cancellation/deadline. Native Windows validation is required.

## Selected range is NOT selected-range history

The inclusive range shows only Git blame's last-change provenance for each
selected line at that committed revision: original raw path token, original
line number, full SHA, raw author (no external mailmap), author timestamp,
exact committed text. This does not enumerate all historical edits to the
range or establish ancestry for deleted/replaced/reordered lines. A future
range-history feature needs explicit parent-edge mapping and merge semantics,
and must expose uncertainty instead of guessing when repeated lines or
renames have multiple plausible origins. Do not label this as edit history.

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
