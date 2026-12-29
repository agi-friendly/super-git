# Primary Logs · isolated macOS prototype

A main checkout can be intact when the directory of a linked worktree
has disappeared. The normal family reader must verify every endpoint
before asking Git to list the worktrees. This separate example keeps
that behavior intact and demonstrates a narrower registration.

## Try it

Build with cached, locked dependencies on macOS. Choose a new private
external test directory in `SUPER_GIT_DOGFOOD_ROOT` or use the project's
external test root file. Run from `desktop/tauri`.

```sh
./package-macos.sh --primary-logs
./PrimaryLogs.command
```

The dedicated broker offers only its generated **Atlas** example.
Its linked folder was moved aside during setup. The broker can inspect
the isolated example and the relocated copy to check their fingerprints.
The reader has no grant to open that copy or follow the missing path.

1. In Manager choose **Add Folder…**. Inspect the main path, branch, HEAD
   and the unavailable linked worktree. Cancel once to leave the list empty.
2. Repeat and choose **Register Main Only**. The saved item is a snapshot.
   Its warning does not mean the worktree is prunable or safe to delete.
3. Choose **Open HEAD**. Browse 100 real commits at a time. In the list
   use Left and Right to move between pages, or Home and End to jump.
   The newest page starts at HEAD. The oldest page ends at the root.
4. Quit and reopen the same launcher. The registration persists. Open it
   explicitly to verify the original checkout again. Use `--fresh` for
   another example without altering earlier profiles.

This role has one separate saved slot. It cannot grant a normal Work tab,
working status, family tracking, a Work Target, draft, Repo Space,
Combined history, bookmark, checkpoint, file viewer, Fetch or write.
The normal Organizer has no automatic fallback. No user folder is
eligible for the trial.

## Proof boundary

- The synthetic scope authorizes name enumeration of the exact direct
  parent (at most 4,096 entries). Prove absence from that inventory
  without opening an endpoint. Accept only unambiguous ASCII sibling
  names and standard absolute return pointers under that same parent.
  The core requires 1–99 missing slots. A present sibling, an existing
  directory without its marker, an ambiguous spelling, malformed pointer
  or locked slot stops the read. Do not infer the reason for absence.
- Require an exact local main checkout with an ordinary admin directory,
  supported settings and symbolic HEAD on a local loose SHA-1 branch.
  Bind the folder and admin generations, settings, branch names, tips
  and slot evidence. Refuse unsupported layouts, partial or shallow
  history, external object redirection, packed refs, other ref namespaces
  and uncertain inputs. The packaged example additionally binds a fixed
  main tip, second branch tip and one absent endpoint.
- Registration rechecks the proposal. Every read validates the original
  grant before and after. Recheck all object file stamps around a
  bounded private copy. Git runs with an empty isolated environment and
  fixed arguments in a disposable bare directory, with no working
  tree, live configuration, sibling records, replacement refs or external
  protocols. Only object inventory, strict fsck, HEAD log and the oldest
  count are permitted. No live worktree list is used by this route.
- The checkout's symbolic branch, displayed HEAD and actual log must
  agree. Consecutive pages must match both the boundary SHA and its ordered
  parents. Each proposal or page ticket is single-use, expires after
  five minutes and is revoked by dismissal, a new session or an invalid
  continuation. No ticket is a saved capability.
- Input limits include 512 distinct tips, 16,384 object-store entries,
  128 MiB stored bytes, 200,000 Git objects, 256 MiB aggregate reported
  object size, 16 MiB for any reported object and 4 MiB log output.
  There is a cooperative 20-second reader bound inside the existing
  45-second worker deadline. These are not OS memory limits. The proof
  cannot exclude every change and immediate restoration by another
  process with the same privileges.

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

The hidden window checks the first registration and restart. Independently
compare all 1,000 commits, parent edges, full metadata, page seams and the
oldest jump with Git. A separate healthy synthetic family must still be
accepted by the ordinary reader. Keep the original failure for the missing
family and refuse cross-role operations and changed evidence.

## Before broader use

Selecting one checkout does not approve enumeration of its parent. A real
workflow needs explicit approval of that parent or a different proof that
does not inspect its names. Handle mixed live and missing siblings,
relative pointers, broader ref storage, changing branch tips and the
cost of copying large stores separately. The isolated role is unavailable
on Windows. NTFS support would need held handles for the approved parent,
main, admin records and object snapshot, reparse and alias refusal,
stable directory enumeration and the same no-sibling Git isolation.
