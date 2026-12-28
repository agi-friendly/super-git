# AGENTS.md

This file is the contributor guide for coding agents working on `super-git`.

## Read First

Start with these files, in order:

1. `README.md`
2. `docs/README.md`
3. `docs/safety-model.md`
4. `docs/architecture.md`
5. `docs/roadmap.md`
6. `docs/contributing/commit-messages.md`

The archived notes under `docs/archive/original-notes/` are historical context.
They are useful for understanding where ideas came from, but they are not the
current product contract.

## Current Product Contract

For desktop work, read [ADR 0002](docs/adr/0002-desktop-history.md),
[ADR 0003](docs/adr/0003-local-commit.md),
[ADR 0004](docs/adr/0004-selective-staging.md),
[ADR 0005](docs/adr/0005-linked-work.md),
[ADR 0006](docs/adr/0006-work-commit.md),
[ADR 0007](docs/adr/0007-work-history.md),
[ADR 0008](docs/adr/0008-space-overview.md),
[ADR 0009](docs/adr/0009-reviewed-space-fetch.md),
[ADR 0010](docs/adr/0010-reviewed-https-fetch.md),
[ADR 0011](docs/adr/0011-incremental-fetch.md),
[ADR 0012](docs/adr/0012-interest-cues.md),
[ADR 0013](docs/adr/0013-reference-history.md),
[ADR 0014](docs/adr/0014-review-checkpoints.md),
[ADR 0015](docs/adr/0015-unified-trial.md),
[ADR 0016](docs/adr/0016-repo-manager.md),
[ADR 0017](docs/adr/0017-manager-navigation.md),
[ADR 0018](docs/adr/0018-repository-discovery.md),
[ADR 0019](docs/adr/0019-log-selection.md),
[ADR 0020](docs/adr/0020-manager-usability.md),
[ADR 0021](docs/adr/0021-desktop-filter-safety.md),
[ADR 0022](docs/adr/0022-checkout-verification.md),
[ADR 0023](docs/adr/0023-work-navigation.md),
[ADR 0024](docs/adr/0024-responsive-manager.md),
[ADR 0025](docs/adr/0025-family-catalog.md),
[ADR 0026](docs/adr/0026-changes.md),
[ADR 0027](docs/adr/0027-revision-files.md),
[ADR 0028](docs/adr/0028-tauri-log.md),
[ADR 0029](docs/adr/0029-tauri-workspace.md) and the
[demo and verification guide](docs/desktop.md). Exercise staging and commit flows only
on isolated fixtures. Verify both the resulting Git objects and unrelated
worktree invariants. Keep the read-only reader separate from write actions
and the CLI registry. Preserve the distinction between the viewed and pinned worktrees.
Test Repo Manager with distinct Git families, linked checkouts, duplicate names,
missing paths and more than four tabs. Keep tab edits separate from saved
spaces and execution approvals. Verify older profiles on private copies of
synthetic state. Leave the original checkout locations and profiles in place.
Check one result per folder in mixed batches. Verify Manager search and
editing while a catalog check is pending. Test delayed results after
switching spaces, cancelling, forgetting a row and a failed session save.
Confirm a failed folder proposal preserves the previous Work selection. Test the Work and Manager views
with long names, favorite families, recent checkouts and shared members.
A space switch must never move a pin or display a late reply for another tab.
Discovery needs a separate user action for each search or rescan. Keep
candidate selection empty initially. Verify root identities and recheck
selected checkouts before saving. Test hidden folders, nested checkouts,
linked metadata outside a root, partial results, cancellation and stale
selections on external fixtures. Compare Git and working-file fingerprints.
Remembering a search root grants no background scan or Git approval.
Compare Manager's direct and scoped selections using exact Git identities.
Distinguish reviewable metadata from blocked settings and missing admin
files. No passive Git call for a review-only candidate. Verify the same
configuration again when checking the approved batch. Test stale choices,
overlapping roots, forgotten paths and active drafts on separate profiles.
Exercise explicit continuation past 100 Git checks. Preserve exact checked
paths across batches. Reject stale continuations and clear pending choices
on restart. Keep each registration approval within 100 worktrees.
Test a family crossing the cutoff, partial saves and retry of only
remaining choices. Check full and limited scopes, per-member identity,
outside exclusions, pause, disappearance and replacement. Never grant
ongoing family access through discovery or an existing profile alone.
Verify manual catalog order, path sorting, tab dragging and saved member
order independently. Block an entire Forget request if any row is in use.
Neither forgetting registrations nor deleting a space removes Git data.
Keep the active log, pinned draft and live tabs when deleting a space.
For changes to Git command builders or index preferences, exercise the
[monitor checks](docs/desktop.md#verify) on synthetic worktrees. Verify
the two overrides before allowing Git to run. Never invoke an external
monitor or start a real daemon. Keep the live index unchanged during reads.
Test closing a background tab without replacing its neighbor's selection.
Keep aliases and column layouts private to the profile. Verify identity
collisions, detached HEAD, peeled tags and both recorded timestamps.
Exercise text-field focus and composition without global input.
Test log selection across page boundaries, reordered columns and identical
SHAs in different checkouts. Keep multi-selection temporary and preserve
the last single reading position. Use synthetic data and an isolated copy
destination in QA. Never inspect or replace a user's clipboard in tests.
Review Fetch uses Open Tabs upstreams independently of the log selection.
Verify that review and cancellation never start a connection or sign-in.
Linked Work is private, explicit metadata. Never infer links from messages or dates.
Test navigation against synthetic history and verify that Git state stays unchanged.
Work Commit coordinates independent approvals. Never automatically repeat a successful
or uncertain target. Exercise interruption and partial recovery on disposable data.
History is read-only. Keep receipt verification separate from recovery, and
never add raw arguments, environment values or output to command traces.

Overview is offline. Never present local ref movement as a server check.
Keep working status, upstream availability and historical proof independent.
Interest cues preserve every row and its order. Keep the saved watch independent.
Verify paths against the selected checkout and commit. Unknown never means no match.
Keep the browsed reference independent from HEAD and the pinned target.
Check full ref names, snapshot continuity and branch/tag collisions on fixtures.
Review checkpoints are explicit local records. Never advance one on navigation
or fetch. Verify newly reachable IDs, clock skew, scope isolation and rewrites.
Keep new disposable repositories outside development checkouts and IDE projects.
Use the common dogfood resolver for launchers and QA. Never reuse the personal
profile for a demo. Test both profile choices, refusal and restart with synthetic
data. Preserve previous example directories and linked worktree pointers.
Exercise explicit fetch only with disposable local bare sources and clones.
For HTTPS use a loopback-only fixture, disposable credentials and process-local
test trust. Never alter system trust or use saved credentials for tests.
Keep login material out of URLs, process arguments, environment, logs and state.
Verify the server's actual wants, haves, pack bytes and object counts.
Never offer arbitrary local history or trust caller-supplied base IDs.
Verify protected refs, HEADs, indexes, working files, reflogs and source files.
Never trust a configured refspec or remote command as publication authority.

The CLI stays JSON-first.

- Default output is JSON.
- `--human` is the opt-in human rendering.
- Successful JSON output uses `{ "ok": true, "data": ... }`.
- Failed JSON output uses `{ "ok": false, "error": ... }`.
- `inspect` is read-only.
- `inspect.next` actions are guarded suggestions, not execution permission.
- Write actions must enter through `inspect -> preview -> execute`; automatic
  `undo` exists only for action-specific contracts that can honestly prove
  reversibility.
- Destructive non-undoable actions, such as removing an existing worktree, may
  execute only after explicit confirmation, fresh revalidation, and a recovery
  contract; they must never claim automatic undo.
- `execute` must rebuild trusted Git commands from an internal allowlist.
- `undo` must validate local provenance before changing the index or removing
  worktree state.

Never treat a `reference_command` field as a command to execute directly.

## Working Rules

- Keep changes small and reviewable.
- Follow the dominant style of the touched file.
- Prefer clarity over cleverness.
- Do not add abstractions unless they remove real complexity.
- Preserve existing user changes; do not revert unrelated work.
- Use structured parsers and existing Git porcelain formats where possible.
- For risky Git behavior, add tests that reproduce real Git states.

## Verification

Before claiming completion, run:

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
git diff --check
```

For the separate Tauri workspace follow the [log checks](desktop/tauri/README.md#verify).
Build the packaged entry point with locked dependencies. Compare the
hidden Practice check to Git. Preserve local-only permissions, exact
checkout grants and native page tickets. Keep the CLI CI independent
of system webviews and the AppKit profiles separate.

For docs-only changes, still run the Rust checks when practical. The project is
small enough that keeping every commit green is valuable.

Use `bash scripts/ci/test.sh` to run the full `cargo test` gate in the
same isolated Git environment as CI. Keep its temporary root outside any
Git checkout. For desktop conversion changes, also run the two filter
checks in [the desktop guide](docs/desktop.md#verify). Always test both
an unused installation and active rules. Never invoke an external driver
or substitute an empty list when status cannot be verified.

## Commit Guidance

Prefer one coherent commit per completed slice. Good examples:

```text
docs: refresh public project documentation
feat(preview): add stage-changes plan contract
fix(undo): require local registry provenance
```

Use `docs/contributing/commit-messages.md` when writing non-trivial commit
messages. Commit bodies should preserve why the change exists, what was
verified, and any intentionally deferred work.

If a change alters the safety contract, update `docs/safety-model.md`,
`docs/architecture.md`, and `docs/roadmap.md` in the same slice.
