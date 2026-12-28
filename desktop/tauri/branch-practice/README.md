# Branch & Worktree Practice

An isolated, read-only Tauri experiment for macOS. Launch
[BranchPractice.command](../BranchPractice.command) after building.
It creates a new Git family in a private external sample directory on
each run. No existing checkout, profile, saved folder or remote is used.

## Try it

- **All** shows 125 local branches and one detached checkout. **Branches**
  includes branches with no worktree. **Worktrees** shows the six recorded
  worktree locations, including one missing location.
- Click **Author date** and **Committer date**. The two orders deliberately
  disagree. Sorting uses the recorded instants. The table shows UTC and the
  selected row shows original offsets. Neither date records worktree use.
- Search for `별빛`, `origin/main`, a subject, path or SHA. Click a row or
  use the arrow keys, Home and End. The details include the complete tip,
  subject, tracking ref and full path. A branch and the detached checkout
  deliberately share a tip, so they remain distinct.
- **Tip in base** asks whether the branch tip is reachable from the exact
  local `main` commit displayed above the table. The base includes itself.
  A squash or cherry-pick need not preserve that ancestry. Detached rows
  show **Unknown**. No answer indicates that a branch is safe to remove.
- **Clean** and **Dirty** require a verified working status. **Unknown**
  means the comparison could not be established. **Unavailable** preserves
  a missing checkout record. **No worktree** means no checkout is attached.
  Lock state is independent of changes. A tracking name does not establish
  that the remote exists or is current.

## Boundaries

The launcher prepares the family and a private home under the existing
external practice root. The native reader accepts a bounded local snapshot
from the trusted launcher before starting its window. Both sides compare
file bytes, paths, identity, mode and modification time. The reader uses
the existing exact checkout, scoped family, reference catalog and private
index checks. Its two bulk branch queries must partition the same local
catalog. It reads commit metadata once per distinct branch tip in a batch.
Missing worktree records never become Git working directories.

The sample is limited to 512 catalog refs, 32 worktree records, 4,096
directory entries, depth 12 and 32 MiB of files. Ambiguous, shallow or
changing history is refused. The snapshot is fixed for the life of the
view. Reopening starts a new example. No operations on branches or files
are exposed. No remote is contacted. The test data includes an inert
tracking configuration with an invalid example host.

The seal detects drift within this private trial. It is not authority to
inspect an arbitrary user checkout or protection against a hostile owner.
The current base is fixed. General Workspace use, Windows operation, live
updates and choosing another base are outside this experiment.

## Build and verify

Use the same macOS prerequisites as the [Tauri log](../README.md).
Use an external private test root and cached locked dependencies.

```sh
export SUPER_GIT_DOGFOOD_ROOT="$(mktemp -d /private/tmp/branch-practice.XXXXXXXX)"
(cd ../web && npm ci --offline --ignore-scripts --no-audit --no-fund)
./package-macos.sh
node web/tests.cjs
cargo fmt --all --check
cargo clippy --release --offline --locked --target-dir ../../../target/branch-build --all-targets -- -D warnings
cargo test --offline --locked --manifest-path ../../../Cargo.toml -p super-git-core --features branch-practice --lib git::log::branches
../BranchPractice.command --check
python3 -IB tests/verify.py
```

The hidden check uses the packaged webview, checks sorting, filters,
selection and literal rendering, then compares every native row with
independent Git output. The additional controls compare identities and
fingerprints, reject stale proofs and unsafe layouts, and check that an
invalid linked index cannot yield **Clean**. They use fresh examples.
The ordinary app has a separate dependency lock, permissions and entry point.
