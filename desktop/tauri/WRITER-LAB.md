# Local Stage and Commit in Writer Lab

The optional macOS build uses the Organizer workspace model, its pinned
target and its saved draft. Only the two synthetic repositories created
by the dedicated launcher are eligible for a real local write. The
regular build, Manager Practice and Windows remain read-only. No local
session is imported.

## Build and try

Use an external private directory for `SUPER_GIT_DOGFOOD_ROOT` and
the [locked build prerequisites](README.md#build). Run from
`desktop/tauri` on macOS.

```sh
./package-macos.sh --workspace-write-lab
./WriterLab.command
```

The new profile is under `writer-lab/organizer/v1/local-writer`.
Relaunching opens the same profile. Use `--fresh` for a separate pair.
Damage, a failed initialization or missing data never requests repair
or resets a previous profile. Use only example text in this build.

1. Use **Add Folder** to register Atlas and Garden separately. Open
   Atlas and save a draft. Open Garden to inspect its log.
2. Open **Changes** and check the Work Target path, branch and HEAD.
   They should identify Atlas. **Stage / Commit…** has independent
   Working and Staged choices. A selection alone never edits Git.
3. Under Working choose `extra.txt` and **Preview Staging**. The
   patch changes `old` to `new`. Request the system confirmation.
   Cancel leaves Git alone. Approving stages only that change.
4. Under Staged choose only `map.txt` and **Preview Commit**. Check
   the saved message and the change from `base` to `staged`.
   Inspect the excluded working edit to `working`. Request a new
   system confirmation. A successful local commit leaves `guide.md`
   and the staged `extra.txt` in the index. The working version of
   `map.txt`, the untracked note and Garden stay unchanged.
5. Open **Check Record** and **Verify Result** to inspect the latest
   eligible attempt. The draft is retained. When HEAD changes, review
   the saved draft before reusing it. Reopen the log to see a new tip.

Choosing Working for a partially staged file replaces its indexed
version. The native owner must ask twice for this action. Try it in a
fresh pair. A canceled commit never rolls back an earlier staging.
There is no push, hunk selection, unstage, automatic retry or automatic
undo.

## Work History

Use **Work History** in the primary Writer Lab window. The newest 50
attempts appear first. Use Older and Newer to change pages. Filter the
current page by example repository, branch, full commit ID, attempt ID
or recorded outcome. Select a row to check its evidence. Merely opening
or filtering the list does not read Git. The current log, tabs, draft
and Work Target stay where they were.

- **Recorded only** describes the profile record. A cancellation before
  approval has no intent and leaves no row. An operation stopped after
  the intent was saved can have a **Not applied** record. A missing
  result remains **Pending**. Do not retry it from another checkout.
- **Commit verified** shows the actual commit message, changed paths,
  parent, full SHA, tree, author, author date and patch. The branch may
  have advanced, but the original commit must still be reachable from
  the same checkout. A commit date is not a time of approval.
- **Staged index verified** requires the exact current installation and
  its backup. A later commit or index update can leave a valid old record
  whose live result is no longer verifiable.
- **Verification unavailable** preserves the recorded outcome without
  claiming that Git confirms it. This includes a missing checkout,
  changed identity, damaged objects, a lock or an unreadable receipt.
  A corrupt journal can make the entire list unavailable.

This is an inspection surface. There is no retry, write, rollback or
automatic recovery. Only the existing **Check Record** flow can record
the completion of a matching unresolved attempt. A recovery observed
during this process is marked **Recovered this session**. The original
journal stores neither that distinction nor operation timestamps,
command traces or a copy of the draft. History never infers them. It
does not import AppKit runs or include Fetch or multi-repository runs.

## Boundaries

- Launch and read grants are independent from a write. The native
  host verifies the profile, lock, pinned checkout, directory generation,
  branch, direct scope, settings and index again. The first experiment
  supports only a private local main worktree, a single loose local
  branch, ordinary files, loose SHA-1 objects, a simple local author
  configuration and empty effective global and system settings.
  Linked worktrees, remote configuration, signing, hooks, attributes,
  redirections, split indexes and unverified settings fail closed.
- A request carries row numbers and the list snapshot or a one-use
  token. The native owner resolves paths, user identity, selected bytes
  and the saved message. A review expires after five minutes. The same
  primary window must own the system sheet. Neither web code nor a
  launch argument may answer it. The final plan is rebuilt after the
  sheet and checked again under the core locks.
- Each action has a separate UUID. The profile holds local paths,
  selected names and operation evidence in private files. The saved
  draft remains in the workspace profile. The intent is synchronized
  before Git runs. A reported success requires the matching receipt,
  the expected generation and actual Git state. Verification checks the
  guarded object store and current index. A later edit, lock or new tip
  can make old evidence unverifiable. An unresolved attempt blocks new
  execution in this profile. Verification may complete a missing result
  record. It cannot apply a change, resubmit a plan or repair Git.
- Treat Unknown as a stop. Preserve the checkout, the profile journal,
  the receipt directory and any pending evidence. Inspect HEAD, the
  index and the receipt before taking further action. A failed stage
  may have installed an index. A failed commit may have moved the ref.
  A failure can also leave objects or backup files on disk.
- Limits include 128 selected paths, 4,096 directory entries, 96 held
  directories, 64 KiB of native review text, 4,096 attempts and a
  16 MiB record log. The first experiment requires a trusted local
  host with cooperating Git writers. Observed filesystem evidence cannot
  preclude a concurrent uncooperative writer or a complete rollback of
  the local profile.

## Ordinary Workspace preflight

The feature build also exercises the native comparison adapter in a
disposable Organizer test profile. No app launch option exposes it for
an ordinary checkout. The test uses two real repositories and two
profiles. Both profiles can pin the same checkout while reading the
other one. A draft or observed file set cannot move between profiles.

The input is a saved pin, version, status snapshot and selected row
numbers. The adapter compares the working or staged version using the
core preview and verifies the source index, branch tip, file bytes,
exclusions and saved draft again. A refusal returns no partial patch.
Objects and index candidates stay in private temporary storage.

Before offering writes outside this lab, verify the account and effective
settings in a dedicated native process. Require a one-use prompt on the
owning window and retest both profiles across a competing index change.
Bind the intent and receipt to that exact profile and target. Prove that
an interrupted result can be checked without replaying Git or discarding
a newer draft. There is no automatic rollback. Keep ordinary writes
unavailable until those platform checks and physical consent tests pass.

## Identity and policy read boundary

The standard Organizer can explain missing evidence. Opening that
explanation does not request a read. The following scopes need an
independent decision by the owner of the displayed comparison.

| Scope | Evidence needed | Stop when |
|---|---|---|
| Author and committer | Name and email for each role, original source keys and scopes, exact Git identity for each role | A component is missing, inferred, overridden by the environment or cannot be attributed |
| Policy | Signing requirement, hook configuration and presence of applicable hooks, repository operation and pending markers | A custom path, configured hook, hook file, signing requirement or unsupported setting is present |
| Whole checkout | Extra tracked changes, status, object integrity and index evidence bound to the same checkout | A tracked file, object, index or selection cannot be revalidated |

A successful Git identity query alone does not prove an address came
from user settings. Require a verified source for each component before
using the value. Keep an unsupported source **Unverified**. Never resolve a
custom hook path into an extra filesystem grant. File presence alone can
block review, including a non-executable file. No hook body or signing
key is needed.

The macOS native test simulates one explicit **Read once** decision
for the exact view, pin, branch, HEAD, selected file and saved draft.
It uses the existing broader comparison inside an isolated fixture.
It observes metadata, local objects, the index and changed tracked
contents. The settings guard examines the disposable HOME and XDG
inputs. Only simple local `user.name` and `user.email`, no global config,
no role overrides, no signing settings and no hooks directory are
accepted. Recheck the selection generation, owner, profile, draft,
Git inputs and cancellation before returning either identity. No read
decision, identity, approval or result is serialized. There is no new
window command or manually activatable role.

The separate Unix core oracle checks role-specific overrides with
different local and global sources, missing identities, signing and hook
blockers, using isolated Git data. That broader matrix does not grant
the native test or an ordinary checkout the same scope.

With the existing external, private test root and isolated HOME, XDG
and TMPDIR, run these two specific tests from the repository root.
They require cached dependencies. Neither test calls the plan builder.

```sh
cargo test --offline --locked -p super-git-core --lib staged_policy_matches_git_identities_and_blocks_hooks_and_signing
cd desktop/tauri
TAURI_CONFIG="$(cat writer-config.json)" cargo test --release --offline --locked --features workspace-write-lab --target-dir ../../target/workspace-writer-build policy_read_requires_an_exact_owner_decision -- --nocapture
```

Check that each command actually ran one test. The native callback
is a test substitute. A physical owner sheet, general settings consent,
cross-platform support and any future write require separate validation.
Keep the ordinary Windows status and writer gates closed.

## Stage Practice on macOS

Use the signed Writer Lab build and a new, explicit private external
`SUPER_GIT_DOGFOOD_ROOT`. A checkout-local test root in
`target/dogfood-root.txt` is also supported. Run the following from
`desktop/tauri` when manually testing this build.

```sh
./StagePractice.command
./StagePractice.command --peer
```

The first launch creates profile A. Use the second command for profile B
after A has initialized. Both reopen the same Atlas and Garden examples.
This launcher accepts no repository, profile, path, message or decision.
No folder picker is needed. A separate `--setup-only` invocation prepares
the example without opening a window. Keep the private root and generated
files together. To start over use a new private external test root.

1. In **Stage Practice A**, Garden is the displayed log and Atlas is the
   Work Target. Open **Changes → Stage selected files…**. Nothing should
   be checked. Select only `extra.txt` and choose **Preview Staging**.
   The patch changes `old` to `new`.
2. Choose **Request System Confirmation…**. Check the profile, full Atlas
   path, branch, HEAD, checkout generation, original index, plan, file
   mode and exact blob IDs. Cancel the native sheet and check that no
   attempt appeared. Re-select the file and repeat with Return and Escape.
   For an actual example installation use the explicit **Stage** button.
3. In **Stage Practice B**, refresh Changes before selecting `map.txt`.
   Its committed, staged and working versions are `base`, `staged` and
   `working`. Inspect the existing staged patch in the native sheet.
   **Continue…** requests a second review. Cancel at this point to keep
   the original index. To replace the staged version, review again and
   explicitly choose **Replace and Stage** on the second sheet.
4. Use **Check Record** and **Verify Result** in the original profile.
   The other profile may later change the live index, so a historical
   receipt may become unverifiable. Neither confirmation moves HEAD.
   Garden, the working files, the staged guide and the untracked note
   should remain unchanged. This exercise cannot commit, fetch or unstage.

Only eligible modifications of those two tracked Atlas files can be
selected. Moving a pin to Garden never makes it a staging destination.
The two sheets share the review’s original five-minute lifetime. A changed
file, owner, target, policy or shared reservation invalidates the review.
If either launch encounters a competing lock, wait for the other operation
to finish. An unresolved installation needs inspection in its original
profile. Do not reuse an approval or edit the records to force a retry.

The visible Stage pair has its own names, marker and seal. Its hidden
counterpart always cancels. These checks use new synthetic directories
and never interact with the desktop or accept an automatic app decision.

```sh
./StagePractice.command --check
python3 -IB tests/verify_stage_consent.py
/usr/bin/clang -fobjc-arc -fblocks -Wall -Werror -framework AppKit tests/verify_writer_keys.m -o "$TMPDIR/verify-writer-keys"
"$TMPDIR/verify-writer-keys"
```

The second check uses a native **test binary** to exercise both decisions,
actual index installation and interrupted-result recovery. The packaged
app portion checks cancellation and rejects mixed grants. The key test
requires a private empty TMPDIR and an activation-prohibited process.
It constructs alerts off screen and uses counting targets in memory.
AppKit assigns Return to the default Cancel button, so its accessory view
routes Escape to the same button. Physical mouse, keyboard, focus and
sheet behavior still require separate manual validation.

## Staging across profiles

Two generated profiles can pin the same Atlas checkout while viewing
Garden. Each has its own private workspace, lock, bootstrap marker, draft
and journal. An enrollment marker binds the fixture directory, both
profiles, their markers and both repository and admin directories.
An invalid enrollment cannot fall back to the single-profile role.

The original paired test fixture remains cancellation-only in a package.
Only the separately issued [Stage Practice](#stage-practice-on-macos)
fixture can request interactive staging across two profiles. No argument,
renderer response or environment variable can approve an operation in a
package. Ordinary Organizer and Windows retain their restrictions.

### Shared admission

1. The first generated primary profile provisions one private ledger for
   Atlas. Reopening or opening the peer never recreates missing evidence.
   A reservation binds the checkout generation independently of HEAD.
   Only digests of owner and journal identity, the expected Begin seal,
   settings and final evidence are shared. No file names, paths, drafts,
   account details, decision tokens or raw attempt IDs are shared.
2. A fresh review remembers the current shared seal and layout revision.
   The shared lock is dropped before asking the owner. A cancellation at
   this point leaves both journals and Git unchanged. The existing native
   sheet defaults to Cancel and an MM replacement requires both answers.
3. After a positive decision, reacquire the exact enrollment, rebuild
   the plan and persist the reservation before the profile Begin. Verify
   the reservation, membership and remaining lifetime before dispatch.
   The existing Stage executor revalidates under Git locks. A competing
   profile cannot apply a review from an older epoch, even if a cancelled
   attempt left the index unchanged.
4. A live writer that proves it never called the executor can record
   NotApplied and release its reservation. Check the same journal, initial
   index and absence of an issued attempt or completion. If release fails,
   keep both profiles blocked. A missing receipt after dispatch is unknown.
5. A verified installation requires its exact issued claim, backup,
   installed index, unchanged pin, policy, object checks and owner Finish.
   If Git finished but the profile did not, the owner reopens **Check
   Record**. Verification may finish the saved attempt without repeating
   Git. The peer cannot take over. A new attempt requires separate review
   and consent after shared settlement.

The paired ledger supports at most eight attempts. No timeout, missing
marker or identical index can clear a hold. Tests cover an injected
interruption, separate processes, changes during a decision and restart.
They do not simulate power loss or protect against the same user rolling
back every related file. The earlier one-shot fixture still checks a
read-only peer and a permanently spent slot.

A separate test checks one displayed working modification against a
single explicit policy-read decision. It reuses the existing native
owner, file evidence and strict local settings checks. The guard reads
the full supported configuration, including the form and presence of
local user fields. Staging does not resolve Git author or committer
identities. No identity, setting value, token, draft or plan is returned.
A fresh request needs a fresh decision. A commit needs its own identity
check. This experiment still rejects wider global or system policy,
includes, hook paths, hook files and unsupported layouts.

A general writer would need trusted shared enrollment for every relevant
profile and execution path, verified real settings and a decision about
an unavailable owner. Reserving before a lost Begin or losing a release
after NotApplied still requires manual investigation. Keep such work
blocked. The experiments do not provide a repair or reset command.

From this directory, use the isolated build prerequisites and private
external test root below. The Python oracle takes no repository or
profile arguments. It checks both original commits, the old and new
indexes, selected blobs, receipt binding, both journals and both drafts.

```sh
python3 -IB tests/verify_stage_recovery.py
python3 -IB tests/verify_paired_writer.py
TAURI_CONFIG="$(cat writer-config.json)" cargo test --offline --release --locked --features workspace-write-lab --target-dir ../../target/workspace-writer-build policy_read_ -- --nocapture
```

## Verify

Keep `TMPDIR` under the private external test directory. Build both
packages and use assertions. The hidden app checks refuse every
confirmation. A test-only native decision exercises the actual Git
transaction in disposable workspaces and reopens the result.

```sh
./package-macos.sh
./package-macos.sh --workspace-write-lab
python3 -I -B tests/verify_writer_launch.py
python3 -I -B tests/verify_work_history.py
export TAURI_CONFIG="$(cat writer-config.json)"
cargo test --offline --release --locked --features workspace-write-lab --target-dir ../../target/workspace-writer-build
```

Set `SG_KEEP_WRITER_TESTS=1` to retain those disposable test repositories
for independent Git inspection. Automated tests do not certify physical
sheet interaction. On a visible trial verify focus, cancellation by
Return and Escape, explicit replacement, window closure, long patches
and a stale review after an external change before enabling user data.

The history verifier uses a separate native test binary to prepare a
new synthetic workspace, two Git receipts, one stopped attempt and one
unresolved intent. The packaged check opens the records, checks a
committed patch while viewing a different repository and closes a
pending read. It compares the original journal, seals, refs, index,
objects and working files. The test producer takes no existing checkout
as input. The ordinary Writer Lab cancellation check still requires an
empty journal. No webview or command-line flag can approve a write.
