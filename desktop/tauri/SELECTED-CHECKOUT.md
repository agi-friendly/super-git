# Reviewing one main checkout in Manager

## What a selection permits

| Entry | Proof and effect |
|---|---|
| Find Repositories | A scoped result identifies one candidate. No registration, history ticket or sibling grant follows. |
| Add Folder, family confirmation and Work | Family verification must pass before ordinary reads can consult the worktree list. An unavailable member can block this route even if the selected checkout passed discovery. |
| Read Main Only on macOS | A separate owner-bound folder choice and confirmation can authorize a bounded HEAD inspection. Initial registration saves a single main-only receipt. Reopening requires fresh consent and verification. |
| Open Main Once… | Hidden macOS checks only. One temporary HEAD session, with no registration, history authority on restart or change to the workspace revision. |

In ordinary Manager, a family refusal can point to **Read Main Only…**.
The app cannot infer the cause from a successful path query. It does
not automatically retry, use an old picker result, change linked records
or offer to repair or remove anything.

## Unsaved transition under test

The standard macOS Organizer exercises the new action only in its
existing hidden, disposable main-check profile, on the primary window,
before any local receipt exists. The renderer supplies neither a path nor
an approval. The hidden picker and decision are scripted. The native
host checks the exact generated location, expected branch, synthetic tip
and admin labels. Normal profiles reject the action before consuming any
current review. Other roles and Windows receive no new authority.

Opening uses the same directory hold, owner and profile generation,
bounded main reader, full object verification and continuation proofs
as Read Main Only. A temporary ticket cannot register a checkout. The
five-minute read lifetime cannot be extended by paging. Closing discards
the ticket. The only profile artifact permitted through the unsaved
checks is the unchanged empty workspace lock.

Linked admin names are **Unverified**. A recorded lock may be intentional.
Other checkout destinations are not resolved by the main-only reader.
No Work tab, Work Target, draft, status, favorite, Repo Space, automatic
tracking, write or network operation is granted. A later main-only
registration has its own fresh selection and consent. It still cannot
authorize a Workspace read.

The [main-only limits](PRIMARY-LOGS.md#proof-boundary) remain in force.
Even when metadata review succeeds, the selected folder, shared settings,
ref layout, object integrity, locks or size limits may prevent history.
There is no fallback to an unchecked live Git walk.

## Verify on synthetic data

Use the standard locked macOS build and a new, private, external
`SUPER_GIT_DOGFOOD_ROOT`. From `desktop/tauri` run

```sh
./package-macos.sh
python3 -IB tests/verify_primary_picker.py
python3 -IB tests/verify_selected_boundary.py
./Organizer.command --check-primary
./Organizer.command --check-primary --large
```

The differential check compares a healthy seven-checkout family with
the same family after five synthetic endpoints become unavailable.
Discovery retains two candidates. Full approval and normal reads must
fail. The hidden Manager then reads the same main's first, next and
previous pages and closes before any registration. It tests the separate
receipt, restart, continuing family refusal, restoration and invalid
shared settings. Git fingerprints are checked around each read phase.
The other checks cover a malformed opaque pointer, cancellation, Unicode
folder spelling and a history larger than 10,000 rows. Hidden checks
cannot establish physical picker, keyboard or accessibility behavior.

## Before a real rollout

- Keep the ordinary folder selector and the permission decision distinct.
  Show the exact checkout and shared read scope to the person in the
  initiating window. Keep cancellation as the default. Reject a changed
  selection, expired request, lost owner or failed proof.
- Let people and assistive software, including an AI assistant, locate and
  use routine navigation and editing controls by accessible name, role
  and state. Preserve predictable focus, tab order and control placement.
  Announce loading, cancellation and errors. Return focus to the invoking
  control when a dialog closes.
- An assistant may prepare and present review information. The person
  decides permissions, credentials and sensitive or destructive actions.
  Never interpret automated navigation, a synthetic check or an accessible
  button as consent. Test physical interactions separately with permission.
- Validate the session against populated disposable profiles, changed
  identities, concurrent windows, sleeping sessions and the existing
  resource bounds. Assess each OS independently before enablement.
