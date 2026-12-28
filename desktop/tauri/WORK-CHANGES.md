# Work Changes Practice

This optional build opens the existing Tauri Work screen with two
generated checkouts. Its only Git data source is the verified
[Changes Practice sample](changes-practice/README.md). It has a separate
application identifier, profile, native entry point and capability list.
The standard Windows workspace still has no working status. The regular
macOS Changes path keeps its own authorization and settings checks.

## Try the integrated screen

Launch `WorkChanges.command` on macOS or `WorkChanges.cmd` on a verified
Windows build. Wait for the **Review** space and two tabs.

1. **Meadow** is the viewed log. **Harbor** is the pinned Work Target.
   Both examples deliberately have the same branch, commit and file
   contents. Use the checkout label and identity to tell them apart.
2. Open **Changes** or press Shift+Command+D or Shift+Ctrl+D with the log
   focused. The header identifies Harbor even when Meadow is visible.
3. Select `mixed.txt`. **HEAD → Index** shows A0 changing to A1.
   **Index → Working tree** shows A1 changing to A2 and B0 changing to B1.
   The two comparisons describe different versions of the same path.
4. Switch between the tree and flat list, filter staged or unstaged files,
   and search for `한글`. Try the renamed file, the deleted file, CRLF and
   binary changes. Untracked files have no staged comparison.
5. Return to the log. The reading position, selection and filter remain
   in the current window. Use Manager to pin the other tab and open
   Changes again. A prior list cannot be used after switching targets.
   A draft belongs to its own worktree, even when both tips match.

The manual example reopens its private profile. Never use private material
as a sample draft. Closing the Changes pane revokes the displayed list.
If the sample or profile cannot be verified, stop and inspect the failure.
The launcher does not replace damaged data or automatically repair a folder.

## Boundaries

Only the fixed Harbor and Meadow directories are eligible. The existing
manifest and native path checks verify both examples before initializing
the profile. The launcher issues a pair of content and identity proofs.
The native session checks the exact owner, current layout, target,
checkout identity and files on each comparison. The webview can send a
snapshot ticket, original row number and side. It cannot provide a path,
ref, object ID or Git command. New lists rotate tickets. A stale or failed
comparison cannot publish over a newer read.

The native reader derives the one-row log and comparisons from verified
objects and index bytes without running a Git process. The example has
one parentless SHA-1 commit, normal files and an extension-free v2 index.
It supports HEAD, All Commits and the local main ref. No other accounts,
directory discovery, saved user profiles, file export, staging, commit,
Fetch or network access are part of this role. Only local practice
layout, draft and reading state can be saved. This is a bounded synthetic
read, not a proof for arbitrary working directories.

## Reproduce on macOS

From `desktop/tauri` with pinned dependencies already cached, use a private
external root. Do not reuse the directory containing the manual example.

```sh
export SUPER_GIT_DOGFOOD_ROOT="$(mktemp -d /private/tmp/work-changes.XXXXXXXX)"
(cd web && npm ci --offline --ignore-scripts --no-audit --no-fund && npm test)
./package-macos.sh --organizer-changes
TAURI_CONFIG="$(cat work-changes-config.json)" cargo clippy --offline --release --locked --features organizer-changes --target-dir ../../target/organizer-changes-build --all-targets -- -D warnings
TAURI_CONFIG="$(cat work-changes-config.json)" cargo test --offline --release --locked --features organizer-changes --target-dir ../../target/organizer-changes-build
./WorkChanges.command --check
python3 -IB tests/verify_sealed_changes.py
python3 -IB tests/verify_work_changes_roles.py
```

## Windows native handoff

Use an idle x64 MSVC host, WebView2, Python 3.13 or later, a fixed local
NTFS volume and a short private external test root. The current launcher
assumes Windows under `C:\Windows`. Set `SUPER_GIT_DOGFOOD_ROOT` to a new
test directory. The independent Git oracle needs a supported standard Git
for Windows installation. From `desktop/tauri`, run each command separately
in a Developer PowerShell and stop on failure.

```powershell
Push-Location web
npm.cmd ci --offline --ignore-scripts --no-audit --no-fund
npm.cmd test
Pop-Location
cargo fmt --all --check
$env:TAURI_CONFIG = Get-Content -Raw -Encoding UTF8 work-changes-config.json
cargo clippy --offline --release --locked --features organizer-changes --target-dir ../../target/organizer-changes-build --all-targets -- -D warnings
cargo test --offline --release --locked --features organizer-changes --target-dir ../../target/organizer-changes-build
cargo build --offline --release --locked --features organizer-changes --target-dir ../../target/organizer-changes-build
Remove-Item Env:TAURI_CONFIG
.\WorkChanges.cmd --check
py -3 -I -B tests/verify_sealed_changes.py
py -3 -I -B tests/verify_work_changes_roles.py
```

Use a new process environment so no existing build settings are overwritten.
Check the real ACL, reparse-point and junction refusals. Report any skipped
symlink control without requesting elevation. Check keyboard behavior and
input composition separately from generated events.

## Evidence

The hidden check uses a fresh pair and the actual packaged Work screen
twice. It verifies the pinned draft, tabs, space, search and selection,
the two comparison directions, cancellation and nine rejected requests.
The separate oracle compares both checkouts with Git and exercises stale
or malformed evidence. The launch checks preserve a deliberately damaged
profile and keep manual and hidden roles separate. The original 120-second
Manager check and its platform acceptance remain independent requirements.
