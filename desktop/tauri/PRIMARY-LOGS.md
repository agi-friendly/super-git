# Primary Refs · isolated macOS prototype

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

The broker offers only a generated **Atlas** checkout. The default
example has 1,000 commits. Run `./PrimaryLogs.command --large` for a
separate example with 10,100 commits. Both have two local branches, a
packed main tip overridden by a newer loose tip, an annotated and a
lightweight tag, a remote-tracking branch and its symbolic HEAD. A
remote-only commit must stay outside the displayed history. No server
or account is needed.

The four linked records correspond to one available folder, one moved
folder, one moved and locked folder on a different path and one
intentionally unreadable pointer. Each label comes from an admin slot.
It is not a verified branch, endpoint name or path.

1. In Manager choose **Add Folder…**. Check the primary path, branch
   and HEAD. All four linked records say **Unverified**. One also says
   **Lock marker**. A lock can protect an intentionally offline checkout.
   No reason text, removal advice or linked action is available.
2. Cancel once, then repeat and choose **Register Main Only**.
3. Choose **Open HEAD**. In the larger example, review the count and
   choose **Read 100 at a time** or **Cancel**. Opening the offer starts
   the same five-minute session as the pages it authorizes. Each page
   repeats the full object check and may be slower.
   Browse 100 real commits at a time. With focus
   in the list use Left and Right for paging, Home and End for jumps.
4. **Close History** or Escape releases this opening. It also expires
   after five minutes. Moving between pages cannot extend that time.
   On expiry or a failed source check choose **Open HEAD** again.
5. Quit and relaunch. Reopen the saved main explicitly. A restored
   sibling still has no grant. Opening that checkout would require
   a separate direct review and fresh identity verification.

The two examples have different profiles under `primary-refs` and
`primary-refs-large`. Only the dedicated build accepts their v3 proofs.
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
- The selected checkout needs a literal local symbolic HEAD, a
  supported configuration and a full SHA-1 tip. Resolve the branch
  from a bounded loose tree and the Git-generated sorted, fully peeled
  packed file. Require the exact same spelling for any loose override.
  Include both records and raw packed bytes in the approval. Verify
  even shadowed tips. Reject case aliases, directory conflicts, locks,
  duplicate packed names, unsupported headers and hidden namespaces.
  A packed store requires ASCII names. Bound the settings and packed
  file independently to 64 KiB. Count up to 512 physical ref records
  including overrides and aliases, with at most 1,024 loose entries.
- Branches and remote-tracking tips must point directly to commits.
  Only a loose `refs/remotes/<remote>/HEAD` may be symbolic, pointing
  to a direct tracking ref on the same remote. Resolve it in memory.
  Accept lightweight commit tags and annotated tags ending at commits.
  After full strict fsck, peel validated full IDs in the private copy and
  check each packed declaration, including nested tags. Blob and tree
  tags, missing objects and incorrect peels block the entire read.
  Neither tags nor remote-tracking tips grant navigation. Only the
  effective local HEAD supplies the literal ID for the history walk.
- Folder review and registration still perform independent complete
  checks. **Open HEAD** starts a new private bare copy and full strict
  fsck. One bounded topological Git walk supplies immutable log bytes.
  Close the private store before delivering them to the native owner.
  No worktree list, live index, alternate, replacement or sibling path
  enters Git. Check the exact grant and object manifest before and after.
- A native index belongs to one owner session, profile generation,
  revision, primary checkout and exact tip. Its size includes the raw log,
  row offsets and fixed storage. Keep at most 10,000 complete commits
  and 4 MiB. Reject extra rows, truncated or disconnected histories,
  over 128 parents per row or any record over 256 KiB. Bound the encoded
  index frame separately to 4 MiB within the existing 5 MiB worker pipe.
  No index bytes, witness or offsets are stored in the profile. Only the
  displayed page is sent to the renderer.
- On **every** page, including the first, enclose the history read
  between two independent worker observations. Each rechecks the exact
  grant on both sides of a fresh object-store inventory. Compare paths,
  generations, stamps and SHA-256 of all copied loose, pack and index
  bytes. Ignored sidecars are compared by name and metadata. This costs
  two full content reads per page. No Git, object copy, fsck or skip
  walk runs on a warm indexed page. Keep the ordered SHA and parent seam.
- The larger sealed example takes a separate path. A full private
  read verifies the commit count and oldest page before offering a
  one-use choice. It must match the exact 10,100-commit example.
  Retain only the proof, cursor and count for paging. Each request
  repeats the private copy, full checks and bounded walk with an extra
  row for the seam, within the same record and parent limits. A changed
  manifest, even after a same-tip repack, invalidates the offer or page.
  Neither an index failure nor a verification error opens this route.
  Store limit failures stop the read. No partial prefix is shown.
- Consume each page ticket once. Discard the resident value on a stale
  result, cancellation, close, source change or timeout. A native expiry
  task releases an idle index independently of the webview. The visible
  screen is a snapshot, with no background filesystem watcher. A new
  open repeats full verification. Changed saved checkout evidence can
  still require a new explicit registration.
- The original caps of 16,384 store entries, 128 MiB stored bytes,
  200,000 objects, 256 MiB aggregate declared size, 16 MiB per object,
  4 MiB log output and 45 seconds per worker remain. Index construction
  and each page have one 20-second budget across their child processes.
  The 120-second hidden check is unchanged. These bounds do not impose
  an OS memory cap, guarantee cleanup after an arbitrary crash or detect
  every transient change by another process with the same access.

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
./PrimaryLogs.command --large --check
python3 -IB tests/verify_primary_logs.py --standard "target/release/bundle/macos/Super Git Log.app/Contents/MacOS/super-git-log"
```

Add `--large --all-pages` to the Python command for the 101-page check.
The hidden window checks first registration and restart for both profile
sizes. Compare every worker row and ordered parent with independent Git. Check that
endpoint restoration, relocation and a symlink substitution outside the
primary leave its results unchanged without granting a new read. Reject
a stale slot grant, a corrupted shared ref or object, or an attempt to
submit a previous profile's proof. Check the healthy family separately
through the ordinary reader.

The hidden report records page times only in check mode. It includes
native worker startup and rendering for each example.
On an idle machine, run the separate core comparison from the repository
root with the isolated test environment. No user repository is required.

```sh
cargo test --offline --release --locked -p super-git-core --features primary-logs --lib git::log::primary_page::bench::packed_merge_dag_against_git -- --exact --nocapture
```

The Git oracle compares all nine fields and ordered parent edges for
every indexed row in the 1k and 10k merge histories. Compare the initial
build, binding, warm projection and the original per-page full check
separately. The 100k control checks first, next, oldest and return via
the original full check and requires index refusal. It produces no warm
time. Cold means fresh object isolation and verification, not a cleared
OS file cache. Core times exclude desktop process startup. Tiny synthetic
trees cannot predict the cost on a large store.

## Separate standard route

The standard macOS [Read Main Only](README.md#read-main-only-on-macos)
action rejects the example profiles and worker messages. It uses an
independent native picker, confirmation, per-profile receipt and private
reader. It verifies the actual commit count and supports partial last
pages. No example path, tip, expected count or approval is imported.

Keep the full-store limit. A bounded native traversal for larger packs
would need an independent object and reachability verification contract
before it could replace any existing check. Network and removable volumes
and Windows remain outside this trial. Keep
uncertain endpoints unverified. Never assume access to a restored
worktree or infer that its lock is stale. A Windows port would need
native exact directory holds, non-following marker metadata, reparse and
alias controls, private ACLs and separate object/process lifetime proofs.
