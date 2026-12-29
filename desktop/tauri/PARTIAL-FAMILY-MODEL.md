# Partial family metadata model (test only)

A direct Add Folder action selects a checkout, not every linked endpoint
named by its common admin records. The selected checkout must be verified.
Supplemental records with unavailable endpoints can eventually be warnings.

This slice compiles only in macOS Rust unit tests. No command, frontend,
registration, profile schema, favorite, Work Target, tracking, read or
write authority changes. It deliberately does not construct a
`Checkout` or run Git at all. The standard `validate_endpoints` remains
unchanged; ordinary registration still refuses incomplete families.
Existing main-only read mode remains unchanged.

The synthetic model reuses `Layout::inspect` for bounded common/admin
parsing and duplicate/foreign-pointer rejection. It then observes
endpoint metadata relative to a fixed, private, canonical test root.
Every ordinary component is opened without following links, and its
native path, local-volume device and identity are checked. A missing
component is classified only after a descriptor-relative ENOENT.
A present endpoint with a missing `.git` is a separate warning.
An alias, redirect, unsupported object or mismatched reciprocal marker is
unverified rather than “missing.” A moved path is indistinguishable from
an absent original path; the model never searches for a new location.

A metadata-verified row is still not authorization to read or write.
The snapshot binds the existing layout identity/config/pointers and
endpoint observations. A second observation has to match exactly;
returning or replaced folders cause a stale snapshot and a new
metadata review, not automatic approval. Current `Layout::inspect`
still rejects an endpoint outside its boundary and bad shared records
rather than classifying them; the model makes no outside-root existence
claim.

The tests prove classification, reciprocal-marker disagreement,
missing selected checkout refusal, reappearance, shared-config changes,
duplicate rejection and the existing strict validator's refusal. They
use generated directory and marker files only and never access the
product user's repositories, existing worktrees, profile or settings.

## Remaining production work

- A production descriptor-rooted admin parser must bind exact ordinary
  admin/roster/HEAD/lock/config generations and maintain fresh selected,
  supplemental and shared proofs around every operation, including
  cancellation/owner/session boundaries. The synthetic test's reused
  path-based Layout reads and instantaneous negative observations are not
  an atomic tree snapshot or an execution grant.
- Distinguish outside-root/inaccessible/otherwise unverified warnings
  without probing unapproved endpoints. Never derive an approval root
  from an admin pointer, or claim Git prunability from absence.
- Provide an object/metadata read contract that does not consult
  `git worktree list` or unapproved sibling paths, including when a
  missing endpoint reappears during a command. Only independently
  approved, individually revalidated members may become selectable
  under such a contract. No warnings become favorites, Work Targets,
  writable checkouts, family-tracking grants or auto-promoted members.
- Preserve ordinary healthy-family read/write behavior and the existing
  main-only role. Native Windows needs its own anchored proof and actual
  synthetic acceptance before any product exposure.
