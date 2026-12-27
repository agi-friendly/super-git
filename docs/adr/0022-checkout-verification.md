# ADR 0022: Verify the same checkout across Manager entry points

## Status

Accepted for the macOS trial. Extends [repository discovery](0018-repository-discovery.md)
and [catalog management](0020-manager-usability.md). The public CLI, Git
write gates and [file conversion checks](0021-desktop-filter-safety.md)
keep their existing contracts.

## Context

A direct family lookup could accept an ordinary checkout while a parent
search skipped the same checkout because it did not recognize settings
written by Git. A disconnected linked checkout could look like another
settings problem. Neither case requires a larger search budget.

## Decision

### Verify identity before changing the catalog

Manager uses the same local layout and configuration checks for the
selected checkout in both routes. A valid row must identify the exact
working folder, Git directory, common family, local instance, role,
display name and branch. Recheck metadata after the Git path query.
Discard an inconsistent result. A branch label alone is never identity.

- A user choosing a trusted working folder directly authorizes the
  existing family lookup. Check the selected row against the common
  layout result. Verify available siblings separately. Avoid new
  registrations for unverified sibling rows.
- A parent search authorizes bounded metadata inspection under that root.
  Each exact path query returns at most one checkout. A linked checkout
  needs reciprocal pointers inside the same root. Never borrow the wider
  direct lookup to verify a discovered path, even after user review.
  A saved discovery scope survives a later direct selection.
- An existing scoped checkout keeps its original root when ranges
  overlap. A different root cannot renew approval. Keep a missing
  registration and its references intact.

The Manager requires a standard non-bare primary for this check. The
underlying family reader retains its older behavior for callers outside
the registration flow. A bare primary, redirected metadata, invalid
pointers, unsafe settings or a missing admin directory do not have a
review override. Messages describe the category without including a
command, remote, credential or config value.

### Classify all settings before running Git

Read bounded local text and check every occurrence. Stop before Git on
an invalid or prohibited setting, including a later setting in an otherwise
reviewable file. In addition to the settings in ADR 0020, recognize these
ordinary Git preferences within the restricted syntax.

| Git setting | Supported examples or bounds |
|---|---|
| `branch.<name>.merge` | A single Git-quoted `refs/heads/` ref containing `#` or `;` can pass without allowing quotes in other fields. |
| `core.whitespace` | Comma-separated whitespace rules, optional negation and one `tabwidth=1` through `tabwidth=63`. Conflicting indentation rules are rejected. |
| `push.autoSetupRemote` | Standard boolean words or 0 and 1 |
| `notes.rewrite.amend`, `notes.rewrite.rebase` | Boolean values in the exact `[notes "rewrite"]` subsection |
| `notes.rewriteRef` | Repeated refs under `refs/notes/`, optionally ending in a wildcard component |
| `notes.rewriteMode` | `overwrite`, `concatenate`, `cat_sort_uniq` or `ignore` |
| `submodule.active` | Repeated relative patterns including `lib/*` and `:(exclude)lib/private` |

Git quotes merge refs containing configuration comment delimiters. The
quoted form must be a literal full branch ref. The supported name uses
letters, numbers, slash-separated components and `._-+#;@` punctuation.
Reject empty components, leading dots, a leading hyphen, a trailing dot,
`..`, `.lock` suffixes, escapes and text outside the closing quote.

These are data for the catalog decision. No preference is used to push,
rewrite notes or activate a submodule.

### Built-in monitor and cache preferences

An ordinary checkout may have `core.fsmonitor=true` and
`core.untrackedCache=true` alongside `extensions.worktreeConfig=true`.
Manager accepts one explicit `true` or `false` per key in the common
configuration, case-insensitively. A missing key is fine. Reject duplicate
entries, paths, commands, numeric aliases, implicit values and explicit
`keep`. Per-worktree settings retain their existing identity-only policy.
Neither preference qualifies for an unknown-setting override.

The app must not start or consult a monitor, or trust a directory cache,
to verify a checkout. Override both options to `false` for the child
process and suppress optional locks. Keep both settings out of the private
working-file configuration. Read the live index without refreshing it.
An explicitly approved stage replaces the selected index and can drop
its optional untracked cache extension. Never rewrite the configuration.

The desktop requires a trusted Git supporting `--no-lazy-fetch`. This
[Git 2.45 option](https://raw.githubusercontent.com/git/git/v2.45.0/Documentation/RelNotes/2.45.0.txt)
also excludes stock Git 2.35.1 and earlier, where
[boolean monitor values can be hook names](https://git-scm.com/docs/git-config#Documentation/git-config.txt-corefsmonitor).
Keep the offline requirement on initial checkout and index operations.
Never retry a failed request with legacy flags or without the overrides.

The desktop write checks inspect all original monitor and cache
declarations before allowing a stage or commit. A command-line override
must not conceal an unsupported setting. The strict Fetch allowlist
still rejects these options. No new remote or write authority follows
from registration.

### Separate review from registration

Reserve **Needs Review** for simple descriptive metadata under the
`custom`, `demo`, `review`, `example`, `metadata`, `project` or `workspace`
sections. The classifier accepts a limited set of keys such as `label`,
`color`, `department` and `team`. Values begin with a letter or number,
contain only letters, numbers, spaces, underscores or hyphens and occupy
at most 128 UTF-8 bytes. The purpose of the restriction is to keep unknown
Git instructions, arbitrary paths and executable values out of review.
Unsupported syntax remains blocked.

A passive assessment of such a candidate returns no row and starts no Git
process. **Verify This Checkout** first verifies the same snapshot and
allows only a local path query. A successful new candidate is still
unchecked. **Register Selected** verifies every checked candidate again
and publishes the batch only after the final witnesses match. No review
action performs a checkout, changes a work target or implies Git approval.

The private helper returns an opaque snapshot digest bound to the root,
checkout and administrative identities, local configuration bytes, linked
pointers and HEAD text. The digest detects stale choices. It is neither a
secret nor authentication. Store it in `reviewProof` only for explicitly
reviewed scoped registrations. Never save raw settings. A new approval
can renew the same registered identity in place. Forgetting the row drops
its decision. An older profile has no such approvals.

## Consequences

The verifier deliberately supports a subset of healthy Git installations.
A blocked checkout may require inspection in a trusted Git tool. Nothing
automatically repairs, moves or deletes it. Read-only verification assumes
trusted local Git executables and storage. File and directory observations
cannot provide an atomic snapshot against a process controlling the host.
The 100-marker, 15-second, depth, folder, root and tab limits are unchanged.
See the [Manager walkthrough](../desktop.md#review-a-single-checkout).
