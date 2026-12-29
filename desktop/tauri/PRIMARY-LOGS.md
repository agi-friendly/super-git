# Primary Quarantine · isolated macOS prototype

A linked worktree can be offline, relocated, available or deliberately
locked. This example registers only the main checkout and lets you
read its current HEAD history without deciding which of those conditions
applies. Normal family registration still requires its own checks.

## Try it

Build with cached, locked dependencies on macOS. Choose a new private
external test directory in `SUPER_GIT_DOGFOOD_ROOT` or use the project's
external test root file. Run from `desktop/tauri`.

```sh
./package-macos.sh --primary-logs
./PrimaryLogs.command
```

The dedicated broker offers only its generated **Atlas** example.
The four linked records correspond to one available folder, one moved
folder, one moved and locked folder on a different path and one
intentionally unreadable pointer. Each label comes from an admin slot.
It is not a verified branch, endpoint name or path.

1. In Manager choose **Add Folder…**. Check the primary path, branch
   and HEAD. All four linked records say **Unverified**. One also says
   **Lock marker**. A lock can protect an intentionally offline checkout.
   No reason text, removal advice or linked action is available.
2. Cancel once, then repeat and choose **Register Main Only**.
3. Choose **Open HEAD**. Browse 100 real commits at a time. With focus
   in the list use Left and Right for paging, Home and End for jumps.
4. Quit and relaunch. Reopen the saved main explicitly. A restored
   sibling still has no grant. Opening that checkout would require
   a separate direct review and fresh identity verification.

The trial uses the separate primary-quarantine profile namespace.
Use `--fresh` to start another example. No earlier profile is migrated.
No primary grant can enter Work tabs, status, family tracking, draft,
Space, Combined, checkpoint, bookmark, Fetch or write operations.

## Proof boundary

- Never enumerate the checkout parent or resolve a destination supplied
  by a linked record. Ancestor and volume verification and fixed nested
  and bare marker metadata checks remain. Enumerate only the selected
  main's own admin entries. Require 1–99 unambiguous ASCII slot names.
  Check local metadata for HEAD, gitdir, commondir and the optional
  lock marker without reading their contents. A redirected or missing
  required marker blocks the grant. A malformed pointer in a safe regular
  file stays opaque. Changing its file identity or timestamps discards
  the old observation. No linked HEAD can add a revision to the walk.
- The primary must have a literal symbolic HEAD, supported configuration
  and a valid SHA-1 local branch. Accept loose heads and a bounded
  Git-generated sorted packed-refs file containing only ASCII local heads.
  Check the combined set for conflicting names. With packed refs present,
  reject non-ASCII names, same-name loose overrides even with equal IDs,
  tags, peeled records and remote or hidden refs. Reject locks, truncation,
  unsupported headers and ambiguous spellings. Include the exact packed
  bytes in the proof. The 64 KiB settings and packed-file limits are
  independent. There may be at most 512 local branch tips.
- Read the approved checkout and verify the branch tips in an isolated
  private object copy on every request. Git runs only in the bare copy.
  The fixed commands inspect object sizes, run strict fsck, count the
  oldest position and read the log. No Git worktree list, alternate store,
  live index, replacement refs or sibling path participates in this read.
  Recheck the original grant after the walk. Registration and paging
  require fresh matching evidence. Pages must agree on the full SHA and
  ordered parent seam. Native tickets are single-use and expire in five
  minutes. A saved registration conveys no write approval.
- Preserve the existing limits of 16,384 store entries, 128 MiB stored,
  200,000 objects, 256 MiB aggregate declared size, 16 MiB per object,
  4 MiB log output, 20 seconds cooperative work and 45 seconds per worker.
  No object copy or proof is cached between pages. The normal path closes
  the temporary store before publication. These controls do not provide
  a hard OS memory cap, arbitrary crash cleanup or protection against
  every transient filesystem change.

The native reader never samples a linked destination. The broker knows
the generated example at creation. During an ordinary example launch it
fingerprints only the primary data and local slot metadata. The separate
hidden QA oracle can also fingerprint the known generated linked trees
and their records to verify that nothing changed.

## Verify

Use a fresh external test root. From the repository root, test the
optional core and then both packaged roles. Keep the ordinary
application and the primary application in different target directories.

```sh
cargo test --offline --locked -p super-git-core --features primary-logs --lib primary
cd desktop/tauri
(cd web && npm test)
./package-macos.sh
./package-macos.sh --primary-logs
TAURI_CONFIG="$(cat primary-logs-config.json)" cargo clippy --offline --locked --release --features primary-logs --target-dir ../../target/primary-logs-build --all-targets -- -D warnings
TAURI_CONFIG="$(cat primary-logs-config.json)" cargo test --offline --locked --release --features primary-logs --target-dir ../../target/primary-logs-build
./PrimaryLogs.command --check
python3 -IB tests/verify_primary_logs.py --standard "target/release/bundle/macos/Super Git Log.app/Contents/MacOS/super-git-log"
```

The hidden window checks first registration and restart. Compare all
1,000 commits and their ordered parents with independent Git. Check that
endpoint restoration, relocation and a symlink substitution outside the
primary leave its results unchanged without granting a new read. Reject
a stale slot grant, a corrupted shared ref or object, or an attempt to
submit a previous profile's proof. Check the healthy family separately
through the ordinary reader.

The core test `repeated_reads_copy_fresh_objects_and_drop_private_stores`
emits a separate copy sample and full first, next and oldest read times
for small synthetic 1k and 10k histories. Each history uses tiny trees.
Those results cannot predict the cost of a large working repository.

## Before broader use

Ordinary user selection, automatic fallback, larger repositories, real
network or removable volumes and Windows are outside this trial. Keep
uncertain endpoints unverified. Never assume access to a restored
worktree or infer that its lock is stale. A Windows port would need
native exact directory holds, non-following marker metadata, reparse and
alias controls, private ACLs and separate object/process lifetime proofs.
