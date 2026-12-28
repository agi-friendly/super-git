# Branches and worktrees in Manager Practice

This opt-in macOS build adds a **Branches…** button to registered rows in
the existing Repo Manager. It uses its own generated examples and profile.
The standard Organizer on macOS and Windows has no branch inspection grant.
The [standalone table](branch-practice/README.md) remains available separately.

## Open a family

1. Run [ManagerBranches.command](ManagerBranches.command). On the first
   launch choose **Find Repositories…** and **All six example worktrees**.
   Review the results, then choose **Select Verified** and **Register 6**.
   Alternatively, use **Add Folder…** and select every member of one family.
2. In **All Repositories**, choose **Branches…** on the northern Garden
   row or one of its linked worktrees. **Current** marks the folder you
   inspected. The panel does not open a tab or change your Work Target.
3. Switch to **Worktrees** to compare three folders at the same commit.
   One has a working edit and another is locked. **Clean**, **Dirty**
   and **Unknown** describe the status check. A lock is a separate fact.
   A branch with no attached checkout says **No worktree**.
4. In **All**, search for `별빛`, `origin/main`, a subject, a path or a SHA.
   Click a header to sort. Compare **Author date** and **Committer date**.
   The table orders actual instants in UTC. Details keep the original
   offsets and full SHA. Dates do not record the last use of a folder.
5. The initial base is the primary checkout's local branch. Choose
   `route/120` in **Local base** and click **Compare**. The heading shows
   the full reference and exact commit used. **Tip in base** changes from
   three reachable branch names to 123. It answers only whether that tip
   is an ancestor of the base, including the base itself. A squash or
   cherry-pick can carry equivalent changes without preserving ancestry.
   No result suggests that removing a branch is safe.

Use Command-F to focus search, Enter to move into the rows, and arrow keys,
Home or End to move within them. Escape clears a nonempty search before
closing the dialog. Closing restores focus and discards the comparison.
The search, selected row and comparison base are temporary.

## Read boundary

Only this build's primary window can request the branch panel. The host
resolves a catalog ID and layout revision to registered checkout records.
Every family member must be registered and verified, with the exact common
instance, Git directory, member generation and discovery proof where
applicable. The worker checks the allowed member slots and return paths
before listing the family. Missing or changed membership makes the family
unavailable. It cannot authorize a replacement path, inspect an extra
sibling or register a checkout.

The first response carries a one-use ticket for that window and layout.
Only a local branch row from that response can become a comparison base.
The host supplies the exact name and full SHA to a bounded offline worker.
The ticket expires after five minutes. A new request, dismissal or session
change revokes the old ticket. Sorting and filtering never change native
row indexes. A comparison rejects a changed catalog or row rather than
silently recomputing against different tips.

A configured upstream is local information. Detached reachability is
unknown. Incomplete or shallow history is refused. This is a point-in-time
observation with pre/post checks and the existing example fingerprint.
It is not a continuous monitor or an atomic filesystem snapshot.
No Git mutation, transfer, branch switch or cleanup operation is offered.
The visible opt-in build also omits patch saving. The existing hidden
patch check remains cancellation-only.

## Reproduce

Use cached locked dependencies, the usual [macOS prerequisites](README.md#build)
and a fresh private external test root. Run from `desktop/tauri`.

```sh
export SUPER_GIT_DOGFOOD_ROOT="$(mktemp -d /private/tmp/manager-branches.XXXXXXXX)"
(cd web && npm ci --offline --ignore-scripts --no-audit --no-fund && npm test)
./package-macos.sh --manager-branches
TAURI_CONFIG="$(cat branch-manager-config.json)" cargo test --offline --release --locked --features manager-branches --target-dir ../../target/manager-branches-build
TAURI_CONFIG="$(cat branch-manager-config.json)" cargo clippy --offline --release --locked --features manager-branches --target-dir ../../target/manager-branches-build --all-targets -- -D warnings
python3 -IB tests/verify_organizer.py --branches
python3 -IB tests/verify_branch_worker.py
```

The hidden check starts and restarts the actual package, exercises the
Manager entry points and checks the existing Work session, including
the pinned draft, spaces, log position and selection. The launcher verifies
the example family, history chain, representative metadata and reachability
counts against independent Git output. The worker check uses disposable
examples for identity changes, missing grants, outside pointers, stale
bases, detached HEAD and damaged index evidence. Physical input, production
workspace authorization and Windows support require separate checks.
