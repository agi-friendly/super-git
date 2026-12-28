# Changes Practice

A separate Tauri trial for a small generated Git checkout. It has a shared
Rust reader and TypeScript view, a macOS adapter and a Windows adapter that
requires independent native verification. It grants no additional capability
to Organizer, the CLI or a user's profile.

## Inspect the sample

Launch **ChangesPractice** from the parent directory after building. Each
invocation creates a new checkout under the external practice root. No
existing folder, remote, token or profile can be selected. Select a file
or use the up and down arrows. Filter by side, switch between tree and
flat list, or search a path. **Refresh** verifies the same checkout and
versions. A changed sample requires closing the window and starting again.

The example has eight changed rows, three staged comparisons and six
unstaged comparisons. Select `mixed.txt` to see both versions.

| Version | First line | Last line |
| --- | --- | --- |
| HEAD | A0 | B0 |
| Index | A1 | B0 |
| Working file | A2 | B1 |

- **Staged** compares HEAD to the index. Only the first line changes.
- **Unstaged** compares the index to the working file. Both lines change.
- Other examples include a pure staged rename, a working deletion,
  a binary file, CRLF and an untracked Korean path containing a space.
  No untracked file has a staged side. Binary content has no text preview.

## Build and verify

Use cached locked dependencies, the existing desktop prerequisites and a
new external practice directory. The launchers accept no path arguments.
The optional `--check` runs a non-focusing webview and a separate local Git
oracle. A normal launch does not run Git. Neither role uses network access.

### Windows native handoff

Use a short absolute external path on a fixed local NTFS volume, Windows
under `C:\Windows`, Python 3.13 or later, the standard Git for Windows
installation and WebView2. Use an x64 MSVC Developer PowerShell. From
`desktop/tauri/changes-practice`, set `SUPER_GIT_DOGFOOD_ROOT` to the
private test root. Stop on any failed command.

```powershell
Push-Location ../web
npm.cmd ci --offline --ignore-scripts --no-audit --no-fund
Pop-Location
node web/build.mjs
node web/tests.cjs
cargo fmt --all --check
cargo clippy --offline --release --locked --target-dir ../../../target/changes-practice-build --all-targets -- -D warnings
cargo test --offline --release --locked --target-dir ../../../target/changes-practice-build
cargo build --offline --release --locked --target-dir ../../../target/changes-practice-build
..\ChangesPractice.cmd --check
py -3 -I -B tests/verify.py
```

Also run the existing standard workspace privacy tests and check that
ordinary Windows status and write capabilities stay closed. Native
acceptance includes ACL refusal, junction rejection, the fixed-volume
check, no unexpected file changes, and an exact Git comparison. Record
any unsupported symlink test as skipped. Do not request elevation or
change machine settings. The separate Manager suite retains its original
timeout and needs its own result.

### macOS

From the same directory with Python 3.9 or later and Apple Git, use

```sh
export SUPER_GIT_DOGFOOD_ROOT="$(mktemp -d /private/tmp/changes-practice.XXXXXXXX)"
(cd ../web && npm ci --offline --ignore-scripts --no-audit --no-fund)
./package-macos.sh
node web/tests.cjs
cargo fmt --all --check
cargo clippy --offline --release --locked --target-dir ../../../target/changes-practice-build --all-targets -- -D warnings
cargo test --offline --release --locked --target-dir ../../../target/changes-practice-build
../ChangesPractice.command --check
python3 -IB tests/verify.py
```

## Scope and evidence

The trusted launcher materializes deterministic loose Git objects, a
standalone SHA-1 v2 index and ordinary files. It does not use a Git hook,
template or subprocess to create them. The compiled manifest fixes every
file name and non-object digest. Loose objects may compress differently
across systems. The reader requires the exact Git object IDs and verifies
their type, size, full compressed stream and content. Files are at most
4 KiB. The index must also pass the shared framing and checksum checks.

On Windows the sample uses the existing exact NTFS handle checks, owner
and DACL rules and native verbatim spelling. On macOS it checks private
local files with no-follow directory-relative opens. A proof binds the
root and every directory and file generation to the observed bytes.
Each request rechecks that proof before returning. Directory membership
is checked before and after capture because holding a directory need not
prevent insertion. An uncertain observation invalidates the session.
The controls test identical-byte replacement, same-size edits with
preserved timestamps, changed refs and symbolic HEAD, missing and extra
files, links, outside pointers, index corruption and changed settings.

The Git oracle checks HEAD, index membership, porcelain status, rename
identity and actual added and removed bytes. Unified context can differ
from Git. A small in-memory comparison handles only regular 100644 files
and unambiguous exact renames. A valid display is evidence about this
sealed sample at read time. There is no continuous file monitor.

This design assumes a trusted local account and test launcher. It does
not establish general support for user repositories, arbitrary filenames,
attributes, filters, ignore rules, packed objects, linked worktrees,
conflicts, sparse or split indexes, staging, commit or hunk operations.
A production adapter needs independent effective-config, scope, identity,
locking, scale and recovery evidence before any expansion of authority.
