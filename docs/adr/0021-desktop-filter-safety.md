# ADR 0021: Isolate tests and verify desktop file conversion

## Status

Accepted. Refines working status in [ADR 0008](0008-space-overview.md)
and the working-file reads in [commit review](0003-local-commit.md)
and [selective staging](0004-selective-staging.md). The public CLI
contract and approvals for Git writes remain unchanged.

## Context

An unused global `filter.lfs.clean` entry was enough to disable status
throughout the desktop and to fail tests on ordinary repositories.
A configured driver can execute a program. A matching filter rule can
also mean that the indexed blob is only a pointer to the working asset.
Suppressing a command without verifying the rules can misreport the
status or stage incorrect bytes.

## Decision

### Keep test setup independent

Run all Rust tests in a temporary home, XDG directory and temporary
directory. Clear inherited Git and Super Git environment settings and
disable system Git configuration and system attributes for that test
process. Keep the Rust toolchain and package cache. Capture the runner's
Git version, whether a Git LFS executable is present and whether conversion
keys are visible at system, global and effective scope before isolation.
Use only fixed labels, numeric versions and existence flags. A diagnostic
failure reports unknown. It cannot turn a failed test into a pass.

Test the product boundary separately with controlled global, system and
repository settings. Reproducing a failure with a synthetic global key
does not establish the state of an earlier hosted runner.

### Check the entire checkout

For status, the unstaged patch and the disposable index add, read the
effective configuration with includes and scopes. Reject repository or
worktree filter definitions, ambiguous driver names and custom attribute
sources. Only read driver key names. Use Git's own attribute engine on
the union of HEAD paths, index entries at every stage and visible untracked
paths, including both sides of renames. Check the working tree, cached
attributes and the exact HEAD tree separately. An unborn checkout omits
the last check.

Require one matching NUL-delimited `filter` answer per input. Git prints
`unspecified` both for an absent attribute and for a driver literally named
`unspecified`. Check the explicit attributes too. Any filter assignment,
including an explicit unset, blocks the checkout. A rule that matches no
inspected path is allowed. A missing executable cannot establish that an
active rule is harmless.

Refuse unsupported sources, gitlinks, sparse or unchecked paths, malformed
responses, unavailable Git features and Git warnings. Keep the existing
shared-index guard for read-only requests. Bound each path or attribute
response to 8 MiB and each private attributes or ignore file to 1 MiB.
Verification can be unavailable on large trees. No partial set of paths
can authorize a write.

### Isolate commands that consume working files

A preflight alone leaves a window for a newly added driver. Use a fresh
private Git directory for the conversion-capable command, with the exact
tip or an unborn HEAD, a constrained copy of relevant file and status
settings and the checkout's private ignores and attributes. Resolve the
two private files without following links. Do not give this command the
original common directory or any system, global or local filter commands.
Use the real object directory and a private copy of the checked index
for inspection. Preserve the source mtime for Git's racy-file checks.
Reject mixed-case shared base names and split-index link records,
including an index whose base is missing. Check the trailer on the
captured bytes before relying on cached stat fields. Reject a checksum
mismatch or a deliberately omitted checksum. Staging retains its own
disposable index and object store.

Recheck the root, Git directory, tip, relevant settings, paths, index
entries and filter attributes before accepting the result. Keep the
separate identity checks, working-file fingerprints, explicit approval
and locked revalidation for real writes. Concurrent edits do not have
atomic filesystem snapshot semantics. Use trusted Git executables and a
trusted host. The check does not defend against a process controlling
the user's account or the temporary directories.

## Consequences

Each verification requires additional local Git processes and bounded
tree walks. A missing proof leaves status unknown, the log available
where possible and stage and commit review unavailable. Users can
continue a filtered workflow with their trusted Git tooling. This change
does not install or run Git LFS, convert assets, edit user settings or
alter remote operations.

See the [verification guide](../desktop.md#verify),
[Git attributes](https://git-scm.com/docs/gitattributes),
[git check-attr](https://git-scm.com/docs/git-check-attr) and
[Git configuration scopes](https://git-scm.com/docs/git-config).
