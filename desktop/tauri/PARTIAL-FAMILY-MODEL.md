# Partial family metadata model (test only)

A direct Add Folder action selects a checkout, not every linked endpoint
named by its common admin records. The selected checkout must be verified.
Supplemental records with unavailable endpoints can eventually be warnings.

The metadata model compiles only in macOS Rust unit tests. No command, frontend,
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

## Selected HEAD checks on macOS

The ordinary app has no partial-family action. A separately built
[Partial Family Practice](partial-practice/README.md) uses this bounded
reader only with its own freshly generated example. The tests below
continue to exercise the lower-level model independently of that UI.

Run `python3 -IB tests/verify_partial_family.py` from `desktop/tauri` after
building the regular web assets, with cached locked Cargo dependencies and
`SUPER_GIT_DOGFOOD_ROOT` set to a private, local directory outside checkouts.
The runner builds the core test binary with `primary-logs` and the ordinary
Tauri test binary offline. Each case has its own home, scratch directory,
120-second watchdog and bounded output. The aggregate evidence omits raw
Git data and paths. No interactive approval is exercised.

This second experiment uses a separate proof. It does not turn a row from
the metadata model into a read grant. The fixture supplies the main root,
the selected checkout and, for a linked selection, its exact admin slot.
The reader never opens a path obtained from a back-pointer. It compares
every stored spelling in memory, rejects ambiguous records, and checks
the selected gitfile in both directions. When the selected checkout is
linked, the main HEAD and linked HEAD both have to resolve independently.
A warning contains only an admin label and a lock flag. The reader cannot
infer that any sibling is missing, reachable, clean or safe to prune.
Moving a folder back cannot change a warning into a checkout.

Only an explicit synthetic decision starts a private history walk. The
single-use continuation binds one owner, generation, five-minute deadline,
source, member, local branch, full tip, object manifest and next SHA plus
ordered parents. Each page verifies the original records and object store
before and after the private walk. A switch, cancellation, expiry or drift
discards the result. There is no durable approval or resume after restart.
Git only sees a fresh private bare store during the read. The original
checkout is never used as a Git working directory for that operation.

The independent oracle reads both histories before disconnecting any
folders. The tests compare all SHAs and ordered parents, including the
merge at row 101. The fixture harness alone inventories the disposable
tree to compare names, modes, inode numbers, modification times and bytes.
Native metadata probes and private Git invocations are instrumented in
tests. These checks cover the instrumented calls. They do not trace the kernel.

The experiment deliberately accepts only a private fixture layout, local
same-device paths, ASCII absolute reciprocal gitfiles, symbolic local
branches, SHA-1, a small admin vocabulary and at most 99 slots. Even
ancillary admin files such as an index or HEAD log above 64 KiB can
prevent a read. The existing object limits still apply, including 128 MiB
stored and 256 MiB expanded. Each 100-row page repeats the copy and full
object verification. The 1,000-commit ceiling is checked on the private
walk, with no partial success for longer histories. A 20-second phase
budget does not bound an entire request. Cancellation at publication
cannot interrupt an already running Git process. The model does not
provide atomic protection against another process changing a directory
between checks.

## Practice chooser and product selection boundary

The synthetic sheet shows two directory URLs from the fixture's initial
seal and verifies only the explicit choice. AppKit does not offer system
browsing. Real selection of an independently authorized shared root is
still a future product decision. The application must preserve these
conditions if the reader is ever promoted.

- Show exactly one selected checkout and its resolved branch and full
  HEAD. For a linked checkout require separate confirmation of the
  independently chosen main and shared admin scope. Explain the fixed
  parent marker checks, shared slot metadata, refs and object copy before
  reading. Never silently fall back after full-family verification fails.
- Show other admin labels as noninteractive **Unverified** rows. A lock
  can preserve an intentionally offline checkout. Do not show inferred
  paths, cleanup actions or targets. A returning or relocated folder must
  be selected again and verified independently.
- Grant only the selected HEAD history. No registration, tabs, favorites,
  Repo Space, draft, Work Target, tracking, refresh, Changes, writes or
  remote access follows from this experiment. Keep Add Repositories and
  existing full-family and Main Only flows independent.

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
- Before any general rollout, verify that the native product path never consults
  `git worktree list` or unapproved sibling paths, including when a
  missing endpoint reappears during a command. Only independently
  approved, individually revalidated members may become selectable
  under such a contract. No warnings become favorites, Work Targets,
  writable checkouts, family-tracking grants or auto-promoted members.
- Preserve ordinary healthy-family read/write behavior and the existing
  main-only role. Native Windows needs its own anchored proof and actual
  synthetic acceptance before any product exposure.
