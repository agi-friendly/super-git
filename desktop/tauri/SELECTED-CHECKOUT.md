# Reviewing one main checkout in Manager

## What a selection permits

| Entry | Proof and effect |
|---|---|
| Find Repositories | A scoped result identifies one candidate. No registration, history ticket or sibling grant follows. |
| Add Folder, family confirmation and Work | Family verification must pass before ordinary reads can consult the worktree list. An unavailable member can block this route even if the selected checkout passed discovery. |
| Read Main Only on macOS | A separate owner-bound folder choice and confirmation can authorize a bounded HEAD inspection. Initial registration saves a single main-only receipt. Reopening requires fresh consent and verification. |
| Open Main Once… on macOS | A fresh native choice and confirmation allow one temporary HEAD session. Closing discards the session. No registration or change to the workspace revision. |

In ordinary Manager, a family refusal can point to **Open Main Once…**.
The message does not diagnose a particular sibling. The app cannot
automatically retry, reuse a folder choice or remove a linked record.

## Temporary and saved reads

In a standard macOS Organizer, activate **Open Main Once…** in the
primary Manager toolbar. Choose the main checkout itself. The second
sheet shows the exact directory and describes access to shared metadata,
refs and temporary private object copies. Cancel is the default.
Only the person at that window can confirm the scope. The renderer
supplies neither a path nor a decision. Both sheets must belong to the
same live native window and request. Each sheet expires in five minutes.

The ordinary request (`openOnce`) accepts an empty or populated profile.
A saved receipt for another checkout cannot supply a path or permission.
Opening uses the same held directory, owner, profile generation, bounded
reader, full object checks and page proofs as Read Main Only. Each page
consumes its own ticket. Paging never extends the five-minute session.
Cancel, close or restart discards it. A temporary reply contains no saved
record. It cannot register, replace or forget one.

The hidden test request (`readOnce`) requires a fresh disposable profile
with revision zero, the exact generated location, branch, tip and admin
labels. Only this check scripts the picker and decision. Ordinary windows
reject the test request, and hidden checks reject the ordinary request.
Neither request is available in secondary windows, on Windows or in
separate practice roles.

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
cargo test --release --locked organizer::main_only::
xcrun --sdk macosx clang -fobjc-arc -fblocks -Wall -Wextra -Werror -framework AppKit \
  tests/verify_main_once_sheet.m -o "$SUPER_GIT_DOGFOOD_ROOT/sheet-check"
"$SUPER_GIT_DOGFOOD_ROOT/sheet-check"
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

The offscreen sheet check exercises the default and key equivalents
without showing a panel. The populated-profile test starts at native
publication with verified Git data. It compares the saved receipt,
profile identity and bytes, tabs, Space, reading position, pinned target
and draft through cancellation and restart. It also checks two
different checkout identities with the same tip.

## Physical acceptance on a disposable profile

1. With explicit permission, use a fresh Organizer and two synthetic
   mains with linked records. Save A through Read Main Only. Keep a
   separate Work tab, target and draft open.
2. Tab to Open Main Once. Cancel the chooser, retry and choose B.
   Cancel the review using Return, keypad Enter and Escape on separate
   attempts. Check focus returns to the initiating control after Close.
3. Have the owner confirm B. Verify the exact HEAD, Unverified records,
   paging, expiry and close. A secondary window must not be able to
   start or continue this read. No B receipt should appear after restart.
   Recheck A and the original Work state.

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
